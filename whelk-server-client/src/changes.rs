use std::sync::mpsc::{channel, Receiver, Sender};

use serde_json::{json, Value};
use whelk_core::change_set::{
    change_rows, decode_change_set, decode_refs, filter_refs, ChangeRow, ChangeSet, GitRef,
    StageState,
};

use crate::{encode, get_session, post, sentence_for_end, with_member_retry, HubStreamEnd};

#[derive(Clone)]
pub struct Target {
    pub base: String,
    pub token: Option<String>,
    pub member: Option<String>,
    pub session: String,
}

enum Answer {
    Set(Result<ChangeSet, HubStreamEnd>),
    Diff(String, Result<String, HubStreamEnd>),
    Refs(Result<Vec<GitRef>, HubStreamEnd>),
    Wrote(&'static str, Result<Value, HubStreamEnd>),
}

impl Target {
    fn get(&self, path: &str) -> Result<String, HubStreamEnd> {
        let path = format!("session/{}/changes{path}", encode(&self.session));
        get_session(
            &self.base,
            self.token.as_deref(),
            self.member.as_deref(),
            &path,
        )
    }

    fn post(&self, action: &str, body: &Value) -> Result<Value, HubStreamEnd> {
        let path = format!("session/{}/changes/{action}", encode(&self.session));
        with_member_retry(
            &self.base,
            self.token.as_deref(),
            self.member.as_deref(),
            |bearer| post(&self.base, bearer, &path, body),
        )
    }
}

fn unreadable() -> ChangeSet {
    let reason = Some("The server's answer was not a change set.".to_string());
    ChangeSet {
        reason,
        ..Default::default()
    }
}

pub struct ChangesPane {
    target: Target,
    pub set: Option<Result<ChangeSet, String>>,
    pub rows: Vec<ChangeRow>,
    pub selected: Option<usize>,
    pub diff: Option<Result<String, String>>,
    pub status: Option<(String, bool)>,
    pub refs: Vec<GitRef>,
    pub ref_search: String,
    sender: Sender<Answer>,
    receiver: Receiver<Answer>,
}

impl ChangesPane {
    pub fn open(target: Target) -> Self {
        let (sender, receiver) = channel();
        let pane = ChangesPane {
            target,
            set: None,
            rows: Vec::new(),
            selected: None,
            diff: None,
            status: None,
            refs: Vec::new(),
            ref_search: String::new(),
            sender,
            receiver,
        };
        pane.spawn(|t| {
            Answer::Set(
                t.get("")
                    .map(|body| decode_change_set(body).unwrap_or_else(unreadable)),
            )
        });
        pane.refresh_refs();
        pane
    }

    pub fn refresh_refs(&self) {
        self.spawn(|t| {
            Answer::Refs(
                t.get("/refs")
                    .map(|body| decode_refs(body).unwrap_or_default()),
            )
        });
    }

    pub fn shown_refs(&self) -> Vec<GitRef> {
        filter_refs(self.refs.clone(), self.ref_search.clone())
    }

    fn spawn(&self, work: impl FnOnce(Target) -> Answer + Send + 'static) {
        let (sender, target) = (self.sender.clone(), self.target.clone());
        std::thread::spawn(move || {
            let _ = sender.send(work(target));
        });
    }

    pub fn select(&mut self, index: usize) {
        self.selected = Some(index);
        self.diff = None;
        let Some(row) = self.rows.get(index).filter(|row| !row.folder) else {
            return;
        };
        let path = row.path.clone();
        self.spawn(move |t| {
            let body = t.get(&format!("/diff?path={}", encode(&path)));
            let patch = body.map(|body| {
                let value: Value = serde_json::from_str(&body).unwrap_or_default();
                value["patch"].as_str().unwrap_or_default().to_string()
            });
            Answer::Diff(path, patch)
        });
    }

    pub fn toggle(&mut self, index: usize) {
        if let Some(row) = self.rows.get(index) {
            let staged = row.stage == StageState::Staged;
            let body = json!({ "path": row.path });
            self.write(if staged { "unstage" } else { "stage" }, body);
        }
    }

    pub fn hunks(&self) -> Vec<whelk_core::diff::DiffHunk> {
        match &self.diff {
            Some(Ok(patch)) => whelk_core::diff::split_hunks(patch.clone()),
            _ => Vec::new(),
        }
    }

    pub fn accept_hunk(&mut self, hunk: u32) {
        self.hunk_write("accept-hunk", hunk);
    }

    pub fn reject_hunk(&mut self, hunk: u32) {
        self.hunk_write("reject-hunk", hunk);
    }

    fn hunk_write(&mut self, action: &'static str, hunk: u32) {
        let Some(path) = self
            .selected
            .and_then(|index| self.rows.get(index))
            .filter(|row| !row.folder)
            .map(|row| row.path.clone())
        else {
            return;
        };
        self.write(action, json!({ "path": path, "hunk": hunk }));
    }

    pub fn switch_ref(&mut self, name: &str) {
        self.write("switch-ref", json!({ "ref": name }));
    }

    pub fn create_ref(&mut self, name: &str, worktree: bool) {
        self.write(
            "create-ref",
            json!({ "name": name.trim(), "worktree": worktree }),
        );
    }

    pub fn commit(&mut self, message: &str) {
        self.write("commit", json!({ "message": message.trim() }));
    }

    pub fn init(&mut self) {
        self.status = Some(("Starting a git repository\u{2026}".to_string(), false));
        self.write("init", json!({}));
    }

    /// True when the server says the workspace is not a git repository: a change
    /// set with a reason and no branch. The Changes view then offers to start one
    /// rather than show branch and commit controls (WHK-1732).
    pub fn not_a_repo(&self) -> bool {
        matches!(
            self.set.as_ref(),
            Some(Ok(set)) if set.branch.is_none() && set.reason.is_some()
        )
    }

    pub fn open_pr(&mut self) {
        self.status = Some((
            "Opening the pull request. Approve the push in the conversation.".to_string(),
            false,
        ));
        self.write("pr", json!({}));
    }

    pub fn update(&mut self) {
        self.status = Some(("Updating from the upstream\u{2026}".to_string(), false));
        self.write("update", json!({}));
    }

    fn write(&mut self, action: &'static str, body: Value) {
        self.spawn(move |t| Answer::Wrote(action, t.post(action, &body)));
    }

    fn take(&mut self, set: ChangeSet) {
        self.rows = change_rows(set.files.clone());
        self.set = Some(Ok(set));
        if let Some(index) = self.selected.filter(|index| *index < self.rows.len()) {
            self.select(index);
        }
    }

    pub fn drain(&mut self) -> bool {
        let mut changed = false;
        while let Ok(answer) = self.receiver.try_recv() {
            changed = true;
            match answer {
                Answer::Set(Ok(set)) => self.take(set),
                Answer::Set(Err(end)) => self.set = Some(Err(sentence_for_end(&end))),
                Answer::Diff(path, diff) => {
                    let current = self
                        .selected
                        .and_then(|i| self.rows.get(i))
                        .map(|row| &row.path);
                    if current == Some(&path) {
                        self.diff = Some(diff.map_err(|end| sentence_for_end(&end)));
                    }
                }
                Answer::Refs(Ok(refs)) => self.refs = refs,
                Answer::Refs(Err(_)) => {}
                Answer::Wrote("pr", Ok(value)) => {
                    let opened = value["pr"].as_str().unwrap_or("the pull request");
                    self.status = Some((format!("Opened {opened}"), false));
                }
                Answer::Wrote("update", Ok(value)) => {
                    let said = value["said"]
                        .as_str()
                        .unwrap_or("The update from the upstream finished.");
                    self.status = Some((said.to_string(), false));
                }
                Answer::Wrote(action, Ok(value)) => {
                    self.status = None;
                    if let Ok(set) = serde_json::from_value::<ChangeSet>(value) {
                        self.take(set);
                    }
                    if action == "switch-ref" || action == "create-ref" {
                        self.refresh_refs();
                    }
                }
                Answer::Wrote(_, Err(end)) => self.status = Some((sentence_for_end(&end), true)),
            }
        }
        changed
    }

    pub fn empty_sentence(&self) -> Option<String> {
        match &self.set {
            None => Some("Reading the changes\u{2026}".to_string()),
            Some(Err(sentence)) => Some(sentence.clone()),
            Some(Ok(set)) if self.rows.is_empty() => Some(
                set.reason
                    .clone()
                    .unwrap_or_else(|| "Nothing has changed in the working tree.".to_string()),
            ),
            Some(Ok(_)) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{Answer as Reply, FakeHub};

    fn set(staged: bool) -> Value {
        json!({
            "branch": "feature/changes",
            "files": [{ "path": "src/a b.rs", "status": "modified", "staged": staged, "unstaged": !staged }]
        })
    }

    fn settle(pane: &mut ChangesPane, until: impl Fn(&ChangesPane) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !until(pane) && std::time::Instant::now() < deadline {
            pane.drain();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(until(pane), "the pane did not settle");
    }

    #[test]
    fn the_pane_stages_a_file_and_opens_a_pull_request_through_the_server() {
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/session/s1/changes") => Reply::ok(set(false)),
            ("GET", "/session/s1/changes/diff") => Reply::ok(json!({ "patch": "-old\n+new" })),
            ("POST", "/session/s1/changes/stage") => Reply::ok(set(true)),
            ("POST", "/session/s1/changes/pr") => {
                Reply::ok(json!({ "pr": "https://github.com/owner/name/pull/7" }))
            }
            _ => Reply::Json(404, json!({ "error": "no such route" })),
        });
        let mut pane = ChangesPane::open(Target {
            base: hub.base_url().to_string(),
            token: Some("t".to_string()),
            member: None,
            session: "s1".to_string(),
        });
        settle(&mut pane, |p| p.rows.len() == 2);
        pane.select(1);
        settle(&mut pane, |p| p.diff == Some(Ok("-old\n+new".to_string())));
        pane.toggle(1);
        settle(&mut pane, |p| {
            p.rows.get(1).is_some_and(|r| r.stage == StageState::Staged)
        });
        let staged = hub
            .seen()
            .into_iter()
            .find(|s| s.route() == "/session/s1/changes/stage");
        assert_eq!(
            staged.expect("the stage reached the server").json()["path"],
            "src/a b.rs"
        );
        assert!(hub
            .seen()
            .iter()
            .any(|s| s.query("path").as_deref() == Some("src/a b.rs")));
        pane.open_pr();
        settle(&mut pane, |p| {
            p.status
                .as_ref()
                .is_some_and(|(said, _)| said.contains("/pull/7"))
        });
    }

    #[test]
    fn the_pane_updates_from_the_upstream_and_shows_the_server_sentence() {
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/session/s1/changes") => Reply::ok(set(false)),
            ("POST", "/session/s1/changes/update") => {
                Reply::ok(json!({ "updated": true, "said": "Updated to abc123 on origin/main." }))
            }
            _ => Reply::Json(404, json!({ "error": "no such route" })),
        });
        let mut pane = ChangesPane::open(Target {
            base: hub.base_url().to_string(),
            token: Some("t".to_string()),
            member: None,
            session: "s1".to_string(),
        });
        settle(&mut pane, |p| p.rows.len() == 2);
        pane.update();
        settle(&mut pane, |p| {
            p.status
                .as_ref()
                .is_some_and(|(said, failed)| said.contains("abc123") && !*failed)
        });
        let sent = hub
            .seen()
            .into_iter()
            .find(|s| s.route() == "/session/s1/changes/update")
            .expect("the update reached the server");
        assert_eq!(sent.method, "POST");
    }

    #[test]
    fn the_pane_shows_an_update_conflict_as_a_normal_sentence() {
        let hub = FakeHub::start(|seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/session/s1/changes") => Reply::ok(set(false)),
            ("POST", "/session/s1/changes/update") => Reply::ok(json!({
                "updated": false,
                "said": "The upstream and your branch changed the same lines. Resolve the conflict, then commit."
            })),
            _ => Reply::Json(404, json!({ "error": "no such route" })),
        });
        let mut pane = ChangesPane::open(Target {
            base: hub.base_url().to_string(),
            token: Some("t".to_string()),
            member: None,
            session: "s1".to_string(),
        });
        settle(&mut pane, |p| p.rows.len() == 2);
        pane.update();
        settle(&mut pane, |p| {
            p.status
                .as_ref()
                .is_some_and(|(said, _)| said.contains("Resolve the conflict"))
        });
        let (_, failed) = pane.status.clone().expect("a sentence");
        assert!(
            !failed,
            "a conflict is a normal sentence the person acts on, not a failure"
        );
    }

    #[test]
    fn the_pane_rejects_a_hunk_through_the_server() {
        let patch = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n";
        let hub = FakeHub::start(move |seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/session/s1/changes") => Reply::ok(set(false)),
            ("GET", "/session/s1/changes/diff") => Reply::ok(json!({ "patch": patch })),
            ("POST", "/session/s1/changes/reject-hunk") => Reply::ok(set(false)),
            _ => Reply::Json(404, json!({ "error": "no such route" })),
        });
        let mut pane = ChangesPane::open(Target {
            base: hub.base_url().to_string(),
            token: Some("t".to_string()),
            member: None,
            session: "s1".to_string(),
        });
        settle(&mut pane, |p| p.rows.len() == 2);
        pane.select(1);
        settle(&mut pane, |p| p.hunks().len() == 1);
        pane.reject_hunk(0);
        settle(&mut pane, |_| {
            hub.seen()
                .iter()
                .any(|s| s.route() == "/session/s1/changes/reject-hunk")
        });
        let sent = hub
            .seen()
            .into_iter()
            .find(|s| s.route() == "/session/s1/changes/reject-hunk")
            .expect("the reject reached the server");
        assert_eq!(sent.json()["path"], "src/a b.rs");
        assert_eq!(sent.json()["hunk"], 0);
    }

    #[test]
    fn the_pane_lists_and_switches_a_ref_through_the_server() {
        let refs = json!({ "refs": [
            { "name": "main", "kind": "branch", "current": false },
            { "name": "feature/changes", "kind": "branch", "current": true }
        ]});
        let hub = FakeHub::start(move |seen| match (seen.method.as_str(), seen.route()) {
            ("GET", "/session/s1/changes") => Reply::ok(set(false)),
            ("GET", "/session/s1/changes/refs") => Reply::ok(refs.clone()),
            ("POST", "/session/s1/changes/switch-ref") => Reply::ok(set(false)),
            _ => Reply::Json(404, json!({ "error": "no such route" })),
        });
        let mut pane = ChangesPane::open(Target {
            base: hub.base_url().to_string(),
            token: Some("t".to_string()),
            member: None,
            session: "s1".to_string(),
        });
        settle(&mut pane, |p| p.refs.len() == 2);
        assert!(pane.refs.iter().any(|r| r.name == "main"));
        pane.ref_search = "main".to_string();
        assert_eq!(pane.shown_refs().len(), 1);
        pane.switch_ref("main");
        settle(&mut pane, |_| {
            hub.seen()
                .iter()
                .any(|s| s.route() == "/session/s1/changes/switch-ref")
        });
        let sent = hub
            .seen()
            .into_iter()
            .find(|s| s.route() == "/session/s1/changes/switch-ref")
            .expect("the switch reached the server");
        assert_eq!(sent.json()["ref"], "main");
    }
}
