use super::*;
use whelk_core::session_mode::SessionMode;

pub(crate) const FIRST_RUN_EXAMPLE: &str =
    "Explain what stays on this machine, and what leaves it.";

fn away_seen_path() -> std::path::PathBuf {
    crate::net::config_path().with_file_name("away-last-seen")
}

fn away_last_seen() -> Option<i64> {
    std::fs::read_to_string(away_seen_path())
        .ok()
        .and_then(|text| text.trim().parse().ok())
}

fn mark_away_seen() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as i64)
        .unwrap_or(0);
    let _ = std::fs::write(away_seen_path(), now.to_string());
}

pub(crate) fn next_transcript_scroll(
    at: Option<usize>,
    bottom: usize,
    page: usize,
    back: bool,
) -> Option<usize> {
    let at = at.unwrap_or(bottom);
    let moved = if back {
        at.saturating_sub(page)
    } else {
        at.saturating_add(page)
    };
    (moved < bottom).then_some(moved)
}

impl App {
    pub(crate) fn current(&self) -> Option<&whelk_record::store::Conversation> {
        self.conversations.get(self.selected)
    }

    pub(crate) fn check_model_gap(&mut self) {
        let Some(server_id) = self.current().and_then(|it| it.server_id.clone()) else {
            self.model_gap = None;
            return;
        };
        let Some(server) = self
            .record
            .store
            .servers()
            .ok()
            .and_then(|rows| rows.into_iter().find(|row| row.id == server_id))
        else {
            self.model_gap = None;
            return;
        };
        let token = whelk_record::key::server_key(&server.id).ok().flatten();
        self.model_gap = whelk_server_client::model_gap(&server.base_url, token.as_deref());
    }

    pub(crate) fn backfill_missing_models(&mut self) {
        let Ok(rows) = self.record.store.servers() else {
            return;
        };
        for row in rows {
            if row.kind == whelk_record::store::KIND_ON_DEVICE {
                continue;
            }
            if row.default_model.is_some() || !row.cached_models().is_empty() {
                continue;
            }
            if self.backfilling.iter().any(|(id, _)| id == &row.id) {
                continue;
            }
            let key = if row.has_api_key {
                whelk_record::key::server_key(&row.id)
                    .ok()
                    .flatten()
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let base_url = row.base_url.clone();
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = sender.send(probe(&base_url, &key));
            });
            self.backfilling.push((row.id, receiver));
        }
    }

    fn drain_backfill(&mut self) -> bool {
        if self.backfilling.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut pending = Vec::new();
        for (id, receiver) in std::mem::take(&mut self.backfilling) {
            match receiver.try_recv() {
                Ok(answer) => {
                    changed = true;
                    if let Ok(probed) = answer {
                        self.backfill_write(&id, probed);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => pending.push((id, receiver)),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => changed = true,
            }
        }
        self.backfilling = pending;
        if changed {
            self.check_model_gap();
        }
        changed
    }

    fn backfill_write(&mut self, id: &str, probed: Probed) {
        if probed.models.is_empty() {
            return;
        }
        let Ok(Some(mut row)) = self.record.store.server_by_id(id) else {
            return;
        };
        let changed = row.cached_models() != probed.models || row.default_model.is_none();
        if row.cached_models() != probed.models {
            row.set_cached_models(&probed.models);
        }
        if row.default_model.is_none() {
            row.default_model = probed.models.first().cloned();
        }
        if changed {
            let _ = self.record.store.upsert_server(&row);
        }
    }

    /// Every worker's answer is read once per tick. True when any of them
    /// changed the app, which is what the next frame is drawn for.
    pub(crate) fn drain_workers(&mut self) -> bool {
        let mut changed = false;
        changed |= self.drain();
        changed |= self.drain_backfill();
        changed |= self.drain_arming();
        changed |= self.drain_arm_form();
        changed |= self.drain_armed();
        changed |= self.drain_watch();
        changed |= self.drain_sharing();
        changed |= self.drain_sending();
        changed |= self.drain_follow_ups();
        changed |= self.drain_commanding();
        changed |= self.drain_answering();
        changed |= self.drain_aborting();
        changed |= self.drain_rewinding();
        changed |= self.drain_changes();
        changed |= self.drain_retry_later();
        changed |= self.drain_tools();
        changed |= self.drain_setup();
        changed |= self.drain_health();
        changed |= self.drain_transcribing();
        changed |= self.drain_meeting();
        changed |= self.drain_connectors();
        changed |= self.drain_picker();
        changed |= self.drain_probe();
        changed |= self.drain_discovery();
        changed |= self.drain_pairing();
        changed |= self.drain_servers();
        changed |= self.drain_partner();
        changed |= self.drain_netting();
        changed |= self.drain_seat_join();
        changed |= self.drain_seat_invite();
        changed |= self.drain_sync();
        changed |= self.drain_sync_worker();
        changed |= self.drain_sync_invite();
        changed |= self.drain_away();
        changed |= self.drain_link_device();
        changed |= self.drain_sessions();
        changed |= self.drain_seat_renew();
        changed |= self.drain_policy_fetch();
        changed |= self.drain_archive();
        if changed {
            self.refresh_waiting();
        }
        changed
    }

    pub(crate) fn scroll_transcript(&mut self, back: bool) {
        self.transcript_scroll = next_transcript_scroll(
            self.transcript_scroll,
            self.transcript_bottom,
            self.transcript_page.max(1),
            back,
        );
    }

    pub(crate) fn jump_to_transcript_end(&mut self) {
        self.transcript_scroll = None;
    }

    pub(crate) fn load_selected(&mut self) {
        self.arriving.clear();
        self.responding_option = None;
        self.transcript_scroll = None;
        self.tool_focus = None;
        self.tool_cards.borrow_mut().clear();
        self.transcript_rows.borrow_mut().clear();
        self.live = None;
        if self.watching.is_some() {
            self.show_watched();
            return;
        }
        let Some(id) = self.current().map(|it| it.id.clone()) else {
            self.transcript = whelk_core::projection::TranscriptState::default();
            return;
        };
        self.needs_you.remove(&id);
        match self.fold_fresh(&id) {
            Ok(state) => {
                let turn_failed = state.turn_error.is_some();
                self.transcript = state;
                let show_seal =
                    whelk_core::conversation_banner::conversation_banner(true, turn_failed)
                        == whelk_core::conversation_banner::ConversationBanner::BrokenSeal;
                self.notice = broken_seal_sentence(&self.record, &id)
                    .filter(|_| show_seal)
                    .map(|it| (broken_seal_notice(&it), true));
            }
            Err(problem) => {
                self.transcript = whelk_core::projection::TranscriptState::default();
                self.notice = Some((problem.to_string(), true));
            }
        }
    }

    pub(crate) fn drain(&mut self) -> bool {
        let Some(turn) = self.streaming.as_ref() else {
            return false;
        };
        let conversation = turn.conversation.clone();
        let server_cloud = turn.cloud;
        let supersedes = turn.supersedes.clone();
        let receiver = &turn.updates;
        let mut ended = false;
        let mut failed = None;
        let mut answered = None;
        let mut waiting: Option<String> = None;
        let mut landed = Vec::new();
        loop {
            match receiver.try_recv() {
                Ok(Update::Event(json)) => landed.push(stamped(json, &supersedes)),
                Ok(Update::Reconnecting(attempt)) => {
                    waiting = Some(chat::reconnecting_sentence(attempt))
                }
                Ok(Update::Queued) => waiting = Some(chat::queued_sentence().to_string()),
                Ok(Update::Answered(answer)) => answered = Some(answer),
                Ok(Update::Done) => {
                    ended = true;
                    break;
                }
                Ok(Update::Failed(sentence)) => failed = Some(sentence),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    ended = true;
                    break;
                }
            }
        }
        if let Some(answer) = answered {
            self.answered.insert(conversation.clone(), answer);
        }
        if let Some(sentence) = &waiting {
            self.notice = Some((sentence.clone(), false));
        } else if (!landed.is_empty() || ended)
            && self.streaming.as_ref().is_some_and(|it| it.waiting)
        {
            self.notice = None;
        }
        if let Some(turn) = self.streaming.as_mut() {
            turn.waiting = waiting.is_some() || (turn.waiting && landed.is_empty());
        }
        if landed.is_empty() && !ended && failed.is_none() {
            return waiting.is_some();
        }
        let finished_clean = failed.is_none();
        if let Some(sentence) = failed {
            self.notice = Some((sentence, true));
        }
        let at = now_ms();
        for (index, json) in landed.into_iter().enumerate() {
            self.arriving.push(whelk_record::store::StoredEvent {
                seq: self.arriving.len() as i64,
                timestamp: at + index as i64,
                payload: json,
            });
        }
        self.refold(&conversation);
        if ended {
            self.streaming = None;
            self.commit(&conversation);
            if finished_clean {
                self.note_cloud_turn(&conversation, server_cloud);
                self.mark_first_answer(&conversation, server_cloud);
            }
        }
        true
    }

    pub(crate) fn note_cloud_turn(&mut self, conversation: &str, server_cloud: bool) {
        let cloud = server_cloud
            || self
                .answered
                .get(conversation)
                .is_some_and(|answer| answer.cloud);
        if cloud {
            self.cloud_answered.insert(conversation.to_string());
        } else {
            self.cloud_answered.remove(conversation);
        }
    }

    pub(crate) fn move_offer_shows(&self) -> bool {
        let answered_by_cloud = self.streaming.is_none()
            && self
                .current()
                .is_some_and(|conversation| self.cloud_answered.contains(&conversation.id));
        if !self.move_offer.shows(answered_by_cloud, false) {
            return false;
        }
        let rows = self.record.store.servers().unwrap_or_default();
        !whelk_server_client::move_offer::has_local_server(rows.iter().map(|row| row.kind.as_str()))
    }

    fn open_move_offer(&mut self) {
        self.move_offer.dismiss();
        self.open_add_server_scan(false);
    }

    fn mark_first_answer(&mut self, conversation: &str, server_cloud: bool) {
        let cloud = server_cloud
            || self
                .answered
                .get(conversation)
                .is_some_and(|answer| answer.cloud);
        let Ok(state) = self.record.transcript(conversation) else {
            return;
        };
        let Some(id) = whelk_core::first_answer::first_answer(
            self.first_answer.as_deref(),
            cloud,
            state.messages.last(),
        ) else {
            return;
        };
        if self
            .record
            .store
            .set_setting(crate::tuck::FIRST_ANSWER_KEY, &id)
            .is_ok()
        {
            self.first_answer = Some(id);
        }
    }

    fn fold_fresh(
        &mut self,
        conversation: &str,
    ) -> Result<whelk_core::projection::TranscriptState, Problem> {
        self.live = None;
        let events = self
            .record
            .store
            .events(conversation)
            .map_err(|error| Problem(format!("this chat could not be read: {error}")))?;
        let parsed = chat::parse_rows(&events).ok_or_else(chat::unreadable_log)?;
        let mut folder = whelk_core::projection::Folder::new();
        folder.apply_timed(parsed.iter().map(|(at, event)| (Some(*at), event)));
        let arrived = chat::parse_rows(&self.arriving).unwrap_or_default();
        folder.apply_timed(arrived.iter().map(|(at, event)| (Some(*at), event)));
        let mut state = whelk_core::projection::TranscriptState::default();
        folder.take_patch().apply_to(&mut state);
        self.live = Some(LiveFold {
            conversation: conversation.to_string(),
            folder,
            last_seq: events.iter().map(|row| row.seq).max().unwrap_or(-1),
            stored: events.len(),
            arrived: self.arriving.len(),
        });
        Ok(state)
    }

    fn fold_increment(&mut self, conversation: &str) -> Option<()> {
        let live = self
            .live
            .as_mut()
            .filter(|live| live.conversation == conversation)?;
        let count = self.record.store.event_count(conversation).ok()?;
        let fresh = self
            .record
            .store
            .events_after(conversation, live.last_seq)
            .ok()?;
        if live.stored + fresh.len() != count || live.arrived > self.arriving.len() {
            return None;
        }
        let stored = chat::parse_rows(&fresh)?;
        let arrived = chat::parse_rows(&self.arriving[live.arrived..])?;
        live.folder
            .apply_timed(stored.iter().map(|(at, event)| (Some(*at), event)));
        live.folder
            .apply_timed(arrived.iter().map(|(at, event)| (Some(*at), event)));
        live.last_seq = fresh
            .iter()
            .map(|row| row.seq)
            .fold(live.last_seq, i64::max);
        live.stored = count;
        live.arrived = self.arriving.len();
        live.folder.take_patch().apply_to(&mut self.transcript);
        Some(())
    }

    pub(crate) fn refold(&mut self, conversation: &str) {
        if self.watching.is_some() {
            return;
        }
        if self.current().map(|it| it.id.as_str()) != Some(conversation) {
            return;
        }
        if self.fold_increment(conversation).is_some() {
            return;
        }
        if let Ok(state) = self.fold_fresh(conversation) {
            self.transcript = state;
        }
    }

    fn settle_committed(&mut self, conversation: &str) {
        let Some(live) = self
            .live
            .as_mut()
            .filter(|live| live.conversation == conversation)
        else {
            return;
        };
        let committed = self
            .record
            .store
            .events_after(conversation, live.last_seq)
            .unwrap_or_default();
        live.last_seq = committed
            .iter()
            .map(|row| row.seq)
            .fold(live.last_seq, i64::max);
        live.stored += committed.len();
    }

    pub(crate) fn record_tail_stop(
        &mut self,
        conversation: &str,
        reason: whelk_core::session_tail::TailStopReason,
    ) {
        let row = tail_stop_row(reason);
        if self
            .record
            .store
            .append_batch(conversation, now_ms(), std::slice::from_ref(&row))
            .is_ok()
        {
            self.refold(conversation);
        }
    }

    pub(crate) fn commit(&mut self, conversation: &str) {
        if self.arriving.is_empty() {
            return;
        }
        self.refold(conversation);
        let batch: Vec<(String, String)> = self
            .arriving
            .iter()
            .filter_map(|row| {
                let value: serde_json::Value = serde_json::from_str(&row.payload).ok()?;
                let tag = value.get("type")?.as_str()?.to_string();
                Some((tag, row.payload.clone()))
            })
            .collect();
        if let Err(error) = self
            .record
            .store
            .append_batch(conversation, now_ms(), &batch)
        {
            self.notice = Some((
                format!("the answer could not be saved: {error}. It is on screen and not in the record."),
                true,
            ));
        } else {
            self.settle_committed(conversation);
        }
        self.arriving.clear();
        if let Some(live) = self
            .live
            .as_mut()
            .filter(|live| live.conversation == conversation)
        {
            live.arrived = 0;
        }
    }

    fn abandon(&mut self) {
        let Some(turn) = self.streaming.take() else {
            return;
        };
        let conversation = turn.conversation.clone();
        while let Ok(update) = turn.updates.try_recv() {
            if let Update::Event(json) = update {
                self.arriving.push(whelk_record::store::StoredEvent {
                    seq: self.arriving.len() as i64,
                    timestamp: now_ms(),
                    payload: stamped(json, &turn.supersedes),
                });
            }
        }
        let tail = chat::cancelled_tail(&self.arriving);
        let at = now_ms();
        for (index, payload) in tail.into_iter().enumerate() {
            self.arriving.push(whelk_record::store::StoredEvent {
                seq: self.arriving.len() as i64,
                timestamp: at + index as i64,
                payload,
            });
        }
        self.commit(&conversation);
    }

    fn toggle_search(&mut self) {
        if matches!(self.overlay, Some(Overlay::Search(_))) {
            self.overlay = None;
            return;
        }
        self.overlay = {
            Some(Overlay::Search(Search {
                query: String::new(),
                results: whelk_record::search::Results {
                    hits: Vec::new(),
                    truncated: false,
                },
                selected: 0,
                failed: false,
            }))
        };
    }

    pub(crate) fn search(&self) -> Option<&Search> {
        match &self.overlay {
            Some(Overlay::Search(search)) => Some(search),
            _ => None,
        }
    }

    pub(crate) fn search_mut(&mut self) -> Option<&mut Search> {
        match &mut self.overlay {
            Some(Overlay::Search(search)) => Some(search),
            _ => None,
        }
    }

    pub(crate) fn run_search(&mut self) {
        if event::poll(Duration::ZERO).unwrap_or(false) {
            return;
        }
        let Some(query) = self.search().map(|search| search.query.clone()) else {
            return;
        };
        let answer = whelk_record::search::search(&self.record.store, &query);
        match answer {
            Ok(results) => {
                let Some(search) = self.search_mut() else {
                    return;
                };
                search.results = results;
                search.selected = 0;
                search.failed = false;
            }
            Err(error) => {
                if let Some(search) = self.search_mut() {
                    search.results = whelk_record::search::Results {
                        hits: Vec::new(),
                        truncated: false,
                    };
                    search.selected = 0;
                    search.failed = true;
                }
                self.notice = Some((format!("the record could not be searched: {error}"), true));
            }
        }
    }

    pub(crate) fn open_hit(&mut self) {
        let Some(search) = self.search() else {
            return;
        };
        let Some(hit) = search.results.hits.get(search.selected) else {
            return;
        };
        let wanted = hit.conversation_id.clone();
        if let Ok(fresh) = self.record.conversations() {
            self.conversations = fresh;
        }
        match self.conversations.iter().position(|it| it.id == wanted) {
            Some(index) => {
                self.selected = index;
                self.load_selected();
                self.overlay = None;
            }
            None => {
                self.notice = Some((
                    "that chat is no longer in the record on this device".to_string(),
                    true,
                ));
                self.overlay = None;
            }
        }
    }

    fn overlay_key(&mut self, code: KeyCode) {
        match &self.overlay {
            Some(Overlay::Palette(_)) => self.palette_key(code),
            Some(Overlay::Search(_)) => self.search_key(code),
            Some(Overlay::Connectors(_)) => self.connectors_key(code),
            Some(Overlay::Presets(_)) => self.presets_key(code),
            Some(Overlay::Projects(_)) => self.projects_key(code),
            Some(Overlay::AddServer(_)) => self.add_server_key(code),
            Some(Overlay::Servers(_)) => self.servers_key(code),
            Some(Overlay::Arm(_)) => self.arm_key(code),
            Some(Overlay::Correct(_)) => self.correct_key(code),
            Some(Overlay::Seat(_)) => self.seat_key(code),
            Some(Overlay::Sync(_)) => self.sync_panel_key(code),
            Some(Overlay::Devices(_)) => self.devices_key(code),
            Some(Overlay::Skills(_)) => self.skills_key(code),
            Some(Overlay::LinkDevice(_)) => self.link_device_key(code),
            Some(Overlay::Partner(_)) => self.partner_key(code),
            Some(Overlay::Archive(_)) => self.archive_key(code),
            Some(Overlay::Artifacts(_)) => self.artifacts_key(code),
            Some(Overlay::Documents(_)) => self.documents_key(code),
            Some(Overlay::Agents(_)) => self.agents_key(code),
            Some(Overlay::Board(_)) => self.board_key(code),
            Some(Overlay::Sessions(_)) => self.sessions_key(code),
            Some(Overlay::Trace(_)) => self.trace_key(code),
            Some(Overlay::Waiting(_)) => self.waiting_key(code),
            Some(Overlay::About { .. }) => self.about_key(code),
            Some(Overlay::Rename(_)) => self.rename_key(code),
            Some(Overlay::Changes(_)) => self.changes_key(code),
            Some(Overlay::Tools(_)) => self.tools_key(code),
            Some(Overlay::ConnectorSetup(_)) => self.connector_setup_key(code),
            Some(Overlay::McpServers(_)) => self.mcp_servers_key(code),
            Some(Overlay::Health(_)) => self.health_key(code),
            Some(Overlay::Council(_)) => self.council_key(code),
            Some(Overlay::Confirm(..)) | None => {}
        }
    }

    /// ^N: the roster. An empty roster goes straight to the add form, since
    /// a list of nothing has nothing to pick.
    pub(crate) fn toggle_servers(&mut self) {
        if matches!(self.overlay, Some(Overlay::Servers(_))) {
            self.overlay = None;
            return;
        }
        if self.move_offer_shows() {
            self.open_move_offer();
            return;
        }
        let policy = self.team_policy();
        let rows = order_servers(self.record.store.servers().unwrap_or_default());
        if rows.is_empty() && !policy.lock_servers {
            self.overlay = Some(Overlay::AddServer(Box::default()));
            return;
        }
        self.overlay = Some(Overlay::Servers(ServersPanel {
            rows,
            selected: 0,
            notice: None,
            confirming_remove: None,
            probing: None,
            locked: policy.lock_servers,
            locked_by: policy.set_by,
            managed_by: self.servers_managed_by(),
        }));
    }

    fn open_servers_with(&mut self, notice: Option<(String, bool)>) {
        let policy = self.team_policy();
        let rows = order_servers(self.record.store.servers().unwrap_or_default());
        self.overlay = Some(Overlay::Servers(ServersPanel {
            rows,
            selected: 0,
            notice,
            confirming_remove: None,
            probing: None,
            locked: policy.lock_servers,
            locked_by: policy.set_by,
            managed_by: self.servers_managed_by(),
        }));
    }

    fn servers_panel(&mut self) -> Option<&mut ServersPanel> {
        match &mut self.overlay {
            Some(Overlay::Servers(panel)) => Some(panel),
            _ => None,
        }
    }

    pub(crate) fn servers_key(&mut self, code: KeyCode) {
        let Some(panel) = self.servers_panel() else {
            return;
        };
        if panel.probing.is_some() {
            return;
        }
        if !matches!(code, KeyCode::Char('d') | KeyCode::Delete) {
            panel.confirming_remove = None;
        }
        let locked = panel.locked;
        match code {
            KeyCode::Up => panel.selected = panel.selected.saturating_sub(1),
            KeyCode::Down => {
                if panel.selected + 1 < panel.rows.len() {
                    panel.selected += 1;
                }
            }
            KeyCode::Enter if !locked => {
                if let Some(row) = panel.selected_row().cloned() {
                    self.overlay = Some(Overlay::AddServer(Box::new(AddServer::editing(row))));
                }
            }
            KeyCode::Char('a') if !locked => {
                self.overlay = Some(Overlay::AddServer(Box::new(AddServer {
                    from_list: true,
                    ..AddServer::default()
                })));
            }
            KeyCode::Char('d') | KeyCode::Delete if !locked => self.remove_selected_server(),
            KeyCode::Char('r') if !locked => self.reprobe_selected_server(),
            _ => {}
        }
    }

    /// `d` twice on the same row removes it from this device: the row, and
    /// the key kept for it. Conversations that named it keep their record;
    /// the next turn on one is told the server is gone.
    fn remove_selected_server(&mut self) {
        let Some(panel) = self.servers_panel() else {
            return;
        };
        let Some(row) = panel.selected_row().cloned() else {
            return;
        };
        if panel.confirming_remove.as_deref() != Some(row.id.as_str()) {
            panel.confirming_remove = Some(row.id.clone());
            panel.notice = Some((
                format!(
                    "press d again to remove {} from this device. Its chats stay.",
                    row.name
                ),
                false,
            ));
            return;
        }
        panel.confirming_remove = None;
        let outcome = self
            .record
            .store
            .remove_server(&row.id)
            .map_err(|error| format!("the roster could not be written: {error}"));
        let notice = match outcome {
            Ok(()) => {
                if row.has_api_key {
                    let _ = whelk_record::key::forget_server_key(&row.id);
                }
                (
                    format!("{} was removed from this device's roster.", row.name),
                    false,
                )
            }
            Err(sentence) => (sentence, true),
        };
        self.open_servers_with(Some(notice));
    }

    /// `r` asks the server again what it is and what it serves, and writes
    /// the answer over the row: the kind, the dialect and the model list.
    /// The default model is kept while the server still serves it.
    fn reprobe_selected_server(&mut self) {
        let Some(panel) = self.servers_panel() else {
            return;
        };
        let Some(row) = panel.selected_row().cloned() else {
            return;
        };
        let key = if row.has_api_key {
            whelk_record::key::server_key(&row.id)
                .ok()
                .flatten()
                .unwrap_or_default()
        } else {
            String::new()
        };
        let base_url = row.base_url.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(probe(&base_url, &key));
        });
        panel.probing = Some((row.id, receiver));
        panel.notice = Some((format!("asking {}\u{2026}", row.name), false));
    }

    fn drain_servers(&mut self) -> bool {
        let Some(panel) = self.servers_panel() else {
            return false;
        };
        let Some((id, receiver)) = panel.probing.as_ref() else {
            return false;
        };
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("the server could not be asked. Try again.".to_string())
            }
        };
        let id = id.clone();
        panel.probing = None;
        let notice = match answer {
            Err(sentence) => (sentence, true),
            Ok(probed) => match self.record.store.server_by_id(&id) {
                Ok(Some(mut row)) => {
                    row.kind = probed.kind;
                    row.dialect = probed.dialect;
                    row.default_model = row
                        .default_model
                        .take()
                        .filter(|model| probed.models.contains(model))
                        .or_else(|| probed.models.first().cloned());
                    let served = probed.models.len();
                    row.set_cached_models(&probed.models);
                    match self.record.store.upsert_server(&row) {
                        Ok(()) => (format!("{} answered: {served} model(s).", row.name), false),
                        Err(error) => (format!("the roster could not be written: {error}"), true),
                    }
                }
                Ok(None) => ("that row is no longer on the roster.".to_string(), true),
                Err(error) => (format!("the roster could not be read: {error}"), true),
            },
        };
        let selected = self.servers_panel().map(|it| it.selected).unwrap_or(0);
        self.open_servers_with(Some(notice));
        if let Some(panel) = self.servers_panel() {
            panel.selected = selected.min(panel.rows.len().saturating_sub(1));
        }
        true
    }

    pub(crate) fn offer_first_server(&mut self) {
        let empty = self
            .record
            .store
            .servers()
            .map(|rows| rows.is_empty())
            .unwrap_or(false);
        if !empty {
            return;
        }
        self.offer_first_server_form();
    }

    fn offer_first_server_form(&mut self) {
        self.open_add_server_scan(true);
    }

    fn open_add_server_scan(&mut self, first_run: bool) {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(sweep_lan());
        });
        self.overlay = Some(Overlay::AddServer(Box::new(AddServer {
            first_run,
            discovery: Some(receiver),
            ..AddServer::default()
        })));
    }

    pub(crate) fn add_server_mut(&mut self) -> Option<&mut AddServer> {
        match &mut self.overlay {
            Some(Overlay::AddServer(form)) => Some(form.as_mut()),
            _ => None,
        }
    }

    pub(crate) fn add_server_key(&mut self, code: KeyCode) {
        if self
            .add_server_mut()
            .is_some_and(|form| form.probe.is_some() || form.pairing.is_some())
        {
            return;
        }
        match code {
            KeyCode::Tab | KeyCode::Down => {
                if let Some(form) = self.add_server_mut() {
                    let fields = form.field_count();
                    form.field = (form.field + 1) % fields;
                }
            }
            KeyCode::BackTab | KeyCode::Up => {
                if let Some(form) = self.add_server_mut() {
                    let fields = form.field_count();
                    form.field = (form.field + fields - 1) % fields;
                }
            }
            KeyCode::Backspace => {
                if let Some(form) = self.add_server_mut() {
                    form.current().pop();
                }
            }
            KeyCode::Char(typed) => {
                if let Some(form) = self.add_server_mut() {
                    form.current().push(typed);
                }
            }
            KeyCode::Enter => self.save_server(),
            _ => {}
        }
    }

    fn save_server(&mut self) {
        let cloud_off = whelk_server_client::managed_policy::cloud_notice(&self.team_policy());
        let Some(form) = self.add_server_mut() else {
            return;
        };
        if form.probe.is_some() || form.pairing.is_some() {
            return;
        }
        // A pasted code wins: a roster code adds the servers it names, a seat
        // invite opens the seat join. Enter from any field reads the code.
        if form.has_code_field() && !form.code.trim().is_empty() {
            self.continue_from_code();
            return;
        }
        // The probe already answered, and the form was kept open to ask for
        // the workspace: this Enter writes the row with whatever was typed.
        if let Some(probed) = form.asking_workspace.take() {
            self.write_server(probed);
            return;
        }
        if let Some((base, key)) = form.cloud_key_probe_target() {
            if let Some(cloud_off) = cloud_off {
                form.problem = Some(cloud_off);
                return;
            }
            form.cloud = true;
            form.problem = None;
            let (sender, receiver) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = sender.send(probe(base, &key));
            });
            form.probe = Some(receiver);
            return;
        }
        let Some(base_url) = form.base_url() else {
            form.problem = Some(
                "that is not an address Whelk can reach. Try 127.0.0.1:41235 for a \
                 Whelk Server on this machine, or a full http:// or https:// address."
                    .to_string(),
            );
            return;
        };
        let typed_key = form.api_key.trim().to_string();
        form.problem = None;

        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(probe(&base_url, &typed_key));
        });
        form.probe = Some(receiver);
    }

    /// A pasted code or `whelk://` link: a seat invite opens the seat join, a
    /// roster code probes its addresses and applies the ones that answer.
    fn continue_from_code(&mut self) {
        let raw = {
            let Some(form) = self.add_server_mut() else {
                return;
            };
            form.code.trim().to_string()
        };
        if raw.is_empty() {
            return;
        }
        // One front door: whelk-core folds the seat and pairing codes into one
        // decode, so a single field accepts either and never guesses.
        let code = match whelk_core::pairing::decode_connection_code(raw.clone()) {
            whelk_core::pairing::ConnectionCode::Seat { .. } => {
                self.route_seat_invite(&raw);
                return;
            }
            whelk_core::pairing::ConnectionCode::Pairing { code } => code,
            whelk_core::pairing::ConnectionCode::Unrecognized { problem } => {
                let sentence = crate::roster::problem_sentence(&problem);
                if let Some(form) = self.add_server_mut() {
                    form.problem = Some(sentence);
                }
                return;
            }
        };
        let probe_code = code.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(crate::roster::reachable_set(&probe_code));
        });
        if let Some(form) = self.add_server_mut() {
            form.problem = None;
            form.pairing = Some((code, receiver));
        }
    }

    /// A seat invite pasted into the add-server flow hands off to the seat
    /// join, prefilled, so the person only confirms their name.
    fn route_seat_invite(&mut self, raw: &str) {
        let report = self.seat_report_now();
        let servers: Vec<(String, String, String)> = self
            .record
            .store
            .servers()
            .unwrap_or_default()
            .into_iter()
            .map(|server| (server.id, server.name, server.base_url))
            .collect();
        let holder = self
            .stored(crate::seat::SEAT_HOLDER_KEY)
            .unwrap_or_default();
        self.overlay = Some(Overlay::Seat(SeatPanel {
            report,
            join: Some(JoinForm {
                invite: raw.to_string(),
                holder,
                servers,
                server: 0,
                field: 0,
                problem: None,
            }),
            joining: None,
            inviting: None,
            invite: None,
            notice: None,
        }));
    }

    /// The roster probe finished: apply the reachable rows and report, then
    /// close the form. Mirrors the Linux client's apply step.
    pub(crate) fn drain_pairing(&mut self) -> bool {
        let ready = {
            let Some(form) = self.add_server_mut() else {
                return false;
            };
            let Some((_, receiver)) = form.pairing.as_ref() else {
                return false;
            };
            match receiver.try_recv() {
                Ok(up) => Some(up),
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
            }
        };
        let Some(form) = self.add_server_mut() else {
            return false;
        };
        let Some((code, _)) = form.pairing.take() else {
            return false;
        };
        let Some(up) = ready else {
            form.problem = Some(
                "The servers in that code could not be reached. Nothing was added.".to_string(),
            );
            return true;
        };
        let from_list = form.from_list;
        let first_run = form.first_run;
        let existing: Vec<(String, String)> = self
            .record
            .store
            .servers()
            .unwrap_or_default()
            .into_iter()
            .map(|row| (row.base_url, row.id))
            .collect();
        let policy = self.team_policy();
        let outcome = {
            let store = &self.record.store;
            let effects = crate::roster::Effects {
                reachable: &|url| up.contains(url),
                add_server: &|server| {
                    whelk_server_client::managed_policy::allows_server(
                        &policy,
                        &server.kind,
                        &server.base_url,
                    ) && store.upsert_server(&server).is_ok()
                },
                store_key: &|id, token| whelk_record::key::store_server_key(id, token).is_ok(),
                add_preset: &|preset| store.upsert_preset(&preset).is_ok(),
                existing,
                mint_id: &|_prefix: &str| whelk_record::mint_server_id(),
                now: now_ms(),
            };
            crate::roster::apply(&code, &effects)
        };
        let notice = (
            crate::roster::sentences(&outcome).join(" "),
            outcome.added == 0,
        );
        if outcome.added > 0 {
            self.backfill_missing_models();
            self.refresh_managed_policy();
        }
        if from_list {
            self.open_servers_with(Some(notice));
        } else {
            self.overlay = None;
            if first_run && outcome.added > 0 && self.conversations.is_empty() {
                self.start_conversation();
            }
            self.notice = Some(notice);
        }
        true
    }

    fn open_partner_form(&mut self) {
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((
                "Add a Whelk Server first (^N). A partner grant is minted on the server you run."
                    .to_string(),
                true,
            ));
            return;
        };
        let base = server.base_url.clone();
        let token = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer = whelk_server_client::served_models(&base, token.as_deref())
                .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = sender.send(answer);
        });
        let mut form = PartnerForm {
            server,
            partner: String::new(),
            rate: "0".to_string(),
            expires_hours: "24".to_string(),
            renewable: false,
            field: PartnerField::Partner,
            models: Vec::new(),
            picked: std::collections::HashSet::new(),
            cursor: 0,
            problem: None,
            loading: Some(receiver),
            minting: None,
            grant: None,
            grants: Vec::new(),
            grant_cursor: 0,
            confirm_revoke: None,
            grants_loading: None,
            revoking: None,
        };
        form.load_grants();
        self.overlay = Some(Overlay::Partner(Box::new(form)));
    }

    pub(crate) fn partner_mut(&mut self) -> Option<&mut PartnerForm> {
        match &mut self.overlay {
            Some(Overlay::Partner(form)) => Some(form.as_mut()),
            _ => None,
        }
    }

    pub(crate) fn partner_key(&mut self, code: KeyCode) {
        if self
            .partner_mut()
            .is_some_and(|form| form.minting.is_some() || form.grant.is_some())
        {
            return;
        }
        if let Some(form) = self
            .partner_mut()
            .filter(|form| form.field == PartnerField::Grants)
        {
            if !matches!(code, KeyCode::Tab | KeyCode::BackTab | KeyCode::Enter)
                || form.confirm_revoke.is_some()
            {
                form.grants_key(code);
                return;
            }
        }
        match code {
            KeyCode::Enter => self.mint_partner(),
            KeyCode::Tab => {
                if let Some(form) = self.partner_mut() {
                    form.next_field(true);
                }
            }
            KeyCode::BackTab => {
                if let Some(form) = self.partner_mut() {
                    form.next_field(false);
                }
            }
            _ => {
                let Some(form) = self.partner_mut() else {
                    return;
                };
                if form.field == PartnerField::Renewable {
                    if code == KeyCode::Char(' ') {
                        form.renewable = !form.renewable;
                    }
                } else if form.field == PartnerField::Models {
                    match code {
                        KeyCode::Up => form.cursor = form.cursor.saturating_sub(1),
                        KeyCode::Down => {
                            form.cursor =
                                (form.cursor + 1).min(form.models.len().saturating_sub(1));
                        }
                        KeyCode::Char(' ')
                            if !form.models.is_empty() && !form.picked.insert(form.cursor) =>
                        {
                            form.picked.remove(&form.cursor);
                        }
                        _ => {}
                    }
                } else {
                    match code {
                        KeyCode::Backspace => {
                            if let Some(text) = form.text_field() {
                                text.pop();
                            }
                        }
                        KeyCode::Char(typed) => {
                            if let Some(text) = form.text_field() {
                                text.push(typed);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn mint_partner(&mut self) {
        let Some(form) = self.partner_mut() else {
            return;
        };
        if form.minting.is_some() || form.loading.is_some() {
            return;
        }
        let (models, rate, expires) = match form.scope() {
            Ok(scope) => scope,
            Err(problem) => {
                form.problem = Some(problem);
                return;
            }
        };
        form.problem = None;
        let base = form.server.base_url.clone();
        let token = if form.server.has_api_key {
            whelk_record::key::server_key(&form.server.id)
                .ok()
                .flatten()
        } else {
            None
        };
        let partner = form.partner.trim().to_string();
        let renewable = form.renewable;
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer = whelk_server_client::mint_partner_grant(
                &base,
                token.as_deref(),
                &partner,
                &models,
                rate,
                expires,
                renewable,
            )
            .map_err(|end| {
                end.said()
                    .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end))
            });
            let _ = sender.send(answer);
        });
        form.minting = Some(receiver);
    }

    fn drain_partner(&mut self) -> bool {
        let mut changed = false;
        if let Some(form) = self.partner_mut() {
            if let Some(receiver) = form.loading.as_ref() {
                match receiver.try_recv() {
                    Ok(Ok(models)) => {
                        form.models = models;
                        form.loading = None;
                        changed = true;
                    }
                    Ok(Err(problem)) => {
                        form.problem = Some(problem);
                        form.loading = None;
                        changed = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(_) => {
                        form.loading = None;
                        form.problem = Some("The model list could not be read.".to_string());
                        changed = true;
                    }
                }
            }
        }
        if let Some(form) = self.partner_mut() {
            if let Some(receiver) = form.minting.as_ref() {
                match receiver.try_recv() {
                    Ok(Ok(grant)) => {
                        form.grant = Some(grant);
                        form.minting = None;
                        if form.renewable {
                            form.load_grants();
                        }
                        changed = true;
                    }
                    Ok(Err(problem)) => {
                        form.problem = Some(problem);
                        form.minting = None;
                        changed = true;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(_) => {
                        form.minting = None;
                        form.problem = Some("The mint did not finish. Try again.".to_string());
                        changed = true;
                    }
                }
            }
        }
        if let Some(form) = self.partner_mut() {
            changed |= form.drain_grants();
        }
        changed
    }

    fn start_net_command(&mut self, action: whelk_core::composer::NetAction) {
        if self.netting.is_some() {
            return;
        }
        self.notice = Some((
            "asking your server about the private network.".to_string(),
            false,
        ));
        if action == whelk_core::composer::NetAction::Status {
            self.notice = Some((crate::net::sentence(&crate::net::resting_state()), false));
            return;
        }
        let inputs = match crate::net::inputs(&self.record.store) {
            Ok(inputs) => inputs,
            Err(refusal) => {
                self.notice = Some((crate::net::sentence(&refusal), true));
                return;
            }
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(crate::net::run_with(&inputs, action));
        });
        self.netting = Some(receiver);
    }

    fn drain_netting(&mut self) -> bool {
        let Some(receiver) = self.netting.as_ref() else {
            return false;
        };
        let outcome = match receiver.try_recv() {
            Ok(outcome) => outcome,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.netting = None;
                self.notice = Some((
                    "the private network could not be asked. Try again.".to_string(),
                    true,
                ));
                return true;
            }
        };
        self.netting = None;
        let refused = matches!(
            outcome,
            whelk_server_client::overlay::OverlayState::Refused { .. }
        );
        self.notice = Some((crate::net::sentence(&outcome), refused));
        true
    }

    fn toggle_dictation(&mut self) {
        if let Some(recording) = self.recording.take() {
            let samples = recording.finish();
            self.notice = Some(("Transcribing.".to_string(), false));
            let model = std::env::var("WHELK_WHISPER_MODEL").unwrap_or_default();
            let (sender, receiver) = std::sync::mpsc::channel();
            self.transcribing = Some(receiver);
            std::thread::spawn(move || {
                let result = whelk_speech::Transcriber::load(std::path::Path::new(&model))
                    .map_err(|error| error.to_string())
                    .and_then(|transcriber| {
                        transcriber
                            .transcribe(&samples)
                            .map_err(|error| error.to_string())
                    });
                let _ = sender.send(result);
            });
            return;
        }
        let model = std::env::var("WHELK_WHISPER_MODEL").unwrap_or_default();
        if model.is_empty() {
            self.notice = Some((
                "No speech model is set. Point WHELK_WHISPER_MODEL at a whisper .bin, then press ^D."
                    .to_string(),
                true,
            ));
            return;
        }
        match whelk_speech::Recording::start() {
            Ok(recording) => {
                self.recording = Some(recording);
                self.notice = Some(("Listening. Press ^D to stop.".to_string(), false));
            }
            Err(error) => self.notice = Some((error.to_string(), true)),
        }
    }

    fn drain_transcribing(&mut self) -> bool {
        let Some(receiver) = self.transcribing.as_ref() else {
            return false;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.transcribing = None;
                return true;
            }
        };
        self.transcribing = None;
        match result {
            Ok(text) if !text.is_empty() => {
                if !self.typed.is_empty() && !self.typed.ends_with(' ') {
                    self.typed.push(' ');
                }
                self.typed.push_str(&text);
                self.notice = None;
            }
            Ok(_) => self.notice = Some(("Nothing was heard. Try again.".to_string(), false)),
            Err(error) => self.notice = Some((error, true)),
        }
        true
    }

    fn toggle_meeting(&mut self) {
        if let Some((mic, system)) = self.meeting.take() {
            let mic_samples = mic.finish();
            let system_samples = system.map(|recording| recording.finish());
            self.notice = Some(("Transcribing the meeting.".to_string(), false));
            let model = std::env::var("WHELK_WHISPER_MODEL").unwrap_or_default();
            let (sender, receiver) = std::sync::mpsc::channel();
            self.meeting_transcribing = Some(receiver);
            std::thread::spawn(move || {
                let result = whelk_speech::Transcriber::load(std::path::Path::new(&model))
                    .map_err(|error| error.to_string())
                    .and_then(|transcriber| {
                        let me = transcriber
                            .transcribe(&mic_samples)
                            .map_err(|error| error.to_string())?;
                        let others = match system_samples {
                            Some(samples) => transcriber
                                .transcribe(&samples)
                                .map_err(|error| error.to_string())?,
                            None => String::new(),
                        };
                        let mut segments = Vec::new();
                        if !me.trim().is_empty() {
                            segments.push(whelk_core::meeting::MeetingSegment {
                                side: whelk_core::meeting::MeetingSide::Me,
                                text: me,
                                at_ms: 0,
                            });
                        }
                        if !others.trim().is_empty() {
                            segments.push(whelk_core::meeting::MeetingSegment {
                                side: whelk_core::meeting::MeetingSide::Others,
                                text: others,
                                at_ms: 1,
                            });
                        }
                        let transcript = whelk_core::meeting::render_meeting(segments);
                        Ok(whelk_core::meeting::meeting_seed(None, transcript))
                    });
                let _ = sender.send(result);
            });
            return;
        }
        let model = std::env::var("WHELK_WHISPER_MODEL").unwrap_or_default();
        if model.is_empty() {
            self.notice = Some((
                "No speech model is set. Point WHELK_WHISPER_MODEL at a whisper .bin, then start a meeting."
                    .to_string(),
                true,
            ));
            return;
        }
        let mic = match whelk_speech::Recording::start() {
            Ok(recording) => recording,
            Err(error) => {
                self.notice = Some((error.to_string(), true));
                return;
            }
        };
        let system = whelk_speech::input_devices()
            .into_iter()
            .find(|name| name.to_lowercase().contains("monitor"))
            .and_then(|name| whelk_speech::Recording::start_named(&name).ok());
        let sides = if system.is_some() {
            "both sides"
        } else {
            "your side only; no system-audio source found"
        };
        self.meeting = Some((mic, system));
        self.notice = Some((
            format!("Recording the meeting ({sides}). Press ^M to stop."),
            false,
        ));
    }

    fn drain_meeting(&mut self) -> bool {
        let Some(receiver) = self.meeting_transcribing.as_ref() else {
            return false;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.meeting_transcribing = None;
                return true;
            }
        };
        self.meeting_transcribing = None;
        match result {
            Ok(seed) if !seed.trim().is_empty() => {
                self.typed = seed;
                self.notice = Some((
                    "Meeting notes are ready. Review and send.".to_string(),
                    false,
                ));
            }
            Ok(_) => {
                self.notice = Some(("The meeting had nothing to transcribe.".to_string(), false))
            }
            Err(error) => self.notice = Some((error, true)),
        }
        true
    }

    pub(crate) fn drain_discovery(&mut self) -> bool {
        let Some(form) = self.add_server_mut() else {
            return false;
        };
        let Some(receiver) = form.discovery.as_ref() else {
            return false;
        };
        let found = match receiver.try_recv() {
            Ok(found) => found,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                form.discovery = None;
                return false;
            }
        };
        form.discovery = None;
        if form.address.trim().is_empty() {
            if let Some(first) = found.first() {
                form.address = first.base_url.clone();
            }
        }
        form.discovered = found;
        true
    }

    pub(crate) fn drain_probe(&mut self) -> bool {
        let Some(form) = self.add_server_mut() else {
            return false;
        };
        let Some(receiver) = form.probe.as_ref() else {
            return false;
        };
        let answer = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                form.probe = None;
                form.problem = Some("the address could not be tested. Try again.".to_string());
                return true;
            }
        };
        form.probe = None;
        let cloud = form.cloud;
        let probed = match answer {
            Ok(mut probed) => {
                if cloud {
                    probed.kind = whelk_record::store::KIND_ANTHROPIC.to_string();
                }
                probed
            }
            Err(sentence) => {
                form.problem = Some(sentence);
                form.cloud = false;
                return true;
            }
        };
        // A Whelk Server is asked for its workspace before the row is
        // written, so a first run can open armed; a model server has none.
        if probed.kind == whelk_record::store::KIND_WHELK_HUB && form.workspace.trim().is_empty() {
            form.asking_workspace = Some(probed);
            form.field = AddServer::WORKSPACE_FIELD;
            form.problem = None;
            return true;
        }
        self.write_server(probed);
        true
    }

    pub(crate) fn write_server(&mut self, probed: Probed) {
        let policy = self.team_policy();
        let Some(form) = self.add_server_mut() else {
            return;
        };
        let cloud = form.cloud;
        let base_url = if cloud {
            ANTHROPIC_BASE.to_string()
        } else {
            let Some(base_url) = form.base_url() else {
                return;
            };
            base_url
        };
        if let Some(refused) =
            whelk_server_client::managed_policy::add_refusal(&policy, &probed.kind, &base_url)
        {
            form.problem = Some(refused);
            form.cloud = false;
            return;
        }
        let typed_name = form.name.trim().to_string();
        let typed_key = if cloud {
            form.cloud_key.trim().to_string()
        } else {
            form.api_key.trim().to_string()
        };
        let typed_workspace =
            match whelk_core::workspace_path::workspace_path(form.workspace.clone()) {
                Ok(path) => path.unwrap_or_default(),
                Err(_) => {
                    form.problem = Some(
                        "The workspace must be an absolute path, or start with ~.".to_string(),
                    );
                    return;
                }
            };
        let typed_model = form.model.trim().to_string();
        let existing = form.existing.clone();
        let first_run = form.first_run;
        let from_list = form.from_list;
        let chat_only =
            probed.kind == whelk_record::store::KIND_WHELK_HUB && typed_workspace.is_empty();

        // A default model is one the server just said it serves; a name it
        // does not serve would fail on the first turn instead of here.
        if !typed_model.is_empty() && !probed.models.contains(&typed_model) {
            form.problem = Some(if probed.models.is_empty() {
                format!("{typed_model} cannot be the default: the server lists no models.")
            } else {
                format!(
                    "{typed_model} is not a model this server serves. It serves: {}.",
                    probed.models.join(", ")
                )
            });
            return;
        }

        let id = existing
            .as_ref()
            .map(|it| it.id.clone())
            .unwrap_or_else(whelk_record::mint_server_id);
        if !typed_key.is_empty() {
            if let Err(error) = whelk_record::key::store_server_key(&id, &typed_key) {
                if let Some(form) = self.add_server_mut() {
                    form.problem = Some(error.to_string());
                }
                return;
            }
        }
        let kept_key = existing.as_ref().is_some_and(|it| it.has_api_key);
        let default_model = if typed_model.is_empty() {
            existing
                .as_ref()
                .and_then(|it| it.default_model.clone())
                .filter(|model| probed.models.contains(model))
                .or_else(|| probed.models.first().cloned())
        } else {
            Some(typed_model)
        };
        let server = whelk_record::store::Server {
            id,
            name: if !typed_name.is_empty() {
                typed_name
            } else if cloud {
                "Anthropic (Claude, cloud)".to_string()
            } else {
                base_url.clone()
            },
            base_url,
            kind: probed.kind,
            dialect: probed.dialect,
            default_model,
            has_api_key: !typed_key.is_empty() || kept_key,
            workspace: if typed_workspace.is_empty() {
                None
            } else {
                Some(typed_workspace)
            },
            cached_models_json: whelk_record::store::models_json(&probed.models),
            created_at: existing.as_ref().map_or_else(now_ms, |it| it.created_at),
            shared_from: existing.as_ref().and_then(|it| it.shared_from.clone()),
        };
        match self.record.store.upsert_server(&server) {
            Ok(()) => {
                if first_run
                    && existing.is_none()
                    && self.stored(crate::approvals::APPROVAL_POLICY_KEY).is_none()
                {
                    let _ = self.record.store.set_setting(
                        crate::approvals::APPROVAL_POLICY_KEY,
                        &crate::approvals::stored(crate::approvals::recommended()),
                    );
                }
                let notice = (
                    if existing.is_some() {
                        format!("{} was updated.", server.name)
                    } else if chat_only {
                        format!(
                            "{} is on this device's roster, for chat only: it has no workspace, so \
                             nothing opens a workspace until the add-workspace form (^A) names one.",
                            server.name
                        )
                    } else {
                        format!("{} is on this device's roster", server.name)
                    },
                    false,
                );
                self.backfill_missing_models();
                if server.kind == whelk_record::store::KIND_WHELK_HUB {
                    self.refresh_managed_policy();
                }
                if from_list {
                    self.open_servers_with(Some(notice));
                } else {
                    self.overlay = None;
                    if first_run && existing.is_none() && self.conversations.is_empty() {
                        self.start_conversation();
                    }
                    self.notice = Some(notice);
                }
            }
            Err(error) => {
                if let Some(form) = self.add_server_mut() {
                    form.problem = Some(format!("the roster could not be written: {error}"));
                }
            }
        }
    }

    pub(crate) fn stored(&self, key: &str) -> Option<String> {
        self.record
            .store
            .setting(key)
            .ok()
            .flatten()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    }

    fn seat_report_now(&mut self) -> crate::seat::SeatReport {
        let device_key = self.stored(crate::seat::SEAT_DEVICE_KEY);
        let lease = self.stored(crate::seat::SEAT_LEASE_KEY);
        let now = crate::seat::now_seconds();
        let seen = self
            .stored(crate::seat::SEAT_CLOCK_KEY)
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(0);
        let _ = self.record.store.set_setting(
            crate::seat::SEAT_CLOCK_KEY,
            &crate::seat::bump(seen, now).to_string(),
        );
        crate::seat::roster_report(lease.as_deref(), device_key.as_deref(), now, seen)
    }

    pub(crate) fn toggle_seat(&mut self) {
        if matches!(self.overlay, Some(Overlay::Seat(_))) {
            self.overlay = None;
            return;
        }
        let report = self.seat_report_now();
        self.overlay = Some(Overlay::Seat(SeatPanel {
            report,
            join: None,
            joining: None,
            inviting: None,
            invite: None,
            notice: None,
        }));
    }

    pub(crate) fn seat_key(&mut self, code: KeyCode) {
        if let Some(Overlay::Seat(panel)) = &self.overlay {
            if panel.joining.is_some() || panel.inviting.is_some() {
                return;
            }
        }
        let in_form = matches!(&self.overlay, Some(Overlay::Seat(panel)) if panel.join.is_some());
        if !in_form {
            match code {
                KeyCode::Char('i') | KeyCode::Char('I') => self.begin_invite(),
                KeyCode::Char('j') | KeyCode::Char('J') => self.open_join_form(),
                KeyCode::Char('l') | KeyCode::Char('L') => self.leave_team(),
                _ => {}
            }
            return;
        }
        let Some(Overlay::Seat(panel)) = &mut self.overlay else {
            return;
        };
        let Some(form) = &mut panel.join else {
            return;
        };
        match code {
            KeyCode::Tab | KeyCode::Down => form.field = (form.field + 1) % JoinForm::FIELDS,
            KeyCode::BackTab | KeyCode::Up => {
                form.field = (form.field + JoinForm::FIELDS - 1) % JoinForm::FIELDS
            }
            KeyCode::Left => {
                if form.field == JoinForm::SERVER_FIELD && !form.servers.is_empty() {
                    form.server = form.server.saturating_sub(1);
                }
            }
            KeyCode::Right => {
                if form.field == JoinForm::SERVER_FIELD && !form.servers.is_empty() {
                    form.server = (form.server + 1).min(form.servers.len() - 1);
                }
            }
            KeyCode::Backspace => {
                if let Some(field) = form.text_field() {
                    field.pop();
                }
            }
            KeyCode::Char(typed) => {
                if let Some(field) = form.text_field() {
                    field.push(typed);
                }
            }
            KeyCode::Enter => self.begin_join(),
            _ => {}
        }
    }

    fn begin_invite(&mut self) {
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            if let Some(Overlay::Seat(panel)) = &mut self.overlay {
                panel.notice = Some((
                    "Add a Whelk Server first (^N). An invite is made on the server you run."
                        .to_string(),
                    true,
                ));
            }
            return;
        };
        let base = server.base_url.clone();
        let token = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let answer =
                whelk_server_client::make_seat_invite(&base, token.as_deref()).map_err(|end| {
                    end.said()
                        .unwrap_or_else(|| whelk_server_client::sentence_for_end(&end))
                });
            let _ = sender.send(answer);
        });
        if let Some(Overlay::Seat(panel)) = &mut self.overlay {
            panel.invite = None;
            panel.inviting = Some(receiver);
            panel.notice = Some(("Making the invite...".to_string(), false));
        }
    }

    fn drain_seat_invite(&mut self) -> bool {
        let answer = {
            let Some(Overlay::Seat(panel)) = &self.overlay else {
                return false;
            };
            let Some(receiver) = &panel.inviting else {
                return false;
            };
            match receiver.try_recv() {
                Ok(answer) => answer,
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(
                    "Whelk could not make an invite. Check that your Whelk Server is reachable, \
                     then try again."
                        .to_string(),
                ),
            }
        };
        if let Some(Overlay::Seat(panel)) = &mut self.overlay {
            panel.inviting = None;
            match answer {
                Ok(made) => {
                    panel.invite = Some(made);
                    panel.notice = None;
                }
                Err(sentence) => panel.notice = Some((sentence, true)),
            }
        }
        true
    }

    fn open_join_form(&mut self) {
        let servers: Vec<(String, String, String)> = self
            .record
            .store
            .servers()
            .unwrap_or_default()
            .into_iter()
            .map(|server| (server.id, server.name, server.base_url))
            .collect();
        let holder = self
            .stored(crate::seat::SEAT_HOLDER_KEY)
            .unwrap_or_default();
        if let Some(Overlay::Seat(panel)) = &mut self.overlay {
            panel.notice = None;
            panel.join = Some(JoinForm {
                invite: String::new(),
                holder,
                servers,
                server: 0,
                field: 0,
                problem: None,
            });
        }
    }

    fn leave_team(&mut self) {
        let held = self.stored(crate::seat::SEAT_LEASE_KEY).is_some();
        if !held {
            return;
        }
        let mut trouble = None;
        for key in [
            crate::seat::SEAT_LEASE_KEY,
            crate::seat::SEAT_DEVICE_KEY,
            crate::seat::SEAT_SERVER_KEY,
            crate::seat::SEAT_HOLDER_KEY,
        ] {
            if let Err(error) = self.record.store.set_setting(key, "") {
                trouble = Some(error.to_string());
            }
        }
        let report = self.seat_report_now();
        if let Some(Overlay::Seat(panel)) = &mut self.overlay {
            panel.report = report;
            panel.join = None;
            panel.notice = Some(match trouble {
                None => (
                    "You gave up your seat. Whelk keeps working on this device.".to_string(),
                    false,
                ),
                Some(error) => (
                    format!(
                        "Your seat may not be fully removed from this device, so it may still hold \
                         it. ({error})"
                    ),
                    true,
                ),
            });
        }
    }

    pub(crate) fn resolve_join_target(
        &mut self,
        invite: &str,
        selected: usize,
        servers: &[(String, String, String)],
    ) -> Result<(String, Option<String>, String, String), String> {
        if let Some(decoded) = whelk_core::seat_invite::decode_seat_invite(invite.to_string()) {
            let trimmed = |value: &str| value.trim_end_matches('/').to_string();
            let matched = servers
                .iter()
                .find(|(_, _, base)| trimmed(base) == trimmed(&decoded.url));
            if let Some((id, _, base)) = matched {
                return Ok((
                    base.clone(),
                    whelk_record::key::server_key(id).ok().flatten(),
                    decoded.code,
                    id.clone(),
                ));
            }
            if decoded.url.trim().is_empty() {
                return Err(
                    "That invite link names no server. Pair the server with Ctrl-N, then \
                            join with the code."
                        .to_string(),
                );
            }
            let server_id = self.pair_invite_server(&decoded)?;
            let token = whelk_record::key::server_key(&server_id).ok().flatten();
            return Ok((decoded.url, token, decoded.code, server_id));
        }
        let Some((id, _, base)) = servers.get(selected) else {
            return Err(
                "Pair a Whelk Server with Ctrl-N first, then choose it here to join with a \
                        code."
                    .to_string(),
            );
        };
        Ok((
            base.clone(),
            whelk_record::key::server_key(id).ok().flatten(),
            invite.to_string(),
            id.clone(),
        ))
    }

    fn pair_invite_server(
        &mut self,
        invite: &whelk_core::seat_invite::SeatInvite,
    ) -> Result<String, String> {
        let id = whelk_record::mint_server_id();
        let server = whelk_record::store::Server {
            id: id.clone(),
            name: invite
                .label
                .as_deref()
                .map(str::trim)
                .filter(|label| !label.is_empty())
                .unwrap_or(&invite.url)
                .to_string(),
            base_url: invite.url.clone(),
            kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
            dialect: "generic".to_string(),
            default_model: None,
            has_api_key: false,
            workspace: None,
            cached_models_json: None,
            shared_from: None,
            created_at: now_ms(),
        };
        self.record.store.upsert_server(&server).map_err(|error| {
            format!("Whelk could not add your organization's server to this device. Try again. ({error})")
        })?;
        Ok(id)
    }

    fn set_server_workspace(&mut self, server_id: &str, workspace: &str) -> Result<(), String> {
        let Some(mut server) = self
            .record
            .store
            .server_by_id(server_id)
            .map_err(|error| format!("Whelk could not read the server row. ({error})"))?
        else {
            return Ok(());
        };
        server.workspace = Some(workspace.to_string());
        self.record
            .store
            .upsert_server(&server)
            .map_err(|error| format!("Whelk could not save the workspace on the server. ({error})"))
    }

    fn begin_join(&mut self) {
        let (invite, holder, server, servers) = {
            let Some(Overlay::Seat(panel)) = &self.overlay else {
                return;
            };
            let Some(form) = &panel.join else {
                return;
            };
            (
                form.invite.trim().to_string(),
                form.holder.trim().to_string(),
                form.server,
                form.servers.clone(),
            )
        };
        if invite.is_empty() || holder.is_empty() {
            if let Some(Overlay::Seat(panel)) = &mut self.overlay {
                if let Some(form) = &mut panel.join {
                    form.problem = Some("Enter the invite and your name, then join.".to_string());
                }
            }
            return;
        }
        let target = self.resolve_join_target(&invite, server, &servers);
        let (base_url, token, code, server_id) = match target {
            Ok(target) => target,
            Err(problem) => {
                if let Some(Overlay::Seat(panel)) = &mut self.overlay {
                    if let Some(form) = &mut panel.join {
                        form.problem = Some(problem);
                    }
                }
                return;
            }
        };

        let (sender, receiver) = std::sync::mpsc::channel();
        let redeemer = holder.clone();
        std::thread::spawn(move || {
            let outcome =
                match crate::seat::accept_seat(&base_url, token.as_deref(), &code, &redeemer) {
                    Err(error) => {
                        JoinOutcome::Failed(whelk_server_client::join_failure_sentence(&error))
                    }
                    Ok(lease) => JoinOutcome::Joined {
                        device_key: crate::seat::fetch_device_key(&base_url, Some(&lease)),
                        lease,
                        server_id,
                        holder: redeemer,
                    },
                };
            let _ = sender.send(outcome);
        });

        if let Some(Overlay::Seat(panel)) = &mut self.overlay {
            if let Some(form) = &mut panel.join {
                form.problem = None;
            }
            panel.joining = Some(receiver);
            panel.notice = Some(("Reading your seat...".to_string(), false));
        }
    }

    fn drain_seat_join(&mut self) -> bool {
        let outcome = {
            let Some(Overlay::Seat(panel)) = &self.overlay else {
                return false;
            };
            let Some(receiver) = &panel.joining else {
                return false;
            };
            match receiver.try_recv() {
                Ok(outcome) => outcome,
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => JoinOutcome::Failed(
                    "Whelk could not finish reading your seat. Try again.".to_string(),
                ),
            }
        };
        match outcome {
            JoinOutcome::Joined {
                lease,
                device_key,
                server_id,
                holder,
            } => {
                let mut trouble = None;
                for (key, value) in [
                    (crate::seat::SEAT_LEASE_KEY, lease.as_str()),
                    (
                        crate::seat::SEAT_DEVICE_KEY,
                        device_key.as_deref().unwrap_or_default(),
                    ),
                    (crate::seat::SEAT_SERVER_KEY, server_id.as_str()),
                    (crate::seat::SEAT_HOLDER_KEY, holder.as_str()),
                ] {
                    if let Err(error) = self.record.store.set_setting(key, value) {
                        trouble = Some(error.to_string());
                    }
                }
                let report = self.seat_report_now();
                if trouble.is_none() {
                    self.refresh_managed_policy();
                }
                if let Some(Overlay::Seat(panel)) = &mut self.overlay {
                    panel.joining = None;
                    panel.report = report;
                    match trouble {
                        None => {
                            panel.join = None;
                            panel.notice = Some(("Your seat is ready.".to_string(), false));
                        }
                        Some(error) => {
                            panel.notice = Some((
                                format!(
                                    "Your seat could not be saved to this device. Try again. \
                                     ({error})"
                                ),
                                true,
                            ));
                        }
                    }
                }
            }
            JoinOutcome::Failed(sentence) => {
                if let Some(Overlay::Seat(panel)) = &mut self.overlay {
                    panel.joining = None;
                    panel.notice = Some((sentence, true));
                }
            }
        }
        true
    }

    pub(crate) fn renew_seat_on_start(&mut self) {
        if self.stored(crate::seat::SEAT_LEASE_KEY).is_none() {
            return;
        }
        let (Some(server_id), Some(holder)) = (
            self.stored(crate::seat::SEAT_SERVER_KEY),
            self.stored(crate::seat::SEAT_HOLDER_KEY),
        ) else {
            return;
        };
        let Some(server) = self
            .record
            .store
            .servers()
            .unwrap_or_default()
            .into_iter()
            .find(|server| server.id == server_id)
        else {
            return;
        };
        let base_url = server.base_url.clone();
        let lease = self.stored(crate::seat::SEAT_LEASE_KEY);
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(crate::seat::renew_seat(&base_url, lease.as_deref(), &holder).ok());
        });
        self.seat_renew = Some(receiver);
    }

    fn drain_seat_renew(&mut self) -> bool {
        let fresh = {
            let Some(receiver) = &self.seat_renew else {
                return false;
            };
            match receiver.try_recv() {
                Ok(fresh) => fresh,
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.seat_renew = None;
                    return true;
                }
            }
        };
        self.seat_renew = None;
        let Some(lease) = fresh else {
            return true;
        };
        if self
            .record
            .store
            .set_setting(crate::seat::SEAT_LEASE_KEY, &lease)
            .is_err()
        {
            return true;
        }
        let now = crate::seat::now_seconds();
        let seen = self
            .stored(crate::seat::SEAT_CLOCK_KEY)
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(0);
        let _ = self.record.store.set_setting(
            crate::seat::SEAT_CLOCK_KEY,
            &crate::seat::bump(seen, now).to_string(),
        );
        if matches!(self.overlay, Some(Overlay::Seat(_))) {
            let report = self.seat_report_now();
            if let Some(Overlay::Seat(panel)) = &mut self.overlay {
                panel.report = report;
            }
        }
        true
    }

    fn sync_enabled_now(&self) -> bool {
        self.record
            .store
            .setting("sync_enabled")
            .ok()
            .flatten()
            .as_deref()
            == Some("1")
    }

    fn this_device_id(&self) -> Option<String> {
        whelk_record::key::device_key_bytes()
            .ok()
            .and_then(whelk_core::seal::device_public_key)
    }

    pub(crate) fn toggle_sync(&mut self) {
        if matches!(
            self.overlay,
            Some(Overlay::Sync(_)) | Some(Overlay::LinkDevice(_))
        ) {
            self.overlay = None;
            return;
        }
        let enabled = self.sync_enabled_now();
        let device = self.this_device_id();
        self.overlay = Some(Overlay::Sync(SyncPanel {
            enabled,
            device,
            syncing: None,
            notice: None,
        }));
    }

    fn refresh_sync_panel(&mut self, notice: Option<(String, bool)>) {
        let enabled = self.sync_enabled_now();
        if let Some(Overlay::Sync(panel)) = &mut self.overlay {
            panel.enabled = enabled;
            if notice.is_some() {
                panel.notice = notice;
            }
        }
    }

    fn sync_panel_key(&mut self, code: KeyCode) {
        let busy = matches!(&self.overlay, Some(Overlay::Sync(panel)) if panel.syncing.is_some());
        if busy {
            return;
        }
        let enabled = matches!(&self.overlay, Some(Overlay::Sync(panel)) if panel.enabled);
        match code {
            KeyCode::Char('e') | KeyCode::Char('E') if !enabled => self.enable_sync(),
            KeyCode::Char('l') | KeyCode::Char('L') => self.open_link_device(),
            KeyCode::Char('s') | KeyCode::Char('S') if enabled => self.begin_sync(),
            KeyCode::Char('x') | KeyCode::Char('X') if enabled => self.disable_sync(),
            _ => {}
        }
    }

    fn ensure_sync_key(&mut self) -> Result<Vec<u8>, String> {
        if let Some(bytes) =
            whelk_record::key::sync_key_bytes().map_err(|error| error.to_string())?
        {
            return Ok(bytes);
        }
        let hex = whelk_record::key::mint_sync_key();
        whelk_record::key::store_sync_key(&hex).map_err(|error| error.to_string())?;
        let _ = self.record.store.set_setting("sync_enabled", "1");
        whelk_record::key::sync_key_bytes()
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "This device could not read the sync key it just made.".to_string())
    }

    fn enable_sync(&mut self) {
        match self.ensure_sync_key() {
            Ok(_) => {
                let _ = self.record.store.set_setting("sync_enabled", "1");
                self.refresh_sync_worker();
                self.refresh_sync_panel(Some((
                    "Sync is on for this device. Link another device to move your history, settings \
                     and presets to it."
                        .to_string(),
                    false,
                )));
            }
            Err(error) => self.refresh_sync_panel(Some((
                format!("This device could not turn sync on. Try again. ({error})"),
                true,
            ))),
        }
    }

    fn disable_sync(&mut self) {
        let _ = self.record.store.set_setting("sync_enabled", "");
        self.refresh_sync_worker();
        self.refresh_sync_panel(Some((
            "Sync is paused on this device. The sync key stays on this device. \
             Turn it back on to resume."
                .to_string(),
            false,
        )));
    }

    pub(crate) fn refresh_sync_worker(&mut self) {
        if !self.sync_enabled_now() {
            self.sync = None;
            return;
        }
        let Ok((base_url, token, member)) = self.sync_inputs() else {
            self.sync = None;
            return;
        };
        let Some(device) = self.this_device_id() else {
            self.sync = None;
            return;
        };
        let Ok(Some(sync_key)) = whelk_record::key::sync_key_bytes() else {
            self.sync = None;
            return;
        };
        self.sync = Some(crate::sync_worker::SyncWorker::start(
            crate::sync_worker::SyncInputs {
                base_url,
                token,
                member,
                sync_key,
                device,
            },
        ));
    }

    pub(crate) fn drain_sync_worker(&mut self) -> bool {
        self.sync.as_mut().is_some_and(|worker| worker.drain())
    }

    pub(crate) fn start_sync_invite_probe(&mut self) {
        self.sync_invite = None;
        self.sync_invite_probe = None;
        if self.sync_enabled_now() {
            return;
        }
        let Ok((base_url, token, member)) = self.sync_inputs() else {
            return;
        };
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let active =
                whelk_sync_fold::sync_activity(&base_url, token.as_deref(), member.as_deref()).ok();
            let _ = sender.send(active);
        });
        self.sync_invite_probe = Some(receiver);
    }

    pub(crate) fn drain_sync_invite(&mut self) -> bool {
        let Some(receiver) = self.sync_invite_probe.as_ref() else {
            return false;
        };
        match receiver.try_recv() {
            Ok(active) => {
                self.sync_invite = active;
                self.sync_invite_probe = None;
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.sync_invite_probe = None;
                false
            }
        }
    }

    pub(crate) fn start_away_probe(&mut self) {
        self.away = None;
        self.away_probe = None;
        let Ok((base_url, token, member)) = self.sync_inputs() else {
            return;
        };
        let since = away_last_seen();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let away = whelk_server_client::while_away(
                &base_url,
                token.as_deref(),
                member.as_deref(),
                since,
            )
            .ok();
            let _ = sender.send(away);
        });
        self.away_probe = Some(receiver);
    }

    pub(crate) fn drain_away(&mut self) -> bool {
        let Some(receiver) = self.away_probe.as_ref() else {
            return false;
        };
        match receiver.try_recv() {
            Ok(away) => {
                self.away = away;
                self.away_probe = None;
                if self.away.is_some() {
                    mark_away_seen();
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.away_probe = None;
                false
            }
        }
    }

    /// A one-line terminal summary of what changed since this device last
    /// opened (WHK-1913). The terminal shows the counts and the person opens
    /// the sessions with the existing keys; the richer clients list each row.
    pub(crate) fn away_summary(&self) -> Option<String> {
        let away = self.away.as_ref()?;
        let parts = [
            (away.finished.len(), "finished"),
            (away.waiting.len(), "waiting"),
            (away.approvals.len(), "approvals"),
            (away.facts.len(), "new facts"),
        ];
        let shown: Vec<String> = parts
            .iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, word)| format!("{count} {word}"))
            .collect();
        if shown.is_empty() {
            return None;
        }
        Some(format!("while you were away: {}", shown.join(", ")))
    }

    pub(crate) fn sync_circle_exists(&self) -> Option<bool> {
        if self.sync_enabled_now() {
            return None;
        }
        self.sync_invite
    }

    pub(crate) fn sync_status(&self) -> Option<&whelk_core::sync_status::SyncStatus> {
        self.sync.as_ref().map(|worker| worker.status())
    }

    pub(crate) fn open_link_device(&mut self) {
        self.overlay = Some(Overlay::LinkDevice(Box::new(LinkForm::choosing())));
    }

    fn sync_inputs(&self) -> Result<(String, Option<String>, Option<String>), String> {
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            return Err(
                "This device holds no Whelk Server, so there is nowhere to sync. Press Ctrl-N to \
                 add your server."
                    .to_string(),
            );
        };
        let member = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let token = crate::arm::seat_aware(&self.record.store, &server.id, member.clone());
        Ok((server.base_url, token, member))
    }

    fn begin_sync(&mut self) {
        let (base_url, token, member) = match self.sync_inputs() {
            Ok(inputs) => inputs,
            Err(problem) => {
                self.refresh_sync_panel(Some((problem, true)));
                return;
            }
        };
        let Some(device) = self.this_device_id() else {
            self.refresh_sync_panel(Some((
                "This device has no name of its own yet, so it did not sync. Unlock the keyring \
                 and try again."
                    .to_string(),
                true,
            )));
            return;
        };
        let sync_key = match whelk_record::key::sync_key_bytes() {
            Ok(Some(key)) => key,
            _ => {
                self.refresh_sync_panel(Some((
                    "Turn sync on for this device first, then sync.".to_string(),
                    true,
                )));
                return;
            }
        };

        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let outcome = (|| -> Result<(), String> {
                let path = whelk_record::record_path();
                let key = whelk_record::key::database_key().map_err(|error| error.to_string())?;
                let mut store = whelk_record::store::Store::open(&path, &key)
                    .map_err(|error| error.to_string())?;
                store.adopt_device_key(whelk_record::key::device_key_bytes().ok());
                whelk_sync_fold::sync_all(
                    &mut store,
                    &base_url,
                    token.as_deref(),
                    member.as_deref(),
                    &sync_key,
                    &device,
                )
                .map_err(fold_sentence)
            })();
            let _ = sender.send(outcome);
        });

        if let Some(Overlay::Sync(panel)) = &mut self.overlay {
            panel.syncing = Some(receiver);
            panel.notice = Some(("Syncing with your server...".to_string(), false));
        }
    }

    fn drain_sync(&mut self) -> bool {
        let outcome = {
            let Some(Overlay::Sync(panel)) = &self.overlay else {
                return false;
            };
            let Some(receiver) = &panel.syncing else {
                return false;
            };
            match receiver.try_recv() {
                Ok(outcome) => outcome,
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Err("This device could not finish syncing. Try again.".to_string())
                }
            }
        };
        let notice = match outcome {
            Ok(()) => {
                if let Ok(fresh) = self.record.conversations() {
                    self.conversations = fresh;
                }
                self.ledger.diff = self.stored_diff_palette();
                self.load_selected();
                (
                    "Your devices are up to date. History moved through your server.".to_string(),
                    false,
                )
            }
            Err(sentence) => (sentence, true),
        };
        if let Some(Overlay::Sync(panel)) = &mut self.overlay {
            panel.syncing = None;
            panel.notice = Some(notice);
        }
        true
    }

    fn start_holder(&mut self) {
        let sync_key = match self.ensure_sync_key() {
            Ok(key) => key,
            Err(error) => {
                if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                    form.notice = Some((
                        format!("This device could not make a sync key. Try again. ({error})"),
                        true,
                    ));
                }
                return;
            }
        };
        let (base_url, token, member) = match self.sync_inputs() {
            Ok(inputs) => inputs,
            Err(problem) => {
                if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                    form.notice = Some((problem, true));
                }
                return;
            }
        };

        let (stage_tx, stage_rx) = std::sync::mpsc::channel();
        let (confirm_tx, confirm_rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let token = token.as_deref();
            let member = member.as_deref();
            let holder = match whelk_sync_fold::link::holder_offer(&base_url, token, member) {
                Ok(holder) => holder,
                Err(error) => {
                    let _ = stage_tx.send(LinkStage::Failed(link_sentence(error)));
                    return;
                }
            };
            let _ = stage_tx.send(LinkStage::Offered(holder.id().to_string()));
            let code = match whelk_sync_fold::link::holder_code(&holder, &base_url, token, member) {
                Ok(code) => code,
                Err(error) => {
                    let _ = stage_tx.send(LinkStage::Failed(link_sentence(error)));
                    return;
                }
            };
            let _ = stage_tx.send(LinkStage::Coded(code));
            if confirm_rx.recv().is_err() {
                return;
            }
            match whelk_sync_fold::link::holder_deliver(
                &holder, &base_url, token, member, &sync_key,
            ) {
                Ok(()) => {
                    let _ = stage_tx.send(LinkStage::Linked(None));
                }
                Err(error) => {
                    let _ = stage_tx.send(LinkStage::Failed(link_sentence(error)));
                }
            }
        });

        if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
            form.role = LinkRole::Holder;
            form.stages = Some(stage_rx);
            form.confirm = Some(confirm_tx);
            form.notice = Some(("Opening a link on your server...".to_string(), false));
        }
    }

    fn start_joiner(&mut self) {
        let id = match &self.overlay {
            Some(Overlay::LinkDevice(form)) => form.typed_id.trim().to_string(),
            _ => return,
        };
        if id.is_empty() {
            if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                form.notice = Some((
                    "Enter the link id the other device shows.".to_string(),
                    true,
                ));
            }
            return;
        }
        let (base_url, token, member) = match self.sync_inputs() {
            Ok(inputs) => inputs,
            Err(problem) => {
                if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                    form.notice = Some((problem, true));
                }
                return;
            }
        };

        let (stage_tx, stage_rx) = std::sync::mpsc::channel();
        let (confirm_tx, confirm_rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let token = token.as_deref();
            let member = member.as_deref();
            let joiner = match whelk_sync_fold::link::joiner_begin(&base_url, token, member, &id) {
                Ok(joiner) => joiner,
                Err(error) => {
                    let _ = stage_tx.send(LinkStage::Failed(link_sentence(error)));
                    return;
                }
            };
            let code = match whelk_sync_fold::link::joiner_code(&joiner, &base_url, token, member) {
                Ok(code) => code,
                Err(error) => {
                    let _ = stage_tx.send(LinkStage::Failed(link_sentence(error)));
                    return;
                }
            };
            let _ = stage_tx.send(LinkStage::Coded(code));
            if confirm_rx.recv().is_err() {
                return;
            }
            match whelk_sync_fold::link::joiner_receive(&joiner, &base_url, token, member) {
                Ok(bytes) => {
                    let _ = stage_tx.send(LinkStage::Linked(Some(bytes_to_hex(&bytes))));
                }
                Err(error) => {
                    let _ = stage_tx.send(LinkStage::Failed(link_sentence(error)));
                }
            }
        });

        if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
            form.stages = Some(stage_rx);
            form.confirm = Some(confirm_tx);
            form.notice = Some(("Reaching the other device...".to_string(), false));
        }
    }

    fn confirm_link(&mut self) {
        let (sender, role) = {
            let Some(Overlay::LinkDevice(form)) = &mut self.overlay else {
                return;
            };
            if form.code.is_none() {
                return;
            }
            (form.confirm.take(), form.role)
        };
        let Some(sender) = sender else {
            return;
        };
        let _ = sender.send(());
        if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
            form.notice = Some((
                match role {
                    LinkRole::Joiner => "Codes match. Receiving the key...".to_string(),
                    _ => "Codes match. Sending the key...".to_string(),
                },
                false,
            ));
        }
    }

    pub(crate) fn link_device_key(&mut self, code: KeyCode) {
        let (running, role, has_code) = {
            let Some(Overlay::LinkDevice(form)) = &self.overlay else {
                return;
            };
            if form.done {
                return;
            }
            (form.running(), form.role, form.code.is_some())
        };
        if running {
            if has_code && code == KeyCode::Enter {
                self.confirm_link();
            }
            return;
        }
        match role {
            LinkRole::Choosing => match code {
                KeyCode::Up | KeyCode::BackTab => {
                    if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.choice = form.choice.saturating_sub(1);
                    }
                }
                KeyCode::Down | KeyCode::Tab => {
                    if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.choice = (form.choice + 1).min(LinkForm::CHOICES - 1);
                    }
                }
                KeyCode::Enter => {
                    let choice = match &self.overlay {
                        Some(Overlay::LinkDevice(form)) => form.choice,
                        _ => return,
                    };
                    if choice == 0 {
                        self.start_holder();
                    } else if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.role = LinkRole::Joiner;
                        form.notice = None;
                    }
                }
                _ => {}
            },
            LinkRole::Joiner => match code {
                KeyCode::Backspace => {
                    if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.typed_id.pop();
                    }
                }
                KeyCode::Char(typed) => {
                    if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.typed_id.push(typed);
                    }
                }
                KeyCode::Enter => self.start_joiner(),
                _ => {}
            },
            LinkRole::Holder => {}
        }
    }

    fn drain_link_device(&mut self) -> bool {
        let mut changed = false;
        loop {
            let stage = {
                let Some(Overlay::LinkDevice(form)) = &self.overlay else {
                    return changed;
                };
                let Some(receiver) = &form.stages else {
                    return changed;
                };
                match receiver.try_recv() {
                    Ok(stage) => stage,
                    Err(std::sync::mpsc::TryRecvError::Empty) => return changed,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                            if !form.done {
                                form.stages = None;
                                form.confirm = None;
                                let already_failed = form
                                    .notice
                                    .as_ref()
                                    .map(|(_, failed)| *failed)
                                    .unwrap_or(false);
                                if !already_failed {
                                    form.notice = Some((
                                        "The link ended before it finished. Start it again on \
                                         both devices."
                                            .to_string(),
                                        true,
                                    ));
                                }
                            }
                        }
                        return true;
                    }
                }
            };
            changed = true;
            match stage {
                LinkStage::Offered(id) => {
                    if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.shown_id = Some(id);
                        form.notice = Some((
                            "Scan the QR code on your other device, or type this link id there."
                                .to_string(),
                            false,
                        ));
                    }
                }
                LinkStage::Coded(value) => {
                    if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.code = Some(value);
                        form.notice = Some((
                            "Check the code matches on both devices, then press Enter.".to_string(),
                            false,
                        ));
                    }
                }
                LinkStage::Linked(maybe_key) => {
                    let mut trouble = None;
                    if let Some(hex) = maybe_key {
                        if let Err(error) = whelk_record::key::store_sync_key(&hex) {
                            trouble = Some(error.to_string());
                        }
                    }
                    let _ = self.record.store.set_setting("sync_enabled", "1");
                    self.refresh_sync_worker();
                    if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.done = true;
                        form.stages = None;
                        form.confirm = None;
                        form.code = None;
                        form.notice = Some(match trouble {
                            None => (
                                "This device is linked. Choose Cross-device sync, then Sync now, \
                                 to move your history, settings and presets."
                                    .to_string(),
                                false,
                            ),
                            Some(error) => (
                                format!(
                                    "The devices agreed, but this device could not save the key. \
                                     Try again. ({error})"
                                ),
                                true,
                            ),
                        });
                    }
                }
                LinkStage::Failed(sentence) => {
                    if let Some(Overlay::LinkDevice(form)) = &mut self.overlay {
                        form.stages = None;
                        form.confirm = None;
                        form.notice = Some((sentence, true));
                    }
                }
            }
        }
    }

    fn search_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up => {
                if let Some(search) = self.search_mut() {
                    search.selected = search.selected.saturating_sub(1);
                }
            }
            KeyCode::Down => {
                if let Some(search) = self.search_mut() {
                    if search.selected + 1 < search.results.hits.len() {
                        search.selected += 1;
                    }
                }
            }
            KeyCode::Enter => self.open_hit(),
            KeyCode::Backspace => {
                if let Some(search) = self.search_mut() {
                    search.query.pop();
                }
                self.run_search();
            }
            KeyCode::Char(typed) => {
                if let Some(search) = self.search_mut() {
                    search.query.push(typed);
                }
                self.run_search();
            }
            _ => {}
        }
    }

    fn toggle_archive(&mut self) {
        if matches!(self.overlay, Some(Overlay::Archive(_))) {
            self.overlay = None;
            return;
        }
        self.overlay = Some(Overlay::Archive(ArchivePanel::new()));
    }

    fn archive_is_working(&self) -> bool {
        matches!(&self.overlay, Some(Overlay::Archive(panel)) if panel.working.is_some())
    }

    pub(crate) fn archive_panel(&mut self) -> Option<&mut ArchivePanel> {
        match &mut self.overlay {
            Some(Overlay::Archive(panel)) => Some(panel),
            _ => None,
        }
    }

    fn archive_key(&mut self, code: KeyCode) {
        if self
            .archive_panel()
            .is_some_and(|panel| panel.working.is_some())
        {
            return;
        }
        let Some(panel) = self.archive_panel() else {
            return;
        };
        if panel.mode == ArchiveMode::Menu {
            match code {
                KeyCode::Up | KeyCode::BackTab => panel.menu = 0,
                KeyCode::Down | KeyCode::Tab => panel.menu = 1,
                KeyCode::Enter => {
                    panel.mode = if panel.menu == 0 {
                        ArchiveMode::Export
                    } else {
                        ArchiveMode::Import
                    };
                    panel.field = 0;
                    panel.notice = None;
                }
                _ => {}
            }
            return;
        }
        match code {
            KeyCode::Tab | KeyCode::Down => {
                let fields = panel.fields();
                panel.field = (panel.field + 1) % fields;
            }
            KeyCode::BackTab | KeyCode::Up => {
                let fields = panel.fields();
                panel.field = (panel.field + fields - 1) % fields;
            }
            KeyCode::Backspace => {
                if let Some(field) = panel.current() {
                    field.pop();
                }
            }
            KeyCode::Char(typed) => {
                if let Some(field) = panel.current() {
                    field.push(typed);
                }
            }
            KeyCode::Enter => self.run_archive(),
            _ => {}
        }
    }

    pub(crate) fn run_archive(&mut self) {
        let Some(panel) = self.archive_panel() else {
            return;
        };
        let mode = panel.mode;
        let path = panel.path.trim().to_string();
        let passphrase = panel.passphrase.clone();
        if path.is_empty() {
            panel.notice = Some(("Type the path to a file first.".to_string(), true));
            return;
        }
        if passphrase.is_empty() {
            panel.notice = Some((whelk_record::archive::PASSPHRASE_REQUIRED.to_string(), true));
            return;
        }
        if mode == ArchiveMode::Export && passphrase != panel.again {
            panel.notice = Some((whelk_record::archive::PASSPHRASE_MISMATCH.to_string(), true));
            return;
        }

        match mode {
            ArchiveMode::Export => {
                let plaintext = match whelk_record::archive::plaintext(&self.record.store, now_ms())
                {
                    Ok(bytes) => bytes,
                    Err(failure) => {
                        if let Some(panel) = self.archive_panel() {
                            panel.notice = Some((failure.to_string(), true));
                        }
                        return;
                    }
                };
                let (sender, receiver) = std::sync::mpsc::channel();
                let target = std::path::PathBuf::from(&path);
                std::thread::spawn(move || {
                    let sealed = whelk_record::seal::seal(&plaintext, &passphrase);
                    let outcome = match sealed {
                        Ok(bytes) => std::fs::write(&target, &bytes).map_err(|error| {
                            format!(
                                "That file could not be written, so nothing was saved. ({error})"
                            )
                        }),
                        Err(failure) => Err(failure.to_string()),
                    };
                    let _ = sender.send(ArchiveJob::Exported(outcome));
                });
                if let Some(panel) = self.archive_panel() {
                    panel.working = Some(receiver);
                    panel.notice = Some((whelk_record::archive::EXPORT_WORKING.to_string(), false));
                }
            }
            ArchiveMode::Import => {
                let sealed = match std::fs::read(&path) {
                    Ok(bytes) => bytes,
                    Err(_) => {
                        if let Some(panel) = self.archive_panel() {
                            panel.notice =
                                Some((whelk_record::archive::UNREADABLE.to_string(), true));
                        }
                        return;
                    }
                };
                let (sender, receiver) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let opened = whelk_record::seal::open(&sealed, &passphrase)
                        .map_err(|failure| failure.to_string());
                    let _ = sender.send(ArchiveJob::Opened(opened));
                });
                if let Some(panel) = self.archive_panel() {
                    panel.working = Some(receiver);
                    panel.notice = Some((whelk_record::archive::IMPORT_WORKING.to_string(), false));
                }
            }
            ArchiveMode::Menu => {}
        }
    }

    pub(crate) fn drain_archive(&mut self) -> bool {
        let job = match self
            .archive_panel()
            .and_then(|panel| panel.working.as_ref())
        {
            Some(receiver) => match receiver.try_recv() {
                Ok(job) => job,
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if let Some(panel) = self.archive_panel() {
                        let lost = if panel.mode == ArchiveMode::Import {
                            whelk_record::archive::IMPORT_FAILED
                        } else {
                            whelk_record::archive::EXPORT_LOST
                        };
                        panel.working = None;
                        panel.notice = Some((lost.to_string(), true));
                    }
                    return true;
                }
            },
            None => return false,
        };
        match job {
            ArchiveJob::Exported(result) => {
                if let Some(panel) = self.archive_panel() {
                    panel.working = None;
                    panel.notice = Some(match result {
                        Ok(()) => (whelk_record::archive::EXPORT_DONE.to_string(), false),
                        Err(sentence) => (sentence, true),
                    });
                }
            }
            ArchiveJob::Opened(result) => {
                let written = match result {
                    Ok(plaintext) => whelk_record::archive::write(
                        &mut self.record.store,
                        &plaintext,
                        &whelk_record::mint_id,
                    )
                    .map(|count| whelk_record::archive::import_sentence(&count))
                    .map_err(|failure| failure.to_string()),
                    Err(sentence) => Err(sentence),
                };
                if let Ok(fresh) = self.record.conversations() {
                    self.conversations = fresh;
                }
                self.load_selected();
                if let Some(panel) = self.archive_panel() {
                    panel.working = None;
                    panel.notice = Some(match written {
                        Ok(sentence) => (sentence, false),
                        Err(sentence) => (sentence, true),
                    });
                }
            }
        }
        true
    }

    fn toggle_artifacts(&mut self) {
        if matches!(self.overlay, Some(Overlay::Artifacts(_))) {
            self.overlay = None;
            return;
        }
        self.overlay = Some(Overlay::Artifacts(ArtifactsPanel {
            rows: whelk_record::archive::artifacts(&self.record.store, "Conversation".to_string()),
            selected: 0,
            exporting: false,
            path: String::new(),
            notice: None,
        }));
    }

    fn artifacts_panel(&mut self) -> Option<&mut ArtifactsPanel> {
        match &mut self.overlay {
            Some(Overlay::Artifacts(panel)) => Some(panel),
            _ => None,
        }
    }

    fn artifacts_key(&mut self, code: KeyCode) {
        let Some(panel) = self.artifacts_panel() else {
            return;
        };
        if panel.exporting {
            match code {
                KeyCode::Backspace => {
                    panel.path.pop();
                }
                KeyCode::Char(typed) => panel.path.push(typed),
                KeyCode::Enter => self.write_artifact(),
                _ => {}
            }
            return;
        }
        match code {
            KeyCode::Up => panel.selected = panel.selected.saturating_sub(1),
            KeyCode::Down => {
                if panel.selected + 1 < panel.rows.len() {
                    panel.selected += 1;
                }
            }
            KeyCode::Enter => {
                if let Some(entry) = panel.rows.get(panel.selected) {
                    panel.path = artifact_filename(&entry.title);
                    panel.exporting = true;
                    panel.notice = None;
                }
            }
            _ => {}
        }
    }

    pub(crate) fn write_artifact(&mut self) {
        let Some(panel) = self.artifacts_panel() else {
            return;
        };
        let path = panel.path.trim().to_string();
        if path.is_empty() {
            panel.notice = Some(("Type a path to write the file to.".to_string(), true));
            return;
        }
        let Some(entry) = panel.rows.get(panel.selected) else {
            return;
        };
        let html = entry.html.clone();
        let title = entry.title.clone();
        match std::fs::write(&path, html.as_bytes()) {
            Ok(()) => {
                panel.exporting = false;
                panel.notice = Some((format!("Wrote \"{title}\" to {path}."), false));
            }
            Err(error) => {
                panel.notice = Some((
                    format!("That file could not be written, so nothing was saved. ({error})"),
                    true,
                ));
            }
        }
    }

    fn toggle_sessions(&mut self) {
        if matches!(self.overlay, Some(Overlay::Sessions(_))) {
            self.overlay = None;
            return;
        }
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((crate::arm::ArmError::NoHub.to_string(), true));
            return;
        };
        let member = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let token = crate::arm::seat_aware(&self.record.store, &server.id, member.clone());
        let (sender, receiver) = std::sync::mpsc::channel();
        let base = server.base_url.clone();
        std::thread::spawn(move || {
            // Flatten the nested groups into display order (each session, then
            // its subagents) so the panel's row index still maps to a session.
            let flattened = whelk_server_client::list_session_groups(
                &base,
                token.as_deref(),
                member.as_deref(),
            )
            .map(|groups| {
                let mut flat = Vec::new();
                for group in groups {
                    flat.push(group.session);
                    flat.extend(group.children);
                }
                flat
            });
            let _ = sender.send(flattened);
        });
        self.overlay = Some(Overlay::Sessions(SessionsPanel {
            rows: Vec::new(),
            selected: 0,
            loading: Some(receiver),
            notice: None,
            sharing: None,
            link: None,
        }));
    }

    fn drain_sessions(&mut self) -> bool {
        let Some(Overlay::Sessions(panel)) = &mut self.overlay else {
            return false;
        };
        let Some(receiver) = &panel.loading else {
            return false;
        };
        match receiver.try_recv() {
            Ok(Ok(rows)) => {
                panel.notice = rows
                    .is_empty()
                    .then(|| ("No live sessions on your server yet.".to_string(), false));
                panel.rows = rows;
                panel.selected = 0;
                panel.loading = None;
            }
            Ok(Err(end)) => {
                panel.notice = Some((whelk_server_client::sentence_for_end(&end), true));
                panel.loading = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                panel.notice = Some((
                    "Whelk could not read the sessions. Try again.".to_string(),
                    true,
                ));
                panel.loading = None;
            }
        }
        true
    }

    fn sessions_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up => {
                if let Some(Overlay::Sessions(panel)) = &mut self.overlay {
                    panel.selected = panel.selected.saturating_sub(1);
                }
            }
            KeyCode::Down => {
                if let Some(Overlay::Sessions(panel)) = &mut self.overlay {
                    if panel.selected + 1 < panel.rows.len() {
                        panel.selected += 1;
                    }
                }
            }
            KeyCode::Enter => self.attach_selected_session(),
            KeyCode::Char('s') => self.share_selected_session(true),
            KeyCode::Char('u') => self.share_selected_session(false),
            KeyCode::Char('t') => {
                if let Some(Overlay::Sessions(panel)) = &self.overlay {
                    if let Some(row) = panel.rows.get(panel.selected) {
                        let id = row.session_id.clone();
                        self.open_trace(id);
                    }
                }
            }
            _ => {}
        }
    }

    fn toggle_waiting(&mut self) {
        if matches!(self.overlay, Some(Overlay::Waiting(_))) {
            self.overlay = None;
            return;
        }
        self.overlay = Some(Overlay::Waiting(WaitingPanel {
            fold: self.waiting_fold(),
            selected: 0,
        }));
    }

    fn waiting_fold(&self) -> whelk_core::waiting::WaitingFold {
        self.record
            .store
            .waiting_logs()
            .map(whelk_core::waiting::fold_waiting)
            .unwrap_or_default()
    }

    pub(crate) fn refresh_waiting(&mut self) {
        if !matches!(self.overlay, Some(Overlay::Waiting(_))) {
            return;
        }
        let fold = self.waiting_fold();
        if let Some(Overlay::Waiting(panel)) = &mut self.overlay {
            panel.selected = panel.selected.min(fold.items.len().saturating_sub(1));
            panel.fold = fold;
        }
    }

    fn waiting_key(&mut self, code: KeyCode) {
        let Some(Overlay::Waiting(panel)) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Up => panel.selected = panel.selected.saturating_sub(1),
            KeyCode::Down => {
                if panel.selected + 1 < panel.fold.items.len() {
                    panel.selected += 1;
                }
            }
            KeyCode::Char(typed @ '1'..='9') => {
                if let Some(item) = panel.fold.items.get(panel.selected).cloned() {
                    self.send_answer(
                        &item.conversation_id,
                        &item.request,
                        typed as usize - '1' as usize,
                    );
                }
            }
            KeyCode::Enter => {
                let Some(id) = panel
                    .fold
                    .items
                    .get(panel.selected)
                    .map(|item| item.conversation_id.clone())
                else {
                    return;
                };
                if let Some(index) = self.conversations.iter().position(|c| c.id == id) {
                    self.overlay = None;
                    self.selected = index;
                    self.load_selected();
                }
            }
            _ => {}
        }
    }

    fn attach_selected_session(&mut self) {
        let summary = {
            let Some(Overlay::Sessions(panel)) = &self.overlay else {
                return;
            };
            if panel.loading.is_some() {
                return;
            }
            match panel.rows.get(panel.selected) {
                Some(summary) => summary.clone(),
                None => return,
            }
        };
        match crate::arm::attach(&mut self.record.store, &summary) {
            Ok((conversation, armed, since)) => {
                self.overlay = None;
                self.enter_attached(&conversation, armed, since);
                self.notice = Some(("Attached.".to_string(), false));
            }
            Err(why) => {
                if let Some(Overlay::Sessions(panel)) = &mut self.overlay {
                    panel.notice = Some((why.to_string(), true));
                }
            }
        }
    }

    fn enter_attached(&mut self, conversation: &str, armed: crate::arm::Armed, since: i64) {
        if !self.armed.contains_key(conversation) {
            self.start_driver(conversation, armed, since);
        }
        if let Ok(fresh) = self.record.conversations() {
            self.conversations = fresh;
        }
        if let Some(index) = self
            .conversations
            .iter()
            .position(|it| it.id == conversation)
        {
            self.selected = index;
            self.load_selected();
        }
    }

    fn focused_children(&self) -> Vec<whelk_core::projection::ChildSessionView> {
        let Some(focus) = &self.tool_focus else {
            return Vec::new();
        };
        self.transcript
            .messages
            .iter()
            .flat_map(|message| &message.segments)
            .find_map(|segment| match segment {
                Segment::ToolCall(call) if &call.id == focus => Some(call.children.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn open_child(&mut self, index: usize) {
        let Some(child) = self.focused_children().into_iter().nth(index) else {
            return;
        };
        let (workspace, model) = {
            let conversation = self.current().map(|it| it.id.clone()).unwrap_or_default();
            let workspace = self
                .armed
                .get(&conversation)
                .map(|session| session.workspace.clone())
                .unwrap_or_default();
            let model = self
                .current()
                .and_then(|it| it.model_id.clone())
                .unwrap_or_default();
            (workspace, model)
        };
        match crate::arm::attach_to(
            &mut self.record.store,
            &child.session_id,
            &workspace,
            &model,
        ) {
            Ok((conversation, armed, since)) => {
                self.tool_focus = None;
                self.enter_attached(&conversation, armed, since);
                self.notice = Some(("Opened the child session.".to_string(), false));
            }
            Err(why) => self.notice = Some((why.to_string(), true)),
        }
    }

    fn toggle_about(&mut self) {
        if matches!(self.overlay, Some(Overlay::About { .. })) {
            self.overlay = None;
            return;
        }
        self.overlay = Some(Overlay::About { scroll: 0 });
    }

    fn toggle_diff(&mut self) {
        if matches!(self.overlay, Some(Overlay::Changes(_))) {
            self.overlay = None;
            return;
        }
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            self.notice = Some(("no chat yet. Press ^B to start one.".to_string(), true));
            return;
        };
        let Some(session) = self.armed.get(&conversation) else {
            self.notice = Some((
                "this chat has no workspace, so it has no working tree. Add one from the ^K palette."
                    .to_string(),
                true,
            ));
            return;
        };
        let target = whelk_server_client::changes::Target {
            base: session.base_url.clone(),
            token: session.token.clone(),
            member: session.member.clone(),
            session: session.session_id.clone(),
        };
        self.overlay = Some(Overlay::Changes(Box::new(
            crate::changes::ChangesPanel::open(target),
        )));
    }

    fn drain_changes(&mut self) -> bool {
        match &mut self.overlay {
            Some(Overlay::Changes(panel)) => panel.drain(),
            _ => false,
        }
    }

    fn open_tools(&mut self) {
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((
                "Add a Whelk Server first (^N). Tools are reviewed on the server you run."
                    .to_string(),
                true,
            ));
            return;
        };
        let token = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        self.overlay = Some(Overlay::Tools(Box::new(crate::tools::ToolsPanel::open(
            server.base_url.clone(),
            token,
        ))));
    }

    fn drain_tools(&mut self) -> bool {
        match &mut self.overlay {
            Some(Overlay::Tools(panel)) => panel.drain(),
            _ => false,
        }
    }

    fn open_health(&mut self) {
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((
                "Add a Whelk Server first (^N). Health is read from the server you run."
                    .to_string(),
                true,
            ));
            return;
        };
        let token = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        self.overlay = Some(Overlay::Health(Box::new(crate::health::HealthPanel::open(
            server.base_url.clone(),
            token,
        ))));
    }

    fn setup_target(&mut self) -> Option<(String, Option<String>)> {
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((
                "Add a Whelk Server first (^N). Connectors are set on the server you run."
                    .to_string(),
                true,
            ));
            return None;
        };
        let token = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        Some((server.base_url.clone(), token))
    }

    fn open_connector_setup(&mut self) {
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((
                "Add a Whelk Server first (^N). Connectors are set on the server you run."
                    .to_string(),
                true,
            ));
            return;
        };
        let base = server.base_url.clone();
        let (token, member) = crate::arm::credentials(&self.record.store, &server);
        self.overlay = Some(Overlay::ConnectorSetup(Box::new(
            crate::setup::ConnectorSetupPanel::open(base, token, member),
        )));
    }

    fn open_mcp_servers(&mut self) {
        if let Some((base, token)) = self.setup_target() {
            self.overlay = Some(Overlay::McpServers(Box::new(crate::setup::McpPanel::open(
                base, token,
            ))));
        }
    }

    fn drain_setup(&mut self) -> bool {
        match &mut self.overlay {
            Some(Overlay::ConnectorSetup(panel)) => panel.drain(),
            Some(Overlay::McpServers(panel)) => panel.drain(),
            _ => false,
        }
    }

    fn connector_setup_key(&mut self, code: KeyCode) {
        if let Some(Overlay::ConnectorSetup(panel)) = &mut self.overlay {
            panel.key(code);
        }
    }

    fn mcp_servers_key(&mut self, code: KeyCode) {
        if let Some(Overlay::McpServers(panel)) = &mut self.overlay {
            panel.key(code);
        }
    }

    fn drain_health(&mut self) -> bool {
        match &mut self.overlay {
            Some(Overlay::Health(panel)) => panel.drain(),
            _ => false,
        }
    }

    fn health_key(&mut self, code: KeyCode) {
        if let Some(Overlay::Health(panel)) = &mut self.overlay {
            panel.key(code);
        }
    }

    fn tools_key(&mut self, code: KeyCode) {
        if let Some(Overlay::Tools(panel)) = &mut self.overlay {
            panel.key(code);
        }
    }

    fn changes_key(&mut self, code: KeyCode) {
        if let Some(Overlay::Changes(panel)) = &mut self.overlay {
            panel.key(code);
        }
    }

    fn about_key(&mut self, code: KeyCode) {
        let Some(Overlay::About { scroll }) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Up => *scroll = scroll.saturating_sub(1),
            KeyCode::Down => *scroll = scroll.saturating_add(1),
            KeyCode::PageUp => *scroll = scroll.saturating_sub(10),
            KeyCode::PageDown => *scroll = scroll.saturating_add(10),
            _ => {}
        }
    }

    fn open_palette(&mut self) {
        if matches!(self.overlay, Some(Overlay::Palette(_))) {
            self.overlay = None;
            return;
        }
        self.overlay = Some(Overlay::Palette(Palette {
            query: String::new(),
            selected: 0,
        }));
    }

    fn palette_actions() -> [(&'static str, &'static str, PaletteAction); 40] {
        [
            ("Start a chat", "^B", PaletteAction::NewConversation),
            ("Retry the last turn", "", PaletteAction::Retry),
            ("Retry later", "", PaletteAction::RetryLater),
            (
                "Continue on another route",
                "",
                PaletteAction::ContinueOnRoute,
            ),
            (
                "Drop the first queued message",
                "",
                PaletteAction::DropFollowUp,
            ),
            ("Rename this chat", "", PaletteAction::Rename),
            ("Add a workspace", "", PaletteAction::Arm),
            ("Stop the running turn", "Esc", PaletteAction::Stop),
            (
                "Rewind the workspace to the last checkpoint",
                "asks first",
                PaletteAction::Rewind,
            ),
            (
                "Export this chat to the typed path",
                "asks first",
                PaletteAction::Export,
            ),
            (
                "Export this chat as JSON to the typed path",
                "asks first",
                PaletteAction::ExportJson,
            ),
            (
                "Start a new sealed chat from here",
                "",
                PaletteAction::SealedCopy,
            ),
            ("Changes", "^Y", PaletteAction::Diff),
            ("Change the diff colors", "", PaletteAction::DiffColors),
            ("Change the units", "", PaletteAction::Units),
            ("Keys", "^W", PaletteAction::Help),
            ("Copy the last answer", "", PaletteAction::CopyAnswer),
            ("Mark the last answer good", "", PaletteAction::Accept),
            ("Mark the last answer bad", "", PaletteAction::Reject),
            ("Correct the last answer", "", PaletteAction::Correct),
            ("Search chats", "^F", PaletteAction::Search),
            ("Connectors", "", PaletteAction::Connectors),
            ("Presets", "^P", PaletteAction::Presets),
            ("Projects", "", PaletteAction::Projects),
            ("Sessions on the server", "^S", PaletteAction::Sessions),
            ("Waiting for you", "^L", PaletteAction::Waiting),
            ("Servers", "^N", PaletteAction::Servers),
            ("Server health and models", "", PaletteAction::Health),
            ("Set up connectors", "", PaletteAction::ConnectorSetup),
            ("MCP servers", "", PaletteAction::McpServers),
            ("Review tools", "", PaletteAction::Tools),
            ("Approve a partner app", "", PaletteAction::Partner),
            ("Cross-device sync", "", PaletteAction::Sync),
            ("Server seat", "^T", PaletteAction::Seat),
            ("Archive: export or import", "^R", PaletteAction::Archive),
            ("Artifacts", "^G", PaletteAction::Artifacts),
            ("Documents", "", PaletteAction::Documents),
            ("Agents", "", PaletteAction::Agents),
            ("Board of this project", "", PaletteAction::Board),
            ("About Whelk", "", PaletteAction::About),
        ]
    }

    pub(crate) fn palette_entries(&self, query: &str) -> Vec<(String, String, PaletteAction)> {
        let needle = query.trim().to_lowercase();
        let hit = |text: &str| needle.is_empty() || text.to_lowercase().contains(&needle);
        let mut out = Vec::new();
        for (index, conversation) in self.conversations.iter().enumerate() {
            if hit(&conversation.title) {
                out.push((
                    conversation.title.clone(),
                    "chat".to_string(),
                    PaletteAction::Switch(index),
                ));
            }
        }
        if let Some(name) = self.off_connector_name() {
            let label = format!("Turn on {name}");
            if hit(&label) {
                out.push((label, String::new(), PaletteAction::EnableConnector));
            }
        }
        for (label, hint, action) in Self::palette_actions() {
            if hit(label) {
                out.push((label.to_string(), hint.to_string(), action));
            }
        }
        out
    }

    fn off_connector_name(&self) -> Option<String> {
        let error = self.transcript.turn_error.as_ref()?;
        if error.message_key != Some(whelk_core::event::ErrorReason::ConnectorOff) {
            return None;
        }
        error.message_args.as_ref()?.get("name").cloned()
    }

    pub(crate) fn enable_off_connector(&mut self) {
        let target = {
            let Some(error) = self.transcript.turn_error.as_ref() else {
                return;
            };
            if error.message_key != Some(whelk_core::event::ErrorReason::ConnectorOff) {
                return;
            }
            let Some(id) = error
                .message_args
                .as_ref()
                .and_then(|args| args.get("connector"))
                .cloned()
            else {
                return;
            };
            let Some(conversation) = self.current().map(|it| it.id.clone()) else {
                return;
            };
            let Some(armed) = self.armed.get(&conversation) else {
                return;
            };
            (
                id,
                armed.base_url.clone(),
                armed.token.clone(),
                armed.member.clone(),
                armed.session_id.clone(),
            )
        };
        let (id, base, token, member, session) = target;
        let policy = self.team_policy();
        if !whelk_server_client::managed_policy::allows_connector(&policy, &id) {
            self.notice = Some((
                whelk_server_client::managed_policy::connectors_limited(
                    &whelk_server_client::managed_policy::owner(&policy),
                ),
                true,
            ));
            return;
        }
        if whelk_server_client::set_connector(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session,
            &id,
            true,
        )
        .is_err()
        {
            self.notice = Some((
                "could not turn on the connector. Open the Connectors view.".to_string(),
                false,
            ));
            return;
        }
        self.retry_last_turn();
    }

    fn palette_key(&mut self, code: KeyCode) {
        let count = {
            let Some(Overlay::Palette(palette)) = &self.overlay else {
                return;
            };
            self.palette_entries(&palette.query).len()
        };
        let Some(Overlay::Palette(palette)) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Up => palette.selected = palette.selected.saturating_sub(1),
            KeyCode::Down => {
                if palette.selected + 1 < count {
                    palette.selected += 1;
                }
            }
            KeyCode::Backspace => {
                palette.query.pop();
                palette.selected = 0;
            }
            KeyCode::Char(typed) => {
                palette.query.push(typed);
                palette.selected = 0;
            }
            KeyCode::Enter => self.run_palette(),
            _ => {}
        }
    }

    fn run_palette(&mut self) {
        let action = {
            let Some(Overlay::Palette(palette)) = &self.overlay else {
                return;
            };
            self.palette_entries(&palette.query)
                .get(palette.selected)
                .map(|(_, _, action)| *action)
        };
        let Some(action) = action else { return };
        self.overlay = None;
        match action {
            PaletteAction::Switch(index) => {
                self.selected = index;
                self.load_selected();
            }
            PaletteAction::Arm => self.toggle_armed(),
            PaletteAction::Rewind => self.ask(Destructive::Rewind),
            PaletteAction::Export => self.ask(Destructive::Export),
            PaletteAction::ExportJson => self.ask(Destructive::ExportJson),
            PaletteAction::Stop => {
                if !self.stop_turn() {
                    self.notice = Some(("no turn is running.".to_string(), false));
                }
            }
            PaletteAction::Help => self.toggle_about(),
            PaletteAction::Rename => self.open_rename(),
            PaletteAction::Retry => self.retry_last_turn(),
            PaletteAction::EnableConnector => self.enable_off_connector(),
            PaletteAction::RetryLater => self.retry_later(),
            PaletteAction::ContinueOnRoute => self.continue_on_route(),
            PaletteAction::DropFollowUp => self.drop_follow_up(),
            PaletteAction::Diff => self.toggle_diff(),
            PaletteAction::DiffColors => self.next_diff_palette(),
            PaletteAction::Units => self.next_unit_system(),
            PaletteAction::Accept => self.judge_last(whelk_core::event::VerdictKind::Accept, None),
            PaletteAction::Reject => self.judge_last(whelk_core::event::VerdictKind::Reject, None),
            PaletteAction::Correct => self.open_correct_form(),
            PaletteAction::Search => self.toggle_search(),
            PaletteAction::Connectors => self.toggle_connectors(),
            PaletteAction::Presets => self.toggle_presets(),
            PaletteAction::Projects => self.toggle_projects(),
            PaletteAction::Sessions => self.toggle_sessions(),
            PaletteAction::Waiting => self.toggle_waiting(),
            PaletteAction::Servers => self.toggle_servers(),
            PaletteAction::NewConversation => self.start_conversation(),
            PaletteAction::SealedCopy => self.start_sealed_copy(),
            PaletteAction::CopyAnswer => self.copy_last_answer(),
            PaletteAction::Seat => self.toggle_seat(),
            PaletteAction::Sync => self.toggle_sync(),
            PaletteAction::Partner => self.open_partner_form(),
            PaletteAction::Tools => self.open_tools(),
            PaletteAction::ConnectorSetup => self.open_connector_setup(),
            PaletteAction::McpServers => self.open_mcp_servers(),
            PaletteAction::Health => self.open_health(),
            PaletteAction::Archive => self.toggle_archive(),
            PaletteAction::Artifacts => self.toggle_artifacts(),
            PaletteAction::Documents => self.toggle_documents(),
            PaletteAction::Agents => self.toggle_agents(),
            PaletteAction::Board => self.toggle_board(),
            PaletteAction::About => self.toggle_about(),
        }
    }

    pub(crate) fn next_diff_palette(&mut self) {
        use whelk_core::diff_palette::{diff_palette_label, diff_palette_wire, ALL_DIFF_PALETTES};
        let at = ALL_DIFF_PALETTES
            .iter()
            .position(|palette| *palette == self.ledger.diff)
            .unwrap_or(0);
        let next = ALL_DIFF_PALETTES[(at + 1) % ALL_DIFF_PALETTES.len()];
        self.ledger.diff = next;
        let label = diff_palette_label(next);
        self.notice = Some(
            match self
                .record
                .store
                .set_setting(DIFF_PALETTE_KEY, &diff_palette_wire(next))
            {
                Ok(()) => (format!("diff colors: {label}."), false),
                Err(error) => (
                    format!(
                        "diff colors: {label} until Whelk closes. This device could not save \
                         the choice ({error})."
                    ),
                    true,
                ),
            },
        );
    }

    pub(crate) fn stored_diff_palette(&self) -> whelk_core::diff_palette::DiffPalette {
        whelk_core::diff_palette::diff_palette_from_wire(self.stored(DIFF_PALETTE_KEY))
    }

    pub(crate) fn next_unit_system(&mut self) {
        use whelk_core::unit_system::{
            unit_system_from_wire, unit_system_wire, UnitSystem, UNIT_SYSTEM_KEY,
        };
        const ALL: [UnitSystem; 3] = [UnitSystem::System, UnitSystem::Metric, UnitSystem::Imperial];
        let current = unit_system_from_wire(self.stored(UNIT_SYSTEM_KEY));
        let at = ALL.iter().position(|s| *s == current).unwrap_or(0);
        let next = ALL[(at + 1) % ALL.len()];
        let wire = unit_system_wire(next);
        let label = match next {
            UnitSystem::System => "automatic",
            UnitSystem::Metric => "metric",
            UnitSystem::Imperial => "imperial",
        };
        whelk_server_client::apply_unit_system(Some(wire.clone()));
        self.notice = Some(
            match self.record.store.set_setting(UNIT_SYSTEM_KEY, &wire) {
                Ok(()) => (format!("units: {label}."), false),
                Err(error) => (
                    format!(
                        "units: {label} until Whelk closes. This device could not save the \
                         choice ({error})."
                    ),
                    true,
                ),
            },
        );
    }

    fn transcript_tool_ids(&self) -> Vec<whelk_core::event::ToolCallId> {
        self.transcript
            .messages
            .iter()
            .flat_map(|message| {
                message.segments.iter().filter_map(|segment| match segment {
                    Segment::ToolCall(call) => Some(call.id.clone()),
                    _ => None,
                })
            })
            .collect()
    }

    pub(crate) fn focus_next_tool(&mut self) {
        let ids = self.transcript_tool_ids();
        if ids.is_empty() {
            self.tool_focus = None;
            return;
        }
        let next = match &self.tool_focus {
            None => Some(ids.len() - 1),
            Some(current) => match ids.iter().position(|id| id == current) {
                Some(0) => None,
                Some(index) => Some(index - 1),
                None => Some(ids.len() - 1),
            },
        };
        self.tool_focus = next.map(|index| ids[index].clone());
    }

    pub(crate) fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> bool {
        let control = modifiers.contains(KeyModifiers::CONTROL);
        if code == KeyCode::Char('c') && control {
            self.abandon();
            return true;
        }
        if control && self.archive_is_working() {
            self.notice = Some((
                "the archive is still working. Wait for it; ^C quits.".to_string(),
                false,
            ));
            return false;
        }
        if let Some(Overlay::Confirm(action, _)) = &self.overlay {
            let action = *action;
            self.overlay = None;
            if code == KeyCode::Char('y') && !control {
                self.run_destructive(action);
            } else {
                self.notice = Some(("nothing was changed.".to_string(), false));
            }
            return false;
        }
        if control && self.global_key(code) {
            return false;
        }
        if code == KeyCode::Char('y') && modifiers.contains(KeyModifiers::CONTROL) {
            self.toggle_diff();
            return false;
        }
        if self.overlay.is_some() {
            if code == KeyCode::Esc {
                if matches!(&self.overlay, Some(Overlay::Archive(panel)) if panel.working.is_some())
                {
                    return false;
                }
                if let Some(Overlay::ConnectorSetup(panel)) = &mut self.overlay {
                    if panel.esc() {
                        return false;
                    }
                }
                if let Some(Overlay::Projects(picker)) = &mut self.overlay {
                    if picker.naming.take().is_some() {
                        return false;
                    }
                }
                self.overlay = None;
                return false;
            }
            self.overlay_key(code);
            return false;
        }
        if self.approval_key(code) {
            return false;
        }
        if control && self.edit_key(code) {
            return false;
        }
        let alt = modifiers.contains(KeyModifiers::ALT);
        if alt && self.tool_focus.is_some() {
            if let KeyCode::Char(typed @ '1'..='9') = code {
                self.open_child(typed as usize - '1' as usize);
                return false;
            }
        }
        match code {
            KeyCode::Esc => {
                if self.picker.take().is_some() {
                    return false;
                }
                if self.tool_focus.take().is_some() {
                    return false;
                }
                if self.move_offer_shows() {
                    self.move_offer.dismiss();
                    return false;
                }
                if !self.stop_turn() {
                    self.notice = Some(("^C quits.".to_string(), false));
                }
                return false;
            }
            KeyCode::Tab if self.picker.is_none() => {
                if self.transcript.pending_permission.is_some() {
                    self.approval_focus = true;
                    self.tool_focus = None;
                } else {
                    self.focus_next_tool();
                }
            }
            KeyCode::Up if self.picker.is_some() => {
                if let Some(picker) = self.picker.as_mut() {
                    picker.selected = picker.selected.saturating_sub(1);
                }
            }
            KeyCode::Down if self.picker.is_some() => {
                if let Some(picker) = self.picker.as_mut() {
                    if picker.selected + 1 < picker.candidates.len() {
                        picker.selected += 1;
                    }
                }
            }
            KeyCode::Tab if self.picker.is_some() => self.choose_mention(),
            KeyCode::PageUp => self.scroll_transcript(true),
            KeyCode::PageDown => self.scroll_transcript(false),
            KeyCode::Up if alt => self.switch_conversation(false),
            KeyCode::Down if alt => self.switch_conversation(true),
            KeyCode::Up => self.move_caret(crate::draft::up),
            KeyCode::Down => self.move_caret(crate::draft::down),
            KeyCode::Left => self.move_caret(|text, at| Some(crate::draft::before(text, at))),
            KeyCode::Right => self.move_caret(|text, at| Some(crate::draft::after(text, at))),
            KeyCode::Home => self.move_caret(|text, at| Some(crate::draft::line_start(text, at))),
            KeyCode::End if alt => self.jump_to_transcript_end(),
            KeyCode::End => self.move_caret(|text, at| Some(crate::draft::line_end(text, at))),
            KeyCode::Backspace => self.edit(crate::draft::backspace),
            KeyCode::Delete => self.edit(crate::draft::delete),
            KeyCode::Enter if alt || modifiers.contains(KeyModifiers::SHIFT) => {
                self.type_text("\n")
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Char(typed) => self.type_text(typed.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        false
    }

    fn global_key(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('f') => self.toggle_search(),
            KeyCode::Char('k') => self.open_palette(),
            KeyCode::Char('p') => self.toggle_presets(),
            KeyCode::Char('n') => self.toggle_servers(),
            KeyCode::Char('b') => self.start_conversation(),
            KeyCode::Char('t') => self.toggle_seat(),
            KeyCode::Char('o') => self.attach_typed_path(),
            KeyCode::Char('m') => self.toggle_meeting(),
            KeyCode::Char('d') => self.toggle_dictation(),
            KeyCode::Char('r') => self.toggle_archive(),
            KeyCode::Char('g') => self.toggle_artifacts(),
            KeyCode::Char('s') => self.toggle_sessions(),
            KeyCode::Char('l') => self.toggle_waiting(),
            KeyCode::Char('w') => self.toggle_about(),
            KeyCode::Char('v') => self.toggle_footer_detail(),
            _ => return false,
        }
        true
    }

    fn toggle_footer_detail(&mut self) {
        self.footer_detail = !self.footer_detail;
        self.transcript_rows.borrow_mut().clear();
    }

    fn edit_key(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('a') => {
                self.move_caret(|text, at| Some(crate::draft::line_start(text, at)))
            }
            KeyCode::Char('e') => {
                self.move_caret(|text, at| Some(crate::draft::line_end(text, at)))
            }
            KeyCode::Char('u') => self.edit(crate::draft::kill_to_line_start),
            KeyCode::Char('j') => self.type_text("\n"),
            _ => return false,
        }
        true
    }

    fn approval_key(&mut self, code: KeyCode) -> bool {
        let Some(request) = &self.transcript.pending_permission else {
            self.approval_focus = false;
            return false;
        };
        if self.responding_option.is_some() {
            return matches!(code, KeyCode::Char('1'..='9'));
        }
        if !self.approval_focus {
            return false;
        }
        match code {
            KeyCode::Char(typed @ '1'..='9') => {
                let choice = typed as usize - '1' as usize;
                if choice < request.options.len() {
                    self.approval_focus = false;
                }
                self.answer_permission(choice);
                true
            }
            KeyCode::Esc | KeyCode::Tab => {
                self.approval_focus = false;
                true
            }
            _ => {
                self.approval_focus = false;
                false
            }
        }
    }

    pub(crate) fn caret_at(&self) -> usize {
        crate::draft::clamp(&self.typed, self.caret)
    }

    fn move_caret(&mut self, to: impl Fn(&str, usize) -> Option<usize>) {
        let at = self.caret_at();
        if let Some(moved) = to(&self.typed, at) {
            self.caret = (moved < self.typed.len()).then_some(moved);
        }
        self.offer_mentions();
    }

    fn edit(&mut self, change: impl Fn(&mut String, usize) -> usize) {
        let at = self.caret_at();
        let moved = change(&mut self.typed, at);
        self.caret = (moved < self.typed.len()).then_some(moved);
        self.offer_mentions();
    }

    fn type_text(&mut self, text: &str) {
        self.edit(|typed, at| crate::draft::insert(typed, at, text));
    }

    fn switch_conversation(&mut self, forward: bool) {
        let next = if forward {
            (self.selected + 1).min(self.conversations.len().saturating_sub(1))
        } else {
            self.selected.saturating_sub(1)
        };
        if next != self.selected {
            self.selected = next;
            self.load_selected();
        }
    }

    pub(crate) fn open_rename(&mut self) {
        let Some(conversation) = self.current() else {
            self.notice = Some(("no chat yet. Press ^B to start one.".to_string(), true));
            return;
        };
        self.overlay = Some(Overlay::Rename(RenameForm {
            conversation: conversation.id.clone(),
            title: conversation.title.clone(),
        }));
    }

    fn rename_key(&mut self, code: KeyCode) {
        let Some(Overlay::Rename(form)) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Backspace => {
                form.title.pop();
            }
            KeyCode::Char(typed) => form.title.push(typed),
            KeyCode::Enter => {
                let (conversation, title) =
                    (form.conversation.clone(), form.title.trim().to_string());
                if title.is_empty() {
                    return;
                }
                self.overlay = None;
                self.retitle(&conversation, &title);
            }
            _ => {}
        }
    }

    fn retitle(&mut self, conversation: &str, title: &str) {
        if let Err(error) = self.record.store.rename_conversation(conversation, title) {
            self.notice = Some((format!("the title was not saved: {error}"), true));
            return;
        }
        let selected = self.current().map(|it| it.id.clone());
        if let Ok(fresh) = self.record.conversations() {
            self.conversations = fresh;
        }
        if let Some(index) =
            selected.and_then(|id| self.conversations.iter().position(|it| it.id == id))
        {
            self.selected = index;
        }
    }

    pub(crate) fn title_from_first_message(
        &mut self,
        text: &str,
        attached: &[whelk_record::attachment::Attachment],
    ) {
        let Some(conversation) = self.current() else {
            return;
        };
        if conversation.title != whelk_core::conversation_title::NEW_CONVERSATION_TITLE {
            return;
        }
        let id = conversation.id.clone();
        let title = whelk_core::conversation_title::first_message_title(
            text.to_string(),
            attached.iter().find_map(|it| it.filename.clone()),
            "Attachment".to_string(),
        );
        self.retitle(&id, &title);
    }

    pub(crate) fn ask(&mut self, action: Destructive) {
        let question = match action {
            Destructive::Rewind => {
                if !self.current_is_armed() {
                    self.notice = Some((
                        "this chat has no workspace, so there is nothing to rewind.".to_string(),
                        true,
                    ));
                    return;
                }
                "Rewind the workspace to the last checkpoint? The changes the agent made since \
                 it are discarded."
                    .to_string()
            }
            Destructive::Export if self.current().is_none() => {
                self.export_typed_path(ExportFormat::Markdown);
                return;
            }
            Destructive::ExportJson if self.current().is_none() => {
                self.export_typed_path(ExportFormat::Json);
                return;
            }
            Destructive::Export => format!(
                "Write this chat to {}? A file already at that path is replaced.",
                self.export_path(ExportFormat::Markdown).display()
            ),
            Destructive::ExportJson => format!(
                "Write this chat to {}? A file already at that path is replaced.",
                self.export_path(ExportFormat::Json).display()
            ),
        };
        self.overlay = Some(Overlay::Confirm(action, question));
    }

    fn run_destructive(&mut self, action: Destructive) {
        match action {
            Destructive::Rewind => self.rewind_to_checkpoint(),
            Destructive::Export => self.export_typed_path(ExportFormat::Markdown),
            Destructive::ExportJson => self.export_typed_path(ExportFormat::Json),
        }
    }

    pub(crate) fn current_is_armed(&self) -> bool {
        self.current()
            .is_some_and(|conversation| self.armed.contains_key(&conversation.id))
    }

    pub(crate) fn agent_turn_running(&self) -> bool {
        self.current_is_armed() && self.transcript.turn_running()
    }

    pub(crate) fn stop_turn(&mut self) -> bool {
        if self.watching.is_some() {
            self.stop_watching();
            return true;
        }
        if self.streaming.is_some() {
            self.abandon();
            return true;
        }
        if !self.agent_turn_running() {
            return false;
        }
        if self.aborting.is_some() {
            self.notice = Some(("the stop is on its way to the server.".to_string(), false));
            return true;
        }
        let Some(session) = self
            .current()
            .and_then(|conversation| self.armed.get(&conversation.id))
        else {
            return false;
        };
        let (base, token, member, id) = (
            session.base_url.clone(),
            session.token.clone(),
            session.member.clone(),
            session.session_id.clone(),
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::abort_turn(
                &base,
                token.as_deref(),
                member.as_deref(),
                &id,
            ));
        });
        self.aborting = Some(receiver);
        self.approval_focus = false;
        self.notice = Some(("Stopping the turn\u{2026}".to_string(), false));
        true
    }

    fn drain_aborting(&mut self) -> bool {
        let Some(receiver) = self.aborting.as_ref() else {
            return false;
        };
        match receiver.try_recv() {
            Ok(Ok(())) => self.notice = Some(("the turn stopped.".to_string(), false)),
            Ok(Err(end)) => {
                self.notice = Some((whelk_server_client::sentence_for_end(&end), true));
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.notice = Some((
                    "the stop may not have reached the server. Press Esc again.".to_string(),
                    true,
                ));
            }
        }
        self.aborting = None;
        true
    }

    fn offer_mentions(&mut self) {
        let caret = self.caret_at() as u32;
        let Some(mention) = whelk_core::mention::mention_being_typed(self.typed.clone(), caret)
        else {
            self.picker = None;
            return;
        };
        let grants = self.record.store.mention_grants().unwrap_or_default();
        let names: Vec<String> = grants.iter().map(|grant| grant.name.clone()).collect();
        if let Some(named) =
            whelk_core::mention::mention_grant_named(mention.target.clone(), names.clone())
        {
            if let Some(grant) = grants.iter().find(|grant| grant.name == named) {
                let under = whelk_core::mention::mention_under_grant(mention.target.clone(), named);
                let offered = whelk_core::mention::local_candidates(
                    std::path::Path::new(&grant.token),
                    &under,
                );
                let candidates: Vec<String> = offered
                    .names
                    .iter()
                    .map(|name| format!("{}/{name}", grant.name))
                    .collect();
                self.picker = Some(Mentions {
                    target: mention.target,
                    candidates,
                    total: offered.total as u32,
                    selected: 0,
                    asking: false,
                    failed: false,
                    answers: None,
                });
                return;
            }
        }
        let Some(armed) = self.current().and_then(|it| self.armed.get(&it.id)) else {
            let candidates: Vec<String> = names
                .iter()
                .filter(|name| {
                    mention.target.is_empty()
                        || whelk_core::search::find_ignoring_case(name, &mention.target).is_some()
                })
                .map(|name| format!("{name}/"))
                .collect();
            self.picker = if candidates.is_empty() {
                None
            } else {
                Some(Mentions {
                    target: mention.target,
                    total: candidates.len() as u32,
                    candidates,
                    selected: 0,
                    asking: false,
                    failed: false,
                    answers: None,
                })
            };
            return;
        };
        if self
            .picker
            .as_ref()
            .is_some_and(|picker| picker.target == mention.target)
        {
            return;
        }
        let (sender, answers) = std::sync::mpsc::channel();
        let (base, token, member, session) = (
            armed.base_url.clone(),
            armed.token.clone(),
            armed.member.clone(),
            armed.session_id.clone(),
        );
        let target = mention.target.clone();
        std::thread::spawn(move || {
            let answer = whelk_server_client::mention_candidates(
                &base,
                token.as_deref(),
                member.as_deref(),
                &session,
                &target,
            );
            let _ = match answer {
                Ok((candidates, total)) => sender.send(Some((target, candidates, total))),
                Err(_) => sender.send(None),
            };
        });
        self.picker = Some(Mentions {
            target: mention.target,
            candidates: Vec::new(),
            total: 0,
            selected: 0,
            asking: true,
            failed: false,
            answers: Some(answers),
        });
    }

    pub(crate) fn drain_picker(&mut self) -> bool {
        let Some(picker) = self.picker.as_mut() else {
            return false;
        };
        let mut changed = false;
        loop {
            let Some(answers) = picker.answers.as_ref() else {
                return changed;
            };
            let answer = match answers.try_recv() {
                Ok(answer) => answer,
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if picker.asking {
                        picker.asking = false;
                        picker.failed = true;
                        changed = true;
                    }
                    break;
                }
            };
            changed = true;
            let Some((target, candidates, total)) = answer else {
                picker.asking = false;
                picker.failed = true;
                continue;
            };
            if target != picker.target {
                continue;
            }
            picker.candidates = candidates;
            picker.total = total;
            picker.selected = 0;
            picker.asking = false;
            picker.failed = false;
        }
        changed
    }

    fn choose_mention(&mut self) {
        let Some(picker) = self.picker.as_ref() else {
            return;
        };
        let Some(chosen) = picker.candidates.get(picker.selected).cloned() else {
            return;
        };
        let caret = self.caret_at() as u32;
        let Some(mention) = whelk_core::mention::mention_being_typed(self.typed.clone(), caret)
        else {
            self.picker = None;
            return;
        };
        let edit = whelk_core::mention::apply_mention(self.typed.clone(), mention, chosen);
        self.typed = edit.text;
        let at = edit.caret as usize;
        self.caret = (at < self.typed.len()).then_some(at);
        self.picker = None;
    }

    /// The Whelk Server a plain conversation would arm against, with the
    /// token and member arming would send, so its connectors can be read
    /// without a session (RD-896).
    fn unarmed_connector_target(&self) -> Option<ArmedTarget> {
        let server = crate::arm::hub(&self.record.store).ok().flatten()?;
        let member = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let token = crate::arm::seat_aware(&self.record.store, &server.id, member.clone());
        Some(ArmedTarget {
            base_url: server.base_url,
            token,
            member,
            session_id: String::new(),
        })
    }

    fn armed_target(&self) -> Option<ArmedTarget> {
        let conversation = self.current().map(|it| it.id.clone())?;
        self.armed.get(&conversation).map(|session| ArmedTarget {
            base_url: session.base_url.clone(),
            token: session.token.clone(),
            member: session.member.clone(),
            session_id: session.session_id.clone(),
        })
    }

    fn toggle_connectors(&mut self) {
        if matches!(self.overlay, Some(Overlay::Connectors(_))) {
            self.overlay = None;
            return;
        }
        let (session, read_only) = match self.armed_target() {
            Some(session) => (session, false),
            None => match self.unarmed_connector_target() {
                Some(target) => (target, true),
                None => {
                    self.notice = Some((
                        "connectors run on a Whelk Server. Add one with ^N, and the ones it \
                         offers appear here."
                            .to_string(),
                        false,
                    ));
                    return;
                }
            },
        };
        let policy = self.team_policy();
        let (sender, answers) = std::sync::mpsc::channel();
        let (target, asking) = (session.clone(), sender.clone());
        std::thread::spawn(move || {
            // Armed, the session's own list. Not armed, the server's catalog:
            // what it offers, read without a session (RD-896).
            let catalog = if read_only {
                whelk_server_client::hub_catalog(
                    &target.base_url,
                    target.token.as_deref(),
                    target.member.as_deref(),
                )
                .map(|connectors| whelk_server_client::ConnectorCatalog {
                    connectors,
                    unreadable: 0,
                })
            } else {
                whelk_server_client::connectors(
                    &target.base_url,
                    target.token.as_deref(),
                    target.member.as_deref(),
                    &target.session_id,
                )
            };
            let answer = catalog.map(|catalog| whelk_server_client::allowed_by(catalog, &policy));
            let _ = asking.send(match answer {
                Ok(catalog) => ConnectorAnswer::Catalog(catalog),
                Err(end) => {
                    ConnectorAnswer::Unreadable(whelk_server_client::sentence_for_end(&end))
                }
            });
        });
        let mcp_target = session.clone();
        let mcp_sender = sender.clone();
        std::thread::spawn(move || {
            let answer = whelk_server_client::mcp_servers(
                &mcp_target.base_url,
                mcp_target.token.as_deref(),
                mcp_target.member.as_deref(),
            )
            .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = mcp_sender.send(ConnectorAnswer::Mcp(answer));
        });
        self.overlay = Some(Overlay::Connectors(Connectors {
            session,
            read_only,
            rows: Vec::new(),
            asked: false,
            unreadable: 0,
            selected: 0,
            pending: std::collections::HashMap::new(),
            answers,
            sender,
            failed: false,
            mcp: Vec::new(),
            mcp_problem: None,
        }));
    }

    fn toggle_presets(&mut self) {
        if matches!(self.overlay, Some(Overlay::Presets(_))) {
            self.overlay = None;
            return;
        }
        self.overlay = Some(Overlay::Presets(Picker::new(self.record.store.presets())));
    }

    pub(crate) fn toggle_projects(&mut self) {
        if matches!(self.overlay, Some(Overlay::Projects(_))) {
            self.overlay = None;
            return;
        }
        self.overlay = Some(Overlay::Projects(Picker::new(self.record.store.projects())));
    }

    fn connectors_key(&mut self, code: KeyCode) {
        let Some(Overlay::Connectors(connectors)) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Up => connectors.selected = connectors.selected.saturating_sub(1),
            KeyCode::Down => {
                if connectors.selected + 1 < connectors.rows.len() {
                    connectors.selected += 1;
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => self.toggle_connector(),
            KeyCode::Char('a') => self.connector_auth_link(),
            KeyCode::Char('r') => self.change_connector_access(),
            _ => {}
        }
    }

    /// Asks the server for the ticketed sign-in link of the selected connector
    /// and prints it, the way `whelk connectors auth` does.
    fn connector_auth_link(&mut self) {
        let Some(Overlay::Connectors(connectors)) = &self.overlay else {
            return;
        };
        let Some(row) = connectors.rows.get(connectors.selected) else {
            return;
        };
        let id = row.id.clone();
        let (sender, target) = (connectors.sender.clone(), connectors.session.clone());
        std::thread::spawn(move || {
            let answer = whelk_server_client::auth_url(
                &target.base_url,
                target.token.as_deref(),
                target.member.as_deref(),
                &id,
            )
            .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = sender.send(ConnectorAnswer::AuthLink(id, answer));
        });
    }

    fn change_connector_access(&mut self) {
        let Some(Overlay::Connectors(connectors)) = &self.overlay else {
            return;
        };
        let Some(row) = connectors.rows.get(connectors.selected) else {
            return;
        };
        let Some(access) = &row.access else {
            self.notice = Some((
                format!(
                    "{} signs in to nothing, so it has no access to choose.",
                    row.id
                ),
                false,
            ));
            return;
        };
        let wanted = if access == "read" { "write" } else { "read" };
        let (id, sender, target) = (
            row.id.clone(),
            connectors.sender.clone(),
            connectors.session.clone(),
        );
        std::thread::spawn(move || {
            let answer = whelk_server_client::set_access(
                &target.base_url,
                target.token.as_deref(),
                target.member.as_deref(),
                &id,
                wanted,
            )
            .map(|()| wanted.to_string())
            .map_err(|end| whelk_server_client::sentence_for_end(&end));
            let _ = sender.send(ConnectorAnswer::Access(id, answer));
        });
    }

    pub(crate) fn toggle_connector(&mut self) {
        let Some(Overlay::Connectors(connectors)) = &mut self.overlay else {
            return;
        };
        if connectors.read_only {
            self.notice = Some((
                "this chat has no workspace. Add one from the ^K palette, and a connector is turned on \
                 for that session."
                    .to_string(),
                false,
            ));
            return;
        }
        let Some(row) = connectors.rows.get_mut(connectors.selected) else {
            return;
        };
        let (id, wanted) = (row.id.clone(), !row.enabled);
        row.enabled = wanted;
        connectors.pending.insert(id.clone(), !wanted);
        let (sender, target) = (connectors.sender.clone(), connectors.session.clone());
        std::thread::spawn(move || {
            let answer = whelk_server_client::set_connector(
                &target.base_url,
                target.token.as_deref(),
                target.member.as_deref(),
                &target.session_id,
                &id,
                wanted,
            );
            if let Err(end) = answer {
                let _ = sender.send(ConnectorAnswer::Refused(
                    id,
                    whelk_server_client::sentence_for_end(&end),
                ));
            }
        });
    }

    pub(crate) fn drain_connectors(&mut self) -> bool {
        let Some(Overlay::Connectors(connectors)) = &mut self.overlay else {
            return false;
        };
        let mut notice = None;
        let mut changed = false;
        while let Ok(answer) = connectors.answers.try_recv() {
            changed = true;
            match answer {
                ConnectorAnswer::Catalog(catalog) => {
                    connectors.rows = catalog.connectors;
                    connectors.unreadable = catalog.unreadable;
                    connectors.selected = 0;
                    connectors.asked = true;
                    connectors.failed = false;
                }
                ConnectorAnswer::Refused(id, sentence) => {
                    if let Some(was) = connectors.pending.remove(&id) {
                        if let Some(row) = connectors.rows.iter_mut().find(|it| it.id == id) {
                            row.enabled = was;
                        }
                    }
                    notice = Some((sentence, true));
                }
                ConnectorAnswer::Unreadable(sentence) => {
                    connectors.asked = true;
                    connectors.failed = true;
                    notice = Some((sentence, true));
                }
                ConnectorAnswer::AuthLink(id, Ok(url)) => {
                    notice = Some((format!("sign in to {id} at {url}"), false));
                }
                ConnectorAnswer::AuthLink(id, Err(sentence)) => {
                    notice = Some((format!("{id}: {sentence}"), true));
                }
                ConnectorAnswer::Access(id, Ok(access)) => {
                    if let Some(row) = connectors.rows.iter_mut().find(|it| it.id == id) {
                        row.access = Some(access);
                    }
                }
                ConnectorAnswer::Access(id, Err(sentence)) => {
                    notice = Some((format!("{id}: {sentence}"), true));
                }
                ConnectorAnswer::Mcp(Ok(servers)) => {
                    connectors.mcp = servers;
                    connectors.mcp_problem = None;
                }
                ConnectorAnswer::Mcp(Err(sentence)) => {
                    connectors.mcp_problem = Some(sentence);
                }
            }
        }
        if notice.is_some() {
            self.notice = notice;
        }
        changed
    }

    fn presets_key(&mut self, code: KeyCode) {
        let Some(Overlay::Presets(picker)) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Up => picker.move_by(-1),
            KeyCode::Down => picker.move_by(1),
            KeyCode::Enter => self.start_from_preset(),
            _ => {}
        }
    }

    fn projects_key(&mut self, code: KeyCode) {
        let Some(Overlay::Projects(picker)) = &mut self.overlay else {
            return;
        };
        if let Some(name) = &mut picker.naming {
            match code {
                KeyCode::Char(typed) => name.push(typed),
                KeyCode::Backspace => {
                    name.pop();
                }
                KeyCode::Enter => self.create_project(),
                _ => {}
            }
            return;
        }
        match code {
            KeyCode::Up => picker.move_by(-1),
            KeyCode::Down => picker.move_by(1),
            KeyCode::Char('n') => picker.naming = Some(String::new()),
            KeyCode::Enter => self.start_in_project(),
            _ => {}
        }
    }

    fn create_project(&mut self) {
        let Some(Overlay::Projects(picker)) = &self.overlay else {
            return;
        };
        let name = picker.naming.clone().unwrap_or_default();
        let name = name.trim().to_string();
        if name.is_empty() {
            self.notice = Some(("type a name for the project first.".to_string(), false));
            return;
        }
        let now = now_ms();
        let project = whelk_record::store::Project {
            id: format!("proj-{now}"),
            name: name.clone(),
            system_prompt: String::new(),
            created_at: now,
            workspace: None,
        };
        if let Err(error) = self.record.store.upsert_project(&project) {
            self.notice = Some((format!("the project was not created: {error}"), true));
            return;
        }
        self.overlay = Some(Overlay::Projects(Picker::new(self.record.store.projects())));
        self.notice = Some((format!("created {name}."), false));
    }

    fn start_in_project(&mut self) {
        let Some(Overlay::Projects(picker)) = &self.overlay else {
            return;
        };
        let Some(project) = picker.current().cloned() else {
            return;
        };
        let now = now_ms();
        let conversation = whelk_record::store::Conversation {
            id: format!("conv-{now}"),
            title: project.name.clone(),
            created_at: now,
            updated_at: now,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: (!project.system_prompt.trim().is_empty())
                .then(|| project.system_prompt.clone()),
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        if let Err(error) = self
            .record
            .store
            .create_conversation_in_project(&conversation, &project.id)
        {
            self.notice = Some((format!("the chat was not created: {error}"), true));
            return;
        }
        self.auto_arm(&conversation.id);
        self.overlay = None;
        if let Ok(fresh) = self.record.conversations() {
            self.conversations = fresh;
        }
        if let Some(index) = self
            .conversations
            .iter()
            .position(|it| it.id == conversation.id)
        {
            self.selected = index;
            self.load_selected();
        }
        self.notice = Some((format!("started in {}.", project.name), false));
    }

    fn copy_last_answer(&mut self) {
        let Some(answer) = last_answer(&self.transcript).filter(|it| !it.trim().is_empty()) else {
            self.notice = Some(("no answer is here to copy.".to_string(), false));
            return;
        };
        let written =
            std::io::Write::write_all(&mut std::io::stdout(), osc52_copy(&answer).as_bytes());
        self.notice = Some(match written {
            Ok(()) => (
                "the last answer went to the clipboard, if this terminal accepts OSC 52."
                    .to_string(),
                false,
            ),
            Err(error) => (format!("the answer was not copied: {error}"), true),
        });
    }

    pub(crate) fn start_sealed_copy(&mut self) {
        let Some(source) = self.current().cloned() else {
            self.notice = Some(("no chat is open to copy.".to_string(), false));
            return;
        };
        let now = now_ms();
        let copy = whelk_record::store::Conversation {
            id: whelk_record::mint_id("conv"),
            created_at: now,
            updated_at: now,
            pinned: false,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
            ..source.clone()
        };
        match self.record.store.start_sealed_copy(&source.id, &copy) {
            Ok(None) => {}
            Ok(Some(whelk_core::fork::ForkRefusal::TurnUnfinished)) => {
                self.notice = Some((
                    "no message in this chat finished, so there is nothing to copy. \
                     The record is unchanged."
                        .to_string(),
                    true,
                ));
                return;
            }
            Ok(Some(whelk_core::fork::ForkRefusal::UnreadableLog)) => {
                self.notice = Some((
                    "part of this chat could not be read, so a copy would not be the \
                     same conversation. The record is unchanged."
                        .to_string(),
                    true,
                ));
                return;
            }
            Err(error) => {
                self.notice = Some((format!("the copy was not made: {error}"), true));
                return;
            }
        }
        if let Ok(fresh) = self.record.conversations() {
            self.conversations = fresh;
        }
        if let Some(index) = self.conversations.iter().position(|it| it.id == copy.id) {
            self.selected = index;
            self.load_selected();
        }
        self.notice = Some((
            "copied into a new sealed chat. The old one stays, marked unverified.".to_string(),
            false,
        ));
    }

    pub(crate) fn auto_arm(&mut self, conversation_id: &str) {
        let _ = self.begin_arm(conversation_id, whelk_server_client::session::FRESH);
    }

    /// The plain way in: a conversation with no project and no preset, which
    /// opens armed when this device holds a Whelk Server. A workspace is a
    /// capability the thread adds, not a condition for arming (ADR-0165).
    pub(crate) fn start_conversation(&mut self) {
        let first = self.conversations.is_empty();
        let now = now_ms();
        let conversation = whelk_record::store::Conversation {
            id: whelk_record::mint_id("conv"),
            title: whelk_core::conversation_title::NEW_CONVERSATION_TITLE.to_string(),
            created_at: now,
            updated_at: now,
            pinned: false,
            server_id: None,
            model_id: None,
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        if let Err(error) = self.record.store.create_conversation(&conversation) {
            self.notice = Some((format!("the chat was not created: {error}"), true));
            return;
        }
        self.overlay = None;
        self.auto_arm(&conversation.id);
        if let Ok(fresh) = self.record.conversations() {
            self.conversations = fresh;
        }
        if let Some(index) = self
            .conversations
            .iter()
            .position(|it| it.id == conversation.id)
        {
            self.selected = index;
            self.load_selected();
        }
        self.notice = None;
        if first {
            self.seed_example_prompt();
        }
    }

    fn seed_example_prompt(&mut self) {
        self.typed = FIRST_RUN_EXAMPLE.to_string();
        self.caret = Some(self.typed.len());
    }

    /// A bracketed paste: text, newlines included, never a run of keystrokes.
    pub(crate) fn paste(&mut self, text: &str) {
        if self.overlay.is_some() {
            for typed in text.chars().filter(|c| !c.is_control()) {
                self.overlay_key(KeyCode::Char(typed));
            }
            return;
        }
        self.type_text(&text.replace("\r\n", "\n").replace('\r', "\n"));
    }

    fn start_from_preset(&mut self) {
        let Some(Overlay::Presets(picker)) = &self.overlay else {
            return;
        };
        let Some(preset) = picker.current().cloned() else {
            return;
        };
        let now = now_ms();
        let conversation = whelk_record::store::Conversation {
            id: format!("conv-{now}"),
            title: preset.name.clone(),
            created_at: now,
            updated_at: now,
            pinned: false,
            server_id: preset.server_id.clone(),
            model_id: preset.model_id.clone(),
            system_prompt: (!preset.system_prompt.trim().is_empty())
                .then(|| preset.system_prompt.clone()),
            reasoning_effort: None,
            preset_connector_ids: preset.connector_ids.clone(),
        };
        if let Err(error) = self.record.store.create_conversation(&conversation) {
            self.notice = Some((format!("the chat was not created: {error}"), true));
            return;
        }
        self.overlay = None;
        if let Ok(fresh) = self.record.conversations() {
            self.conversations = fresh;
        }
        if let Some(index) = self
            .conversations
            .iter()
            .position(|it| it.id == conversation.id)
        {
            self.selected = index;
            self.load_selected();
        }
        self.notice = Some((format!("started from {}.", preset.name), false));
    }

    pub(crate) fn can_arm_current(&self) -> bool {
        let Some(conversation) = self.current() else {
            return false;
        };
        if self.armed.contains_key(&conversation.id) {
            return false;
        }
        matches!(crate::arm::hub(&self.record.store), Ok(Some(_)))
    }

    pub(crate) fn toggle_armed(&mut self) {
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            self.notice = Some(("no chat yet. Press ^B to start one.".to_string(), true));
            return;
        };
        self.open_arm_form(&conversation);
    }

    #[allow(dead_code)]
    fn disarm(&mut self) {
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            return;
        };
        if !self.armed.contains_key(&conversation) {
            return;
        }
        let outcome = match crate::arm::disarm(&mut self.record.store, &conversation) {
            Ok(()) => {
                self.armed.remove(&conversation);
                ("Continued as chat.".to_string(), false)
            }
            Err(why) => (why.to_string(), true),
        };
        self.load_selected();
        self.notice = Some(outcome);
    }

    fn last_answer(&self) -> Option<(whelk_core::event::MessageId, Option<String>)> {
        let messages = &self.transcript.messages;
        let index = messages
            .iter()
            .rposition(|message| message.role == whelk_core::event::Role::Assistant)?;
        let prompt = messages[..index]
            .iter()
            .rev()
            .find(|message| message.role == whelk_core::event::Role::User)
            .map(|message| {
                message
                    .segments
                    .iter()
                    .filter_map(|segment| match segment {
                        Segment::Text(text) => Some(text.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("")
            })
            .filter(|text| !text.is_empty());
        Some((messages[index].id.clone(), prompt))
    }

    fn judge_last(&mut self, verdict: whelk_core::event::VerdictKind, correction: Option<String>) {
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            self.notice = Some(("no chat yet. Press ^B to start one.".to_string(), true));
            return;
        };
        let Some((message_id, prompt)) = self.last_answer() else {
            self.notice = Some(("nothing has answered here yet.".to_string(), true));
            return;
        };
        let said = match verdict {
            whelk_core::event::VerdictKind::Accept => "marked good",
            whelk_core::event::VerdictKind::Reject => "marked bad",
            whelk_core::event::VerdictKind::Corrected => "corrected",
        };
        if let Some(session) = self.armed.get(&conversation) {
            let outcome = whelk_server_client::verdict(
                &session.base_url,
                session.token.as_deref(),
                session.member.as_deref(),
                &session.session_id,
                &message_id.0,
                verdict.wire(),
                correction.as_deref(),
                prompt.as_deref(),
            );
            self.notice = Some(match outcome {
                Ok(()) => (
                    format!("the last answer is {said}; the server holds the verdict."),
                    false,
                ),
                Err(end) => (whelk_server_client::sentence_for_end(&end), true),
            });
            return;
        }
        let event = whelk_core::event::SessionEvent::Verdict(whelk_core::event::Verdict {
            message_id,
            tool_call_id: None,
            verdict,
            correction,
            prompt,
            approver: None,
            model: None,
            route: None,
            sources: Vec::new(),
        });
        let payload = serde_json::to_string(&event).unwrap_or_default();
        self.notice = Some(
            match self
                .record
                .store
                .append(&conversation, event.type_tag(), now_ms(), &payload)
            {
                Ok(_) => (
                    format!("the last answer is {said}; this record holds the verdict."),
                    false,
                ),
                Err(why) => (format!("the verdict was not written: {why}"), true),
            },
        );
        self.load_selected();
    }

    fn open_correct_form(&mut self) {
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            self.notice = Some(("no chat yet. Press ^B to start one.".to_string(), true));
            return;
        };
        let Some((message_id, _)) = self.last_answer() else {
            self.notice = Some(("nothing has answered here yet.".to_string(), true));
            return;
        };
        self.overlay = Some(Overlay::Correct(CorrectForm {
            conversation,
            message_id,
            text: String::new(),
        }));
    }

    fn correct_key(&mut self, code: KeyCode) {
        let Some(Overlay::Correct(form)) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Esc => self.overlay = None,
            KeyCode::Enter => {
                let text = form.text.trim().to_string();
                if text.is_empty() {
                    return;
                }
                self.overlay = None;
                self.judge_last(whelk_core::event::VerdictKind::Corrected, Some(text));
            }
            KeyCode::Backspace => {
                form.text.pop();
            }
            KeyCode::Char(typed) => form.text.push(typed),
            _ => {}
        }
    }

    pub(crate) fn open_arm_form(&mut self, conversation: &str) {
        let servers = crate::arm::agent_servers(&self.record.store).unwrap_or_default();
        if servers.is_empty() {
            self.notice = Some((crate::arm::ArmError::NoHub.to_string(), true));
            return;
        }
        let bound = self
            .record
            .store
            .conversation_by_id(conversation)
            .ok()
            .flatten();
        let server = bound
            .as_ref()
            .and_then(|it| it.server_id.as_ref())
            .and_then(|id| servers.iter().position(|server| &server.id == id))
            .unwrap_or(0);
        let model = bound.and_then(|it| it.model_id).unwrap_or_default();
        let mut form = ArmForm {
            conversation: conversation.to_string(),
            servers,
            server,
            workspace: String::new(),
            model,
            field: ArmField::Workspace,
            problem: None,
            known_workspaces: Vec::new(),
            workspace_loading: None,
            mcp: McpPick::default(),
            rung: None,
        };
        self.choose_arm_server(&mut form, server);
        self.overlay = Some(Overlay::Arm(form));
    }

    fn choose_arm_server(&self, form: &mut ArmForm, index: usize) {
        form.server = index;
        let server = form.chosen().clone();
        form.workspace = server.workspace.clone().unwrap_or_default();
        if !form.offered_models().contains(&form.model) {
            form.model = server.default_model.clone().unwrap_or_default();
        }
        let starting =
            crate::approvals::starting_rung(self.stored(crate::approvals::APPROVAL_POLICY_KEY));
        form.rung = (server.kind == whelk_record::store::KIND_WHELK_HUB)
            .then_some(starting.min(self.loosest_rung()));
        form.known_workspaces = Vec::new();
        form.workspace_loading = workspace_listing(&self.record.store, &server);
        form.mcp = McpPick {
            loading: mcp_listing(&self.record.store, &server),
            ..McpPick::default()
        };
        form.problem = None;
    }

    fn drain_arm_form(&mut self) -> bool {
        let Some(Overlay::Arm(form)) = &mut self.overlay else {
            return false;
        };
        let mut changed = false;
        if let Some(loading) = &form.workspace_loading {
            match loading.try_recv() {
                Ok(listed) => {
                    form.workspace_loading = None;
                    form.known_workspaces = listed;
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    form.workspace_loading = None;
                    changed = true;
                }
            }
        }
        let Some(loading) = &form.mcp.loading else {
            return changed;
        };
        let listed = match loading.try_recv() {
            Ok(listed) => listed,
            Err(std::sync::mpsc::TryRecvError::Empty) => return changed,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                Err("the request stopped before it finished".to_string())
            }
        };
        form.mcp.loading = None;
        match listed {
            Ok(servers) => form.mcp.servers = servers,
            Err(why) => {
                form.mcp.problem = Some(format!(
                    "This server's MCP servers could not be read ({why}). The session can still start without them."
                ))
            }
        }
        true
    }

    pub(crate) fn arm_key(&mut self, code: KeyCode) {
        let Some(Overlay::Arm(mut form)) = self.overlay.take() else {
            return;
        };
        match (code, form.field) {
            (KeyCode::Esc, _) => return,
            (KeyCode::Enter, _) => {
                self.overlay = Some(Overlay::Arm(form));
                self.confirm_arm();
                return;
            }
            (KeyCode::Tab, _) => form.step_field(true),
            (KeyCode::BackTab, _) => form.step_field(false),
            (KeyCode::Left | KeyCode::Right, ArmField::Server) => {
                let count = form.servers.len();
                let next = if code == KeyCode::Right {
                    (form.server + 1) % count
                } else {
                    (form.server + count - 1) % count
                };
                self.choose_arm_server(&mut form, next);
            }
            (KeyCode::Left | KeyCode::Right, ArmField::Model) => {
                form.step_model(code == KeyCode::Right)
            }
            (KeyCode::Left | KeyCode::Right, ArmField::Workspace) => {
                form.step_workspace(code == KeyCode::Right)
            }
            (KeyCode::Left, ArmField::Approval) => {
                form.rung = form.rung.map(|rung| rung.saturating_sub(1));
            }
            (KeyCode::Right, ArmField::Approval) => {
                let loosest = self.loosest_rung();
                form.rung = form.rung.map(|rung| (rung + 1).min(loosest));
            }
            (KeyCode::Up, ArmField::Mcp) => form.mcp.cursor = form.mcp.cursor.saturating_sub(1),
            (KeyCode::Down, ArmField::Mcp) => {
                form.mcp.cursor =
                    (form.mcp.cursor + 1).min(form.mcp.servers.len().saturating_sub(1))
            }
            (KeyCode::Char(' '), ArmField::Mcp) => form.mcp.toggle(),
            (KeyCode::Backspace, ArmField::Workspace) => {
                form.workspace.pop();
            }
            (KeyCode::Backspace, ArmField::Model) => {
                form.model.pop();
            }
            (KeyCode::Char(typed), ArmField::Workspace) => form.workspace.push(typed),
            (KeyCode::Char(typed), ArmField::Model) => form.model.push(typed),
            _ => {}
        }
        self.overlay = Some(Overlay::Arm(form));
    }

    pub(crate) fn confirm_arm(&mut self) {
        let (conversation, server, workspace, model, mcp_servers, policy) = {
            let Some(Overlay::Arm(form)) = &self.overlay else {
                return;
            };
            (
                form.conversation.clone(),
                form.chosen().clone(),
                form.workspace.trim().to_string(),
                form.model.trim().to_string(),
                form.mcp.chosen(),
                form.rung
                    .map(|rung| whelk_server_client::APPROVAL_RUNGS[rung]),
            )
        };
        if workspace.is_empty() {
            if let Some(Overlay::Arm(form)) = &mut self.overlay {
                form.field = ArmField::Workspace;
                form.problem = Some(
                    "Name the directory on the server the agent works in. There is no safe \
                     default for it to fall back to."
                        .to_string(),
                );
            }
            return;
        }
        if whelk_core::workspace_path::workspace_path(workspace.clone()).is_err() {
            if let Some(Overlay::Arm(form)) = &mut self.overlay {
                form.field = ArmField::Workspace;
                form.problem =
                    Some("The workspace must be an absolute path, or start with ~.".to_string());
            }
            return;
        }
        if let Err(problem) = self.set_server_workspace(&server.id, &workspace) {
            if let Some(Overlay::Arm(form)) = &mut self.overlay {
                form.problem = Some(problem);
            }
            return;
        }
        let server = whelk_record::store::Server {
            workspace: Some(workspace),
            ..server
        };
        self.overlay = None;
        self.load_selected();
        if let Err(why) = self.begin_arm_on(
            &conversation,
            whelk_server_client::session::FRESH,
            Some((server, Some(model).filter(|it| !it.is_empty()))),
            mcp_servers,
            policy,
            None,
        ) {
            self.notice = Some((why.to_string(), true));
        }
    }

    pub(crate) fn begin_arm(
        &mut self,
        conversation_id: &str,
        since: i64,
    ) -> Result<(), crate::arm::ArmError> {
        self.begin_arm_on(conversation_id, since, None, Vec::new(), None, None)
    }

    fn run_clone_command(&mut self, args: &str) {
        let Some(conversation_id) = self.current().map(|it| it.id.clone()) else {
            self.notice = Some(("Open a chat first, then clone into it.".to_string(), true));
            return;
        };
        let mut parts = args.split_whitespace();
        let remote = parts.next().unwrap_or_default();
        let base = parts.next().unwrap_or_default();
        let branch = parts.next().unwrap_or_default();
        let Some(source) = crate::arm::clone_source(remote, base, branch) else {
            self.notice = Some((
                "Name a repo to clone: /clone owner/repo, or a git URL.".to_string(),
                true,
            ));
            return;
        };
        if let Err(why) = self.begin_arm_on(
            &conversation_id,
            whelk_server_client::session::FRESH,
            None,
            Vec::new(),
            None,
            Some(source),
        ) {
            self.notice = Some((why.to_string(), true));
        }
    }

    fn begin_arm_on(
        &mut self,
        conversation_id: &str,
        since: i64,
        chosen: Option<(whelk_record::store::Server, Option<String>)>,
        mcp_servers: Vec<String>,
        policy: Option<&'static str>,
        git: Option<crate::arm::CloneSource>,
    ) -> Result<(), crate::arm::ArmError> {
        if self.arming.contains_key(conversation_id) {
            return Ok(());
        }
        let mut plan = match chosen {
            Some((server, model)) => {
                crate::arm::plan_on(&self.record.store, conversation_id, server, model)?
            }
            None => crate::arm::plan(&self.record.store, conversation_id)?,
        };
        plan.mcp_servers = mcp_servers;
        plan.policy = policy;
        if git.is_some() {
            plan.workspace.clear();
        }
        plan.git = git;
        let plan = crate::arm::bound_by(plan, &self.team_policy());
        let (sender, receiver) = std::sync::mpsc::channel();
        let minting = plan.clone();
        std::thread::spawn(move || {
            let _ = sender.send(crate::arm::mint(&minting).map_err(|why| why.to_string()));
        });
        self.arming.insert(
            conversation_id.to_string(),
            ArmingInFlight {
                plan,
                since,
                receiver,
            },
        );
        self.notice = Some(("Whelk adds the workspace\u{2026}".to_string(), false));
        Ok(())
    }

    fn drain_arming(&mut self) -> bool {
        let ready: Vec<(String, Result<String, String>)> = self
            .arming
            .iter()
            .filter_map(
                |(conversation, in_flight)| match in_flight.receiver.try_recv() {
                    Ok(result) => Some((conversation.clone(), result)),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => Some((
                        conversation.clone(),
                        Err("The workspace could not be added. Try again.".to_string()),
                    )),
                },
            )
            .collect();
        if ready.is_empty() {
            return false;
        }
        let mut outcome = None;
        for (conversation, result) in ready {
            let in_flight = self.arming.remove(&conversation).expect("was ready above");
            outcome = Some(match result {
                Ok(session_id) => {
                    match crate::arm::finish(&mut self.record.store, &in_flight.plan, &session_id) {
                        Ok(armed) => {
                            self.start_driver(&conversation, armed, in_flight.since);
                            ("Workspace added.".to_string(), false)
                        }
                        Err(why) => (why.to_string(), true),
                    }
                }
                Err(sentence) => (
                    format!(
                        "This opened without a workspace, which still works. {sentence} \
                         Start a new conversation to add a workspace."
                    ),
                    false,
                ),
            });
        }
        self.load_selected();
        self.notice = outcome;
        true
    }

    pub(crate) fn start_driver(
        &mut self,
        conversation: &str,
        armed: crate::arm::Armed,
        since: i64,
    ) {
        let (updates, from_driver) = std::sync::mpsc::channel();
        let (written, to_driver) = std::sync::mpsc::channel();
        let (base, token, member, session) = (
            armed.base_url.clone(),
            armed.token.clone(),
            armed.member.clone(),
            armed.session_id.clone(),
        );
        std::thread::spawn(move || {
            whelk_server_client::session::drive(
                base,
                token,
                member,
                session,
                since,
                updates,
                to_driver,
                || now_ms() as u64,
            );
        });
        self.armed.insert(
            conversation.to_string(),
            ArmedSession {
                session_id: armed.session_id,
                base_url: armed.base_url,
                token: armed.token,
                member: armed.member,
                workspace: armed.workspace,
                updates: from_driver,
                written,
                reconnecting: None,
            },
        );
    }

    pub(crate) fn resume_armed(&mut self) {
        let Ok(rows) = self.record.store.armed_conversations() else {
            return;
        };
        let servers = self.record.store.servers().unwrap_or_default();
        for row in rows {
            let Some(host) = row.host.clone() else {
                continue;
            };
            let member = servers
                .iter()
                .find(|server| server.base_url == host)
                .and_then(|server| {
                    if server.has_api_key {
                        whelk_record::key::server_key(&server.id).ok().flatten()
                    } else {
                        None
                    }
                });
            let token = servers
                .iter()
                .find(|server| server.base_url == host)
                .and_then(|server| {
                    crate::arm::seat_aware(&self.record.store, &server.id, member.clone())
                });
            let since = row.cursor.unwrap_or(whelk_server_client::session::FRESH);
            let conversation = row.conversation_id.clone();
            self.start_driver(
                &conversation,
                crate::arm::Armed {
                    session_id: row.session_id,
                    base_url: host,
                    token,
                    member,
                    workspace: row.workspace.unwrap_or_default(),
                },
                since,
            );
        }
    }

    pub(crate) fn drain_commanding(&mut self) -> bool {
        let Some(receiver) = self.commanding.as_ref() else {
            return false;
        };
        match receiver.try_recv() {
            Ok(Ok((sentence, acted))) => {
                if acted {
                    self.typed.clear();
                }
                self.notice = Some((sentence, false));
                self.commanding = None;
            }
            Ok(Err(end)) => {
                self.notice = Some((whelk_server_client::sentence_for_end(&end), true));
                self.commanding = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.commanding = None,
        }
        true
    }

    pub(crate) fn drain_sending(&mut self) -> bool {
        let Some(receiver) = self.sending.as_ref() else {
            return false;
        };
        match receiver.try_recv() {
            Ok(Ok(sent)) => {
                if sent.images_withheld {
                    self.notice = Some((IMAGES_WITHHELD.to_string(), true));
                }
                self.sending = None;
            }
            Ok(Err(end)) => {
                self.notice = Some((whelk_server_client::sentence_for_end(&end), true));
                self.sending = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.sending = None,
        }
        true
    }

    fn rewind_to_checkpoint(&mut self) {
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            self.notice = Some(("no chat yet. Press ^B to start one.".to_string(), true));
            return;
        };
        let Some(session) = self.armed.get(&conversation) else {
            self.notice = Some((
                "this chat has no workspace. Add one from the ^K palette.".to_string(),
                true,
            ));
            return;
        };
        if self.rewinding.is_some() {
            return;
        }
        let (base, token, member, id) = (
            session.base_url.clone(),
            session.token.clone(),
            session.member.clone(),
            session.session_id.clone(),
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = match whelk_server_client::list_checkpoints(
                &base,
                token.as_deref(),
                member.as_deref(),
                &id,
            ) {
                Ok(list) => match list.len().checked_sub(1) {
                    Some(last) => whelk_server_client::rewind(
                        &base,
                        token.as_deref(),
                        member.as_deref(),
                        &id,
                        last,
                    )
                    .map(|()| true),
                    None => Ok(false),
                },
                Err(end) => Err(end),
            };
            let _ = sender.send(result);
        });
        self.rewinding = Some(receiver);
        self.notice = None;
    }

    fn drain_rewinding(&mut self) -> bool {
        let Some(receiver) = self.rewinding.as_ref() else {
            return false;
        };
        match receiver.try_recv() {
            Ok(Ok(true)) => {
                self.notice = Some((
                    "Rewound to the last checkpoint. Changes since it were discarded.".to_string(),
                    false,
                ));
                self.rewinding = None;
            }
            Ok(Ok(false)) => {
                self.notice = Some(("No checkpoint to rewind to.".to_string(), false));
                self.rewinding = None;
            }
            Ok(Err(end)) => {
                self.notice = Some((whelk_server_client::sentence_for_end(&end), true));
                self.rewinding = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.rewinding = None,
        }
        true
    }

    pub(crate) fn drain_armed(&mut self) -> bool {
        let conversations: Vec<String> = self.armed.keys().cloned().collect();
        let mut changed = false;
        for conversation in conversations {
            while let Some(session) = self.armed.get(&conversation) {
                match session.updates.try_recv() {
                    Ok(whelk_server_client::session::AgentUpdate::Write { events, cursor }) => {
                        changed = true;
                        let events = self
                            .record
                            .store
                            .with_follow_ups(&conversation, events.clone())
                            .unwrap_or(events);
                        let batch: Vec<(String, String)> = events
                            .iter()
                            .map(|json| {
                                let kind = serde_json::from_str::<serde_json::Value>(json)
                                    .ok()
                                    .and_then(|value| {
                                        value
                                            .get("type")
                                            .and_then(|it| it.as_str())
                                            .map(String::from)
                                    })
                                    .unwrap_or_else(|| "unknown".to_string());
                                (kind, json.clone())
                            })
                            .collect();
                        let selected = self.current().map(|it| it.id.clone());
                        if selected.as_deref() != Some(conversation.as_str())
                            && batch.iter().any(|(kind, _)| kind == "permission_request")
                        {
                            self.needs_you.insert(conversation.clone());
                            ring_for_attention();
                        }
                        if batch.iter().any(|(kind, _)| kind == "permission_resolved") {
                            self.needs_you.remove(&conversation);
                            if selected.as_deref() == Some(conversation.as_str()) {
                                self.responding_option = None;
                            }
                        }
                        let took = self
                            .record
                            .store
                            .append_batch(&conversation, now_ms(), &batch)
                            .is_ok();
                        if took {
                            if let Some(cursor) = cursor {
                                let _ = self.record.store.set_agent_cursor(&conversation, cursor);
                            }
                            self.refold(&conversation);
                        } else {
                            self.notice = Some((
                                "the agent's events could not be saved, so the session was left \
                                 where it was and will send them again."
                                    .to_string(),
                                true,
                            ));
                        }
                        if let Some(session) = self.armed.get(&conversation) {
                            let _ = session.written.send(took);
                        }
                    }
                    Ok(whelk_server_client::session::AgentUpdate::Reconnecting {
                        failures,
                        after_millis,
                    }) => {
                        changed = true;
                        if let Some(session) = self.armed.get_mut(&conversation) {
                            session.reconnecting = Some((failures, after_millis));
                        }
                    }
                    Ok(whelk_server_client::session::AgentUpdate::Connected) => {
                        changed = true;
                        if let Some(session) = self.armed.get_mut(&conversation) {
                            session.reconnecting = None;
                        }
                    }
                    Ok(whelk_server_client::session::AgentUpdate::Stopped { transport, tail }) => {
                        changed = true;
                        if let Some(reason) = tail {
                            self.record_tail_stop(&conversation, reason);
                        }
                        if let Some(end) = transport.as_ref() {
                            self.notice = Some((whelk_server_client::sentence_for_end(end), true));
                        }
                        self.armed.remove(&conversation);
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        changed = true;
                        self.armed.remove(&conversation);
                        break;
                    }
                }
            }
        }
        changed
    }

    pub(crate) fn answer_permission(&mut self, choice: usize) {
        if self.watching.is_some() {
            return;
        }
        let Some(request) = self.transcript.pending_permission.clone() else {
            return;
        };
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            return;
        };
        self.send_answer(&conversation, &request, choice);
    }

    fn send_answer(
        &mut self,
        conversation: &str,
        request: &whelk_core::event::PermissionRequest,
        choice: usize,
    ) {
        let Some(option) = request.options.get(choice) else {
            self.notice = Some((
                format!("that question has {} options.", request.options.len()),
                true,
            ));
            return;
        };
        let Some(session) = self.armed.get(conversation) else {
            self.notice = Some((
                "this chat has a workspace on another device, so answer it there.".to_string(),
                true,
            ));
            return;
        };
        if self.answering.is_some() {
            self.notice = Some((
                "your answer is still on its way to the server.".to_string(),
                false,
            ));
            return;
        }
        let (base, token, member, id) = (
            session.base_url.clone(),
            session.token.clone(),
            session.member.clone(),
            session.session_id.clone(),
        );
        let (request_id, option_id) = (request.request_id.0.clone(), option.id.0.clone());
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::answer_permission(
                &base,
                token.as_deref(),
                member.as_deref(),
                &id,
                &request_id,
                &option_id,
            ));
        });
        self.answering = Some(receiver);
        self.responding_option = Some(choice);
        self.notice = Some(("Answering\u{2026}".to_string(), false));
    }

    fn drain_answering(&mut self) -> bool {
        let Some(receiver) = self.answering.as_ref() else {
            return false;
        };
        match receiver.try_recv() {
            Ok(Ok(())) => self.notice = None,
            Ok(Err(end)) if end.likely_applied() => self.notice = None,
            Ok(Err(end)) => {
                self.notice = Some((whelk_server_client::sentence_for_end(&end), true));
                self.responding_option = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.notice = Some((
                    "your answer may not have reached the server. Press the number again."
                        .to_string(),
                    true,
                ));
                self.responding_option = None;
            }
        }
        self.answering = None;
        true
    }

    fn run_folder_command(&mut self, action: whelk_core::composer::FolderAction) {
        use whelk_core::composer::FolderAction as Action;
        let store = &self.record.store;
        let sentence = match action {
            Action::List => match store.mention_grants() {
                Ok(grants) if grants.is_empty() => {
                    "no folders yet. /folder add <path> lets @ reach one.".to_string()
                }
                Ok(grants) => format!(
                    "@ can reach: {}",
                    grants
                        .iter()
                        .map(|grant| format!("@{} ({})", grant.name, grant.token))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Err(error) => format!("the record could not be read: {error}"),
            },
            Action::Add { path } if path.is_empty() => {
                "/folder add needs a path. This client reads the filesystem directly.".to_string()
            }
            Action::Add { path } => {
                let home = std::env::var("HOME").ok();
                let expanded = std::path::PathBuf::from(whelk_core::typed_path::expand_home(
                    &path,
                    home.as_deref(),
                ));
                match expanded.canonicalize() {
                    Err(error) => format!("{path} could not be opened: {error}"),
                    Ok(root) if !root.is_dir() => {
                        format!("{path} is a file. A folder is what @ reaches.")
                    }
                    Ok(root) => {
                        let name = root
                            .file_name()
                            .map(|it| it.to_string_lossy().into_owned())
                            .unwrap_or_else(|| root.display().to_string());
                        let token = root.display().to_string();
                        let held = store.mention_grants().unwrap_or_default();
                        if held
                            .iter()
                            .any(|grant| grant.name == name && grant.token != token)
                        {
                            format!(
                                "@{name} already names another folder. \
                                 Rename one of them, or forget the first."
                            )
                        } else {
                            let grant = whelk_record::store::MentionGrant {
                                id: format!("grant-{}", now_ms()),
                                name: name.clone(),
                                token,
                                granted_at: now_ms() / 1000,
                            };
                            match store.add_mention_grant(&grant) {
                                Ok(()) => format!("@{name} now reaches {}.", root.display()),
                                Err(error) => format!("the grant was not saved: {error}"),
                            }
                        }
                    }
                }
            }
            Action::Forget { name } => {
                let held = store.mention_grants().unwrap_or_default();
                match held.iter().find(|grant| grant.name == name) {
                    None => format!("@{name} is not a folder this device may reach."),
                    Some(grant) => match store.remove_mention_grant(&grant.id) {
                        Ok(()) => format!("@{name} no longer reaches anything."),
                        Err(error) => format!("the grant was not removed: {error}"),
                    },
                }
            }
        };
        self.typed.clear();
        self.notice = Some((sentence, false));
    }

    pub(crate) fn armed_session(
        &self,
    ) -> Result<(String, Option<String>, Option<String>, String), String> {
        if self.commanding.is_some() {
            return Err("a command is still in flight. Wait for its answer.".to_string());
        }
        self.current()
            .and_then(|it| self.armed.get(&it.id))
            .map(|it| {
                (
                    it.base_url.clone(),
                    it.token.clone(),
                    it.member.clone(),
                    it.session_id.clone(),
                )
            })
            .ok_or_else(|| "this chat has no workspace on a Whelk Server.".to_string())
    }

    fn run_stop_command(&mut self) {
        let session = match self.armed_session() {
            Ok(session) => session,
            Err(sentence) => {
                self.notice = Some((sentence, true));
                return;
            }
        };
        let (base, token, member, id) = session;
        let (sender, answers) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(
                whelk_server_client::stop_loop(&base, token.as_deref(), member.as_deref(), &id)
                    .map(|stopped| {
                        if stopped {
                            ("the loop is stopping.".to_string(), true)
                        } else {
                            ("no loop is running.".to_string(), false)
                        }
                    }),
            );
        });
        self.commanding = Some(answers);
    }

    fn run_spend_command(&mut self) {
        let session = match self.armed_session() {
            Ok(session) => session,
            Err(sentence) => {
                self.notice = Some((sentence, true));
                return;
            }
        };
        let (base, token, member, id) = session;
        let (sender, answers) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(
                whelk_server_client::loop_status(&base, token.as_deref(), member.as_deref(), &id)
                    .map(|status| match status.spent_micros {
                        Some(micros) => {
                            format!(
                                "this session has spent ${:.2}.",
                                micros as f64 / 1_000_000.0
                            )
                        }
                        None => "this server does not report what a session has spent.".to_string(),
                    })
                    .map(|sentence| (sentence, false)),
            );
        });
        self.commanding = Some(answers);
    }

    fn run_loop_command(&mut self, command: whelk_core::composer::LoopCommand) {
        let session = match self.armed_session() {
            Ok(session) => session,
            Err(sentence) => {
                self.notice = Some((sentence, true));
                return;
            }
        };
        let (base, token, member, id) = session;
        let (sender, answers) = std::sync::mpsc::channel();
        let iterations = command.max_iterations;
        std::thread::spawn(move || {
            let _ = sender.send(
                whelk_server_client::arm_loop(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &id,
                    &command.prompt,
                    command.max_iterations,
                    command.done_marker.as_deref(),
                    Some(command.max_spend_micros),
                )
                .map(|()| (format!("the loop ran {iterations} iteration(s)."), true)),
            );
        });
        self.commanding = Some(answers);
    }

    fn conversation_research(&self, conversation_id: &str) -> bool {
        self.record
            .store
            .setting(&format!("research.{conversation_id}"))
            .ok()
            .flatten()
            .as_deref()
            == Some("1")
    }

    fn set_conversation_research(&self, conversation_id: &str, on: bool) {
        let _ = self.record.store.set_setting(
            &format!("research.{conversation_id}"),
            if on { "1" } else { "" },
        );
    }

    pub(crate) fn turn_task(
        &self,
        conversation_id: &str,
        draft: &str,
    ) -> whelk_core::routing::RouterTask {
        if self.conversation_research(conversation_id) {
            whelk_core::routing::RouterTask::Research
        } else {
            whelk_core::task_heuristic::classify_task(draft.to_string()).task
        }
    }

    fn switch_research(&mut self, raw: &str) {
        let Some(conversation) = self.current().cloned() else {
            self.notice = Some(("no chat is open.".to_string(), true));
            return;
        };
        let on = match raw {
            "off" => false,
            "on" | "" => true,
            _ => {
                self.notice = Some(("research needs on or off.".to_string(), true));
                return;
            }
        };
        self.set_conversation_research(&conversation.id, on);
        self.typed.clear();
        self.notice = Some((
            if on {
                "this chat routes each turn to the research model on a Whelk Server.".to_string()
            } else {
                "this chat routes each turn by its content.".to_string()
            },
            false,
        ));
    }

    fn set_conversation_memory(&self, conversation_id: &str, on: bool) {
        let _ = self.record.store.set_setting(
            &format!("memory.{conversation_id}"),
            if on { "1" } else { "" },
        );
    }

    fn switch_memory(&mut self, raw: &str) {
        let Some(conversation) = self.current().cloned() else {
            self.notice = Some(("no chat is open.".to_string(), true));
            return;
        };
        let on = match raw {
            "off" => false,
            "on" | "" => true,
            _ => {
                self.notice = Some(("memory needs on or off.".to_string(), true));
                return;
            }
        };
        let policy = self.team_policy();
        if on && !whelk_server_client::managed_policy::allows_connector(&policy, "memory") {
            self.notice = Some((
                whelk_server_client::managed_policy::connectors_limited(
                    &whelk_server_client::managed_policy::owner(&policy),
                ),
                true,
            ));
            return;
        }
        self.set_conversation_memory(&conversation.id, on);
        if let Some(armed) = self.armed.get(&conversation.id) {
            let _ = whelk_server_client::set_connector(
                &armed.base_url,
                armed.token.as_deref(),
                armed.member.as_deref(),
                &armed.session_id,
                "memory",
                on,
            );
        }
        self.typed.clear();
        self.notice = Some((
            if on {
                "this chat lets the agent use its saved memory.".to_string()
            } else {
                "this chat does not use the agent's memory.".to_string()
            },
            false,
        ));
    }

    fn open_devices(&mut self) {
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((
                "add a Whelk Server. The devices it can wake appear here.".to_string(),
                false,
            ));
            return;
        };
        let base = server.base_url.clone();
        let token = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let result = whelk_server_client::devices::list(&base, token.as_deref())
            .map_err(|end| whelk_server_client::sentence_for_end(&end));
        self.overlay = Some(Overlay::Devices(DevicesPanel { result }));
    }

    fn devices_key(&mut self, code: KeyCode) {
        if matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
            self.overlay = None;
        }
    }

    /// Open the start-a-council picker (WHK-608). The council runs on an armed
    /// Whelk Server session, so a plain chat has nothing to fan from.
    fn open_council(&mut self, prompt: String) {
        let Some(session) = self.armed_target() else {
            self.notice = Some((
                "arm a workspace on a Whelk Server to start a council.".to_string(),
                false,
            ));
            return;
        };
        let rows = whelk_server_client::council_seats(
            &session.base_url,
            session.token.as_deref(),
            session.member.as_deref(),
            &session.session_id,
        )
        .unwrap_or_default();
        let picked = vec![false; rows.len()];
        self.overlay = Some(Overlay::Council(Box::new(CouncilPanel {
            session,
            prompt,
            rows,
            cursor: 0,
            picked,
            review: false,
            chairman: None,
        })));
    }

    fn council_key(&mut self, code: KeyCode) {
        let Some(Overlay::Council(panel)) = &mut self.overlay else {
            return;
        };
        match code {
            KeyCode::Esc | KeyCode::Char('q') => self.overlay = None,
            KeyCode::Up => panel.cursor = panel.cursor.saturating_sub(1),
            KeyCode::Down => {
                if panel.cursor + 1 < panel.rows.len() {
                    panel.cursor += 1;
                }
            }
            KeyCode::Char(' ') => {
                if let Some(flag) = panel.picked.get_mut(panel.cursor) {
                    *flag = !*flag;
                    if *flag && panel.chairman.is_none() {
                        panel.chairman = Some(panel.cursor);
                    }
                }
            }
            KeyCode::Char('r') | KeyCode::Char('R') => panel.review = !panel.review,
            KeyCode::Char('c') | KeyCode::Char('C') => {
                if panel.picked.get(panel.cursor).copied().unwrap_or(false) {
                    panel.chairman = Some(panel.cursor);
                }
            }
            KeyCode::Enter => self.start_council(),
            _ => {}
        }
    }

    fn start_council(&mut self) {
        let Some(Overlay::Council(panel)) = &self.overlay else {
            return;
        };
        if panel.prompt.trim().is_empty() || !panel.picked.iter().any(|flag| *flag) {
            self.notice = Some((
                "pick at least one endpoint, and type a prompt after /council.".to_string(),
                true,
            ));
            return;
        }
        let picks: Vec<whelk_server_client::HubCouncilSeat> = panel
            .rows
            .iter()
            .zip(&panel.picked)
            .filter(|(_, flag)| **flag)
            .filter_map(|(seat, _)| {
                seat.models
                    .first()
                    .map(|model| whelk_server_client::HubCouncilSeat {
                        server: seat.server.clone(),
                        model: model.clone(),
                    })
            })
            .collect();
        let chairman = panel
            .chairman
            .and_then(|index| panel.rows.get(index))
            .map(|seat| seat.server.clone());
        let session = panel.session.clone();
        let prompt = panel.prompt.clone();
        let review = panel.review;
        let _ = whelk_server_client::start_council(
            &session.base_url,
            session.token.as_deref(),
            session.member.as_deref(),
            &session.session_id,
            &prompt,
            picks,
            review,
            chairman,
        );
        self.overlay = None;
    }

    fn conversation_skills(&self, conversation_id: &str) -> Vec<String> {
        self.record
            .store
            .setting(&format!("skills.{conversation_id}"))
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .unwrap_or_default()
    }

    fn set_conversation_skills(&self, conversation_id: &str, ids: &[String]) {
        let value = if ids.is_empty() {
            String::new()
        } else {
            serde_json::to_string(ids).unwrap_or_default()
        };
        let _ = self
            .record
            .store
            .set_setting(&format!("skills.{conversation_id}"), &value);
    }

    fn open_skills(&mut self) {
        let Some(conversation) = self.current().cloned() else {
            self.notice = Some(("no chat is open.".to_string(), true));
            return;
        };
        let Some(server) = crate::arm::hub(&self.record.store).ok().flatten() else {
            self.notice = Some((
                "add a Whelk Server. The skills it offers appear here.".to_string(),
                false,
            ));
            return;
        };
        let base = server.base_url.clone();
        let token = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let result = whelk_server_client::skills::list(&base, token.as_deref())
            .map_err(|end| whelk_server_client::sentence_for_end(&end));
        let chosen = self.conversation_skills(&conversation.id);
        self.overlay = Some(Overlay::Skills(SkillsPanel {
            conversation_id: conversation.id,
            result,
            chosen,
            cursor: 0,
        }));
    }

    fn skills_key(&mut self, code: KeyCode) {
        let Some(Overlay::Skills(panel)) = self.overlay.as_mut() else {
            return;
        };
        let count = panel.result.as_ref().map(|list| list.len()).unwrap_or(0);
        match code {
            KeyCode::Esc | KeyCode::Char('q') => self.overlay = None,
            KeyCode::Up | KeyCode::Char('k') if count > 0 => {
                panel.cursor = panel.cursor.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') if count > 0 => {
                if panel.cursor + 1 < count {
                    panel.cursor += 1;
                }
            }
            KeyCode::Char(' ') | KeyCode::Enter => {
                let Ok(list) = panel.result.as_ref() else {
                    return;
                };
                let Some(skill) = list.get(panel.cursor) else {
                    return;
                };
                let id = skill.id.clone();
                if let Some(at) = panel.chosen.iter().position(|known| known == &id) {
                    panel.chosen.remove(at);
                } else {
                    panel.chosen.push(id);
                }
                let (conversation_id, chosen) =
                    (panel.conversation_id.clone(), panel.chosen.clone());
                self.set_conversation_skills(&conversation_id, &chosen);
            }
            _ => {}
        }
    }

    fn switch_effort(&mut self, raw: &str) {
        let Some(conversation) = self.current().cloned() else {
            self.notice = Some(("no chat is open.".to_string(), true));
            return;
        };
        let Some(level) = whelk_core::reasoning::reasoning_effort_from_wire(raw.to_string()) else {
            self.notice = Some((
                "effort needs a level: low, medium or high.".to_string(),
                true,
            ));
            return;
        };
        let wire = whelk_core::reasoning::reasoning_effort_openai(level);
        match self
            .record
            .store
            .set_reasoning_effort(&conversation.id, Some(&wire))
        {
            Ok(_) => {
                self.typed.clear();
                if let Ok(fresh) = self.record.conversations() {
                    self.conversations = fresh;
                }
                self.notice = Some((format!("this chat now uses {wire} effort."), false));
            }
            Err(error) => {
                self.notice = Some((format!("the effort was not changed: {error}"), true))
            }
        }
    }

    fn switch_model(&mut self, model: &str) {
        if self
            .current()
            .is_some_and(|it| self.armed.contains_key(&it.id))
        {
            self.switch_armed_model(model);
            return;
        }
        let Some(conversation) = self.current().cloned() else {
            self.notice = Some(("no chat is open.".to_string(), true));
            return;
        };
        match self
            .record
            .store
            .set_conversation_model(&conversation.id, model)
        {
            Ok(_) => {
                self.typed.clear();
                if let Ok(fresh) = self.record.conversations() {
                    self.conversations = fresh;
                }
                self.notice = Some((format!("this chat now uses {model}."), false));
            }
            Err(error) => self.notice = Some((format!("the model was not changed: {error}"), true)),
        }
    }

    fn switch_armed_model(&mut self, model: &str) {
        let (base, token, member, id) = match self.armed_session() {
            Ok(session) => session,
            Err(sentence) => {
                self.notice = Some((sentence, true));
                return;
            }
        };
        let (sender, answers) = std::sync::mpsc::channel();
        let model = model.to_string();
        std::thread::spawn(move || {
            let _ = sender.send(
                whelk_server_client::set_session_model(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &id,
                    &model,
                )
                .map(|()| (format!("the next turn of this session uses {model}."), true)),
            );
        });
        self.commanding = Some(answers);
    }

    fn export_path(&self, format: ExportFormat) -> std::path::PathBuf {
        let typed = self.typed.trim();
        if typed.is_empty() {
            let title = self
                .current()
                .map(|it| it.title.clone())
                .unwrap_or_default();
            return std::path::PathBuf::from(format!(
                "{}.{}",
                whelk_core::export::safe_file_name(title),
                format.extension()
            ));
        }
        std::path::PathBuf::from(whelk_core::typed_path::expand_home(
            typed,
            std::env::var("HOME").ok().as_deref(),
        ))
    }

    fn export_typed_path(&mut self, format: ExportFormat) {
        let Some(conversation) = self.current().cloned() else {
            self.notice = Some(("no chat is open to export.".to_string(), false));
            return;
        };
        let events: Vec<String> = self
            .record
            .store
            .events(&conversation.id)
            .map(|rows| rows.into_iter().map(|row| row.payload).collect())
            .unwrap_or_default();
        let title = conversation.title.clone();
        let body = match format {
            ExportFormat::Markdown => whelk_core::export::export_markdown(
                events,
                title,
                whelk_core::export::SpeakerLabels {
                    user: "You".to_string(),
                    assistant: "Assistant".to_string(),
                    system: "System".to_string(),
                    tool_result: "Result".to_string(),
                },
            ),
            ExportFormat::Json => whelk_core::export::export_json(events, title),
        };
        if body.trim().is_empty() {
            self.notice = Some((
                "that chat could not be read, so there was nothing to export.".to_string(),
                true,
            ));
            return;
        }

        let typed = !self.typed.trim().is_empty();
        let path = self.export_path(format);
        match std::fs::write(&path, body) {
            Ok(()) => {
                if typed {
                    self.typed.clear();
                }
                self.notice = Some((format!("exported to {}.", path.display()), false));
            }
            Err(error) => {
                self.notice = Some((format!("{} was not written: {error}", path.display()), true));
            }
        }
    }

    fn attach_typed_path(&mut self) {
        let typed = self.typed.trim();
        if typed.is_empty() {
            self.notice = Some((
                "type a path first: Ctrl-O attaches the file the line names. The terminal has no camera, so attach a saved photo by its path."
                    .to_string(),
                false,
            ));
            return;
        }
        let path = std::path::PathBuf::from(whelk_core::typed_path::expand_home(
            typed,
            std::env::var("HOME").ok().as_deref(),
        ));
        match whelk_record::attachment::Attachment::from_path(&path) {
            Ok(Ok(attachment)) => {
                let name = attachment
                    .filename
                    .clone()
                    .unwrap_or_else(|| typed.to_string());
                let note = attachment.note().map(|note| format!(" ({note})"));
                self.pending.push(attachment);
                self.typed.clear();
                self.notice = Some((
                    format!("attached {name}{}.", note.unwrap_or_default()),
                    false,
                ));
            }
            Ok(Err(refusal)) => {
                let sentence = match refusal {
                    whelk_record::attachment::AttachmentRefusal::TooLarge => format!(
                        "{typed} is over {} MB, so it was not attached.",
                        whelk_core::document_ingest::MAX_ATTACHMENT_BYTES / (1024 * 1024)
                    ),
                    whelk_record::attachment::AttachmentRefusal::Unsupported => format!(
                        "{typed} is not an image, a PDF or a text file, so it was not attached."
                    ),
                };
                self.notice = Some((sentence, true));
            }
            Err(error) => {
                self.notice = Some((format!("{typed} could not be read: {error}"), true));
            }
        }
    }

    /// The mentions a message names, split by who can answer them: the
    /// device's own folder grants answer here, in memory; the rest are
    /// returned as targets for the armed session's server, which is asked on
    /// the send thread rather than this one.
    pub(crate) fn resolve_mentions(
        &self,
        text: &str,
    ) -> (Vec<whelk_core::event::ContextSnapshot>, Vec<String>) {
        let mentions = whelk_core::mention::parse_mentions(text.to_string());
        if mentions.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let grants = self.record.store.mention_grants().unwrap_or_default();
        let names: Vec<String> = grants.iter().map(|grant| grant.name.clone()).collect();

        let mut snapshots = Vec::new();
        let mut remote = Vec::new();
        for mention in mentions {
            let target = mention.target.clone();
            if target.is_empty() {
                continue;
            }
            match whelk_core::mention::mention_grant_named(target.clone(), names.clone()) {
                Some(named) => {
                    if let Some(snapshot) = resolve_against_grants(&grants, &named, &target) {
                        snapshots.push(snapshot);
                    }
                }
                None => remote.push(target),
            }
        }
        (snapshots, remote)
    }

    pub(crate) fn submit(&mut self) {
        self.picker = None;
        let text = self.typed.trim().to_string();
        if text.is_empty() {
            return;
        }
        if text == "/watch" || text.starts_with("/watch ") {
            let link = text
                .strip_prefix("/watch")
                .unwrap_or_default()
                .trim()
                .to_string();
            self.watch_command(&link);
            self.typed.clear();
            return;
        }
        if self.watching.is_some() {
            self.notice = Some((
                format!(
                    "{} Type /watch to stop watching.",
                    watch::READ_ONLY_SENTENCE
                ),
                false,
            ));
            return;
        }
        if text == "/clone" || text.starts_with("/clone ") {
            if self.streaming.is_some() || self.sending.is_some() {
                self.notice = Some(("a turn is still in flight. Wait for it.".to_string(), false));
                return;
            }
            let args = text
                .strip_prefix("/clone")
                .unwrap_or_default()
                .trim()
                .to_string();
            self.run_clone_command(&args);
            self.typed.clear();
            return;
        }
        if text == "/effort" || text.starts_with("/effort ") {
            let args = text
                .strip_prefix("/effort")
                .unwrap_or_default()
                .trim()
                .to_string();
            self.switch_effort(&args);
            return;
        }
        if text == "/research" || text.starts_with("/research ") {
            let args = text
                .strip_prefix("/research")
                .unwrap_or_default()
                .trim()
                .to_string();
            self.switch_research(&args);
            return;
        }
        if text == "/memory" || text.starts_with("/memory ") {
            let args = text
                .strip_prefix("/memory")
                .unwrap_or_default()
                .trim()
                .to_string();
            self.switch_memory(&args);
            return;
        }
        if text == "/devices" {
            self.open_devices();
            self.typed.clear();
            return;
        }
        if text == "/skills" {
            self.open_skills();
            self.typed.clear();
            return;
        }
        if text == "/council" || text.starts_with("/council ") {
            let prompt = text
                .strip_prefix("/council")
                .unwrap_or_default()
                .trim()
                .to_string();
            self.open_council(prompt);
            self.typed.clear();
            return;
        }
        let command = !matches!(
            whelk_core::composer::parse_command(&text),
            whelk_core::composer::ComposerInput::Message
        );
        if command && (self.streaming.is_some() || self.sending.is_some()) {
            self.notice = Some(("a turn is still in flight. Wait for it.".to_string(), false));
            return;
        }
        match whelk_core::composer::parse_command(&text) {
            whelk_core::composer::ComposerInput::Message => self.retry_at = None,
            whelk_core::composer::ComposerInput::Invalid { refusal, args } => {
                self.notice = Some((command_refusal_sentence(refusal, &args), true));
                return;
            }
            whelk_core::composer::ComposerInput::Stop => {
                self.run_stop_command();
                return;
            }
            whelk_core::composer::ComposerInput::Net { action } => {
                self.start_net_command(action);
                self.typed.clear();
                return;
            }
            whelk_core::composer::ComposerInput::Spend => {
                self.run_spend_command();
                return;
            }
            whelk_core::composer::ComposerInput::Model { model } => {
                self.switch_model(&model);
                return;
            }
            whelk_core::composer::ComposerInput::Folder { action } => {
                self.run_folder_command(action);
                return;
            }
            whelk_core::composer::ComposerInput::Loop { command } => {
                self.run_loop_command(command);
                return;
            }
        }
        let attached: Vec<whelk_record::attachment::Attachment> = self.pending.drain(..).collect();
        self.title_from_first_message(&text, &attached);
        let documents: Vec<_> = attached.iter().map(|it| it.as_document()).collect();
        let text = whelk_core::document::prompt_with_documents(&text, &documents);
        let (snapshots, remote_mentions) = self.resolve_mentions(&text);
        let images: Vec<String> = attached
            .iter()
            .filter(|it| it.kind.is_image_part())
            .map(|it| it.data_url())
            .collect();
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            self.notice = Some(("no chat yet. Press ^B to start one.".to_string(), true));
            return;
        };
        if self.queues_follow_up() {
            self.queue_follow_up(&conversation, text, &attached);
            return;
        }
        if let Some(session) = self.armed.get(&conversation) {
            let (base, token, member, id) = (
                session.base_url.clone(),
                session.token.clone(),
                session.member.clone(),
                session.session_id.clone(),
            );
            let (sender, receiver) = std::sync::mpsc::channel();
            let body = match whelk_record::archive::board_note(&self.record.store, &conversation) {
                Some(note) => format!("{note}\n\n{text}"),
                None => text.clone(),
            };
            let local = snapshots;
            std::thread::spawn(move || {
                // A mention the server answers is asked here, one round trip
                // each, so the screen keeps drawing while it waits.
                let mut snapshots = local;
                for target in remote_mentions {
                    if let Ok(snapshot) = whelk_server_client::resolve_mention(
                        &base,
                        token.as_deref(),
                        member.as_deref(),
                        &id,
                        "",
                        &target,
                    ) {
                        snapshots.push(snapshot);
                    }
                }
                let body = whelk_core::mention::prompt_with_mentions(&body, &snapshots);
                let _ = sender.send(whelk_server_client::send_turn(
                    &base,
                    token.as_deref(),
                    member.as_deref(),
                    &id,
                    &body,
                    &images,
                    None,
                ));
            });
            self.sending = Some(receiver);
            self.typed.clear();
            self.notice = None;
            return;
        }
        // A plain chat has no server to ask: a mention no grant answers stays
        // as typed.
        let text = whelk_core::mention::prompt_with_mentions(&text, &snapshots);
        let task = self.turn_task(&conversation, &text);
        let (server, model) = match self.chat_route(task) {
            ChatRoute::Ready(server, model) => (*server, model),
            ChatRoute::NoModel(server_name) => {
                self.record_no_model_known(&conversation, &text, snapshots, &server_name);
                return;
            }
            ChatRoute::Unavailable => return,
        };

        let events = chat::user_turn_with_mentions(&text, snapshots);
        let batch: Vec<(String, String)> = events
            .iter()
            .filter_map(|event| {
                let json = serde_json::to_string(event).ok()?;
                let value: serde_json::Value = serde_json::from_str(&json).ok()?;
                Some((value.get("type")?.as_str()?.to_string(), json))
            })
            .collect();
        if let Err(error) = self
            .record
            .store
            .append_batch(&conversation, now_ms(), &batch)
        {
            self.notice = Some((format!("that message could not be saved: {error}"), true));
            return;
        }
        let message_id = events.iter().find_map(|event| match event {
            whelk_core::event::SessionEvent::MessageStart(start) => {
                Some(start.message_id.0.clone())
            }
            _ => None,
        });
        self.notice = None;
        if let Some(message_id) = message_id {
            for (index, attachment) in attached.iter().enumerate() {
                let row = whelk_record::store::Attachment {
                    id: format!("att-{message_id}-{index}"),
                    conversation_id: conversation.clone(),
                    message_id: message_id.clone(),
                    kind: attachment.kind.wire().to_string(),
                    mime_type: attachment.mime_type.clone(),
                    filename: attachment.filename.clone(),
                    data: attachment.bytes.clone(),
                    created_at: now_ms(),
                };
                if let Err(error) = self.record.store.add_attachment(&row) {
                    self.notice = Some((
                        format!("that file was not stored with the turn: {error}"),
                        true,
                    ));
                }
            }
        }
        self.typed.clear();
        self.load_selected();

        let history = chat_history(&self.transcript.messages);
        self.stream_chat(conversation, server, model, history, images, None, None);
    }

    pub(crate) fn chat_route(&mut self, task: whelk_core::routing::RouterTask) -> ChatRoute {
        let named = self.current().and_then(|it| it.server_id.clone());
        let server = match named
            .and_then(|id| self.record.server(&id))
            .map(Ok)
            .unwrap_or_else(|| self.record.chat_server())
        {
            Ok(server) => server,
            Err(problem) => {
                self.notice = Some((problem.to_string(), true));
                return ChatRoute::Unavailable;
            }
        };
        if let Some(refusal) = whelk_server_client::managed_policy::cloud_refusal(
            &self.team_policy(),
            &server.kind,
            &server.base_url,
            &server.name,
        ) {
            self.notice = Some((refusal, true));
            return ChatRoute::Unavailable;
        }
        let chosen = self
            .current()
            .and_then(|it| it.model_id.clone())
            .or_else(|| {
                if server.kind == whelk_record::store::KIND_WHELK_HUB {
                    Some(whelk_core::routing::server_route_model(task))
                } else {
                    server.default_model.clone()
                }
            });
        let Some(model) = chosen else {
            self.notice = Some((
                "this server declares no model. Choose one on a client that shares this device's \
                 record."
                    .to_string(),
                true,
            ));
            return ChatRoute::NoModel(server.name);
        };
        ChatRoute::Ready(Box::new(server), model)
    }

    fn record_no_model_known(
        &mut self,
        conversation: &str,
        text: &str,
        snapshots: Vec<whelk_core::event::ContextSnapshot>,
        server_name: &str,
    ) {
        let events = chat::no_model_known_turn(text, snapshots, server_name);
        let batch: Vec<(String, String)> = events
            .iter()
            .filter_map(|event| {
                let json = serde_json::to_string(event).ok()?;
                let value: serde_json::Value = serde_json::from_str(&json).ok()?;
                Some((value.get("type")?.as_str()?.to_string(), json))
            })
            .collect();
        if let Err(error) = self
            .record
            .store
            .append_batch(conversation, now_ms(), &batch)
        {
            self.notice = Some((format!("that message could not be saved: {error}"), true));
            return;
        }
        self.typed.clear();
        self.load_selected();
    }

    pub(crate) fn retry_last_turn(&mut self) {
        if self.retry_follow_up() {
            return;
        }
        if self.streaming.is_some() || self.sending.is_some() {
            self.notice = Some(("a turn is still in flight. Wait for it.".to_string(), false));
            return;
        }
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            return;
        };
        self.retry_at = None;
        let messages = &self.transcript.messages;
        let roles = messages
            .iter()
            .map(|message| message.role.wire().to_string())
            .collect();
        let Some(plan) = whelk_core::retry::retry_plan(roles) else {
            self.notice = Some(("there is no message to retry.".to_string(), false));
            return;
        };
        let asked = messages[plan.keep as usize - 1].id.0.clone();
        let images = self.record.store.image_urls(&conversation, &asked);
        if transcript_mode(&self.transcript) == SessionMode::Work {
            // A bound agent session has no continue-on-another-route; re-prompt
            // the session with the last user message.
            let text: String = messages[plan.keep as usize - 1]
                .segments
                .iter()
                .filter_map(|segment| match segment {
                    Segment::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            self.retry_armed_turn(conversation, text, images);
            return;
        }
        let supersedes = plan
            .supersedes
            .map(|index| messages[index as usize].id.0.clone());
        let history = chat_history(&messages[..plan.keep as usize]);
        let draft: String = messages[plan.keep as usize - 1]
            .segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let task = self.turn_task(&conversation, &draft);
        let (server, model) = match self.chat_route(task) {
            ChatRoute::Ready(server, model) => (*server, model),
            _ => return,
        };
        self.notice = None;
        self.stream_chat(
            conversation,
            server,
            model,
            history,
            images,
            supersedes,
            None,
        );
    }

    /// Re-prompt an armed session with the last user message, so a failed agent
    /// turn is not a dead end. An agent session is bound to one model, so there
    /// is no continue-on-another-route.
    fn retry_armed_turn(&mut self, conversation: String, text: String, images: Vec<String>) {
        if text.trim().is_empty() {
            return;
        }
        let Some(session) = self.armed.get(&conversation) else {
            return;
        };
        let (base, token, member, id) = (
            session.base_url.clone(),
            session.token.clone(),
            session.member.clone(),
            session.session_id.clone(),
        );
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(whelk_server_client::send_turn(
                &base,
                token.as_deref(),
                member.as_deref(),
                &id,
                &text,
                &images,
                None,
            ));
        });
        self.sending = Some(receiver);
        self.notice = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stream_chat(
        &mut self,
        conversation: String,
        server: whelk_record::store::Server,
        model: String,
        history: Vec<(Role, String)>,
        images: Vec<String>,
        supersedes: Option<String>,
        system_prompt: Option<String>,
    ) {
        let key = if server.has_api_key {
            whelk_record::key::server_key(&server.id).ok().flatten()
        } else {
            None
        };
        let persona = match system_prompt
            .map(|it| Ok(Some(it)))
            .unwrap_or_else(|| self.record.store.system_prompt_for(&conversation))
        {
            Ok(persona) => persona.filter(|it| !it.trim().is_empty()),
            Err(error) => {
                self.notice = Some((
                    format!("This chat's prompt could not be read ({error}), so nothing was sent."),
                    true,
                ));
                return;
            }
        };
        let message_id = format!("a{}", chat::short_id());
        let stored_effort = self
            .record
            .store
            .conversation_by_id(&conversation)
            .ok()
            .flatten()
            .and_then(|row| row.reasoning_effort);
        let reasoning_effort =
            whelk_core::reasoning::effective_reasoning_effort(model.clone(), stored_effort);
        self.streaming = Some(Turn {
            conversation: conversation.clone(),
            cloud: server.kind == whelk_record::store::KIND_ANTHROPIC
                || (server.kind == whelk_record::store::KIND_OPENAI_COMPAT
                    && whelk_core::exposure::endpoint_is_cloud(server.base_url.clone())),
            updates: chat::send(
                server.base_url.clone(),
                model,
                key,
                message_id,
                persona,
                history,
                images,
                conversation,
                server.dialect.clone(),
                reasoning_effort,
            ),
            waiting: false,
            supersedes,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::next_transcript_scroll;

    #[test]
    fn scrolling_up_from_the_bottom_parks_one_page_above_the_end() {
        assert_eq!(next_transcript_scroll(None, 100, 20, true), Some(80));
    }

    #[test]
    fn scrolling_down_to_the_end_pins_the_view_to_the_latest() {
        assert_eq!(next_transcript_scroll(Some(90), 100, 20, false), None);
        assert_eq!(next_transcript_scroll(Some(85), 100, 20, false), None);
    }

    #[test]
    fn scrolling_down_short_of_the_end_keeps_the_offset() {
        assert_eq!(next_transcript_scroll(Some(40), 100, 20, false), Some(60));
    }

    #[test]
    fn scrolling_up_never_goes_below_zero() {
        assert_eq!(next_transcript_scroll(Some(10), 100, 20, true), Some(0));
    }
}
