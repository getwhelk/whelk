use std::cell::RefCell;
use std::rc::Rc;

use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use whelk_core::change_set::{ChangeRow, StageState};
use whelk_server_client::changes::{ChangesPane, Target};

struct View {
    pane: RefCell<ChangesPane>,
    list: gtk4::ListBox,
    diff: gtk4::ScrolledWindow,
    branch: gtk4::Label,
    status: gtk4::Label,
    refs: gtk4::ListBox,
    search: gtk4::Entry,
    new_name: gtk4::Entry,
    repo_controls: gtk4::Box,
    init: gtk4::Button,
}

impl View {
    fn render(self: &Rc<Self>) {
        let pane = self.pane.borrow();
        let not_a_repo = pane.not_a_repo();
        self.repo_controls.set_visible(!not_a_repo);
        self.init.set_visible(not_a_repo);
        let branch = pane
            .set
            .as_ref()
            .and_then(|set| set.as_ref().ok())
            .and_then(|set| set.branch.clone());
        self.branch.set_text(branch.as_deref().unwrap_or_default());
        while let Some(child) = self.refs.first_child() {
            self.refs.remove(&child);
        }
        for git_ref in pane.shown_refs() {
            self.refs.append(&self.ref_row(&git_ref));
        }
        let (said, failed) = match (&pane.status, pane.empty_sentence()) {
            (Some((said, failed)), _) => (said.clone(), *failed),
            (None, Some(said)) => (said, false),
            (None, None) => (String::new(), false),
        };
        self.status.set_text(&said);
        if failed {
            self.status.add_css_class("whelk-failure");
        } else {
            self.status.remove_css_class("whelk-failure");
        }
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        for (index, row) in pane.rows.iter().enumerate() {
            self.list.append(&self.row(index, row));
        }
        if let Some(row) = pane
            .selected
            .and_then(|index| self.list.row_at_index(index as i32))
        {
            self.list.select_row(Some(&row));
        }
        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        match &pane.diff {
            Some(Ok(patch)) => {
                let hunks = pane.hunks();
                if hunks.is_empty() {
                    body.append(&crate::window::patch_view(patch));
                } else {
                    for hunk in hunks {
                        body.append(&self.hunk_bar(hunk.index));
                        let start = hunk.patch.find(&hunk.header).unwrap_or(0);
                        body.append(&crate::window::patch_view(&hunk.patch[start..]));
                    }
                }
            }
            Some(Err(sentence)) => body.append(&gtk4::Label::new(Some(sentence))),
            None => {}
        }
        self.diff.set_child(Some(&body));
    }

    fn ref_row(self: &Rc<Self>, git_ref: &whelk_core::change_set::GitRef) -> gtk4::Box {
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let mark = if git_ref.current { "\u{258c} " } else { "  " };
        let label = gtk4::Label::new(Some(&format!("{mark}{}", git_ref.name)));
        label.add_css_class("whelk-mono");
        label.set_hexpand(true);
        label.set_xalign(0.0);
        label.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        line.append(&label);
        let kind = gtk4::Label::new(Some(&git_ref.kind));
        kind.add_css_class("whelk-mono");
        kind.add_css_class("whelk-meta");
        line.append(&kind);
        if git_ref.kind == "branch" && !git_ref.current {
            let switch = gtk4::Button::with_label("Switch");
            let view = self.clone();
            let name = git_ref.name.clone();
            switch.connect_clicked(move |_| view.pane.borrow_mut().switch_ref(&name));
            line.append(&switch);
        }
        line
    }

    fn hunk_bar(self: &Rc<Self>, index: u32) -> gtk4::Box {
        let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        bar.set_halign(gtk4::Align::End);
        let accept = gtk4::Button::with_label("Accept hunk");
        let reject = gtk4::Button::with_label("Reject hunk");
        let on_accept = self.clone();
        accept.connect_clicked(move |_| on_accept.pane.borrow_mut().accept_hunk(index));
        let on_reject = self.clone();
        reject.connect_clicked(move |_| on_reject.pane.borrow_mut().reject_hunk(index));
        bar.append(&accept);
        bar.append(&reject);
        bar
    }

    fn row(self: &Rc<Self>, index: usize, row: &ChangeRow) -> gtk4::Box {
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        line.set_margin_start(8 + 14 * row.depth as i32);
        let check = gtk4::CheckButton::new();
        check.set_active(row.stage == StageState::Staged);
        check.set_inconsistent(row.stage == StageState::Partial);
        check.set_tooltip_text(Some(&row.name));
        let view = self.clone();
        check.connect_toggled(move |_| view.pane.borrow_mut().toggle(index));
        line.append(&check);
        let slash = if row.folder { "/" } else { "" };
        let name = gtk4::Label::new(Some(&format!("{}{slash}", row.name)));
        name.add_css_class("whelk-mono");
        name.set_hexpand(true);
        name.set_xalign(0.0);
        name.set_ellipsize(gtk4::pango::EllipsizeMode::Middle);
        line.append(&name);
        let status = gtk4::Label::new(Some(&row.status));
        status.add_css_class("whelk-mono");
        status.add_css_class("whelk-meta");
        line.append(&status);
        line
    }
}

#[allow(clippy::type_complexity)]
fn build(
    target: Target,
) -> (
    Rc<View>,
    gtk4::Box,
    gtk4::Entry,
    gtk4::Button,
    gtk4::Button,
    gtk4::Button,
) {
    let list = gtk4::ListBox::new();
    list.add_css_class("whelk-list");
    let tree = gtk4::ScrolledWindow::new();
    tree.set_child(Some(&list));
    let diff = gtk4::ScrolledWindow::new();
    let panes = gtk4::Paned::new(gtk4::Orientation::Horizontal);
    panes.set_start_child(Some(&tree));
    panes.set_end_child(Some(&diff));
    panes.set_position(340);
    panes.set_vexpand(true);

    let branch = gtk4::Label::new(None);
    branch.add_css_class("whelk-mono");
    branch.add_css_class("whelk-meta");
    branch.set_xalign(0.0);
    let status = gtk4::Label::new(None);
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.set_selectable(true);
    let message = gtk4::Entry::new();
    message.set_placeholder_text(Some("Commit message"));
    message.set_hexpand(true);
    let commit = gtk4::Button::with_label("Commit");
    let pr = gtk4::Button::with_label("Open a PR");
    let update = gtk4::Button::with_label("Update from upstream");
    let bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    bar.append(&message);
    bar.append(&commit);
    bar.append(&pr);
    bar.append(&update);

    let search = gtk4::Entry::new();
    search.set_placeholder_text(Some("Find a branch or worktree"));
    search.set_hexpand(true);
    let new_name = gtk4::Entry::new();
    new_name.set_placeholder_text(Some("New branch name"));
    new_name.set_hexpand(true);
    let new_branch = gtk4::Button::with_label("New branch");
    let new_worktree = gtk4::Button::with_label("New worktree");
    let refs = gtk4::ListBox::new();
    refs.add_css_class("whelk-list");
    let refs_scroll = gtk4::ScrolledWindow::new();
    refs_scroll.set_child(Some(&refs));
    refs_scroll.set_min_content_height(96);
    let refs_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    refs_bar.append(&new_name);
    refs_bar.append(&new_branch);
    refs_bar.append(&new_worktree);

    let repo_controls = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    repo_controls.append(&branch);
    repo_controls.append(&search);
    repo_controls.append(&refs_scroll);
    repo_controls.append(&refs_bar);
    repo_controls.append(&bar);
    let init = gtk4::Button::with_label("Initialize a repository");
    init.set_halign(gtk4::Align::Start);

    let footer = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    footer.set_margin_top(12);
    footer.set_margin_bottom(12);
    footer.set_margin_start(16);
    footer.set_margin_end(16);
    footer.append(&repo_controls);
    footer.append(&init);
    footer.append(&status);

    let layout = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    layout.add_css_class("whelk-content");
    layout.append(&adw::HeaderBar::new());
    layout.append(&panes);
    layout.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    layout.append(&footer);

    let view = Rc::new(View {
        pane: RefCell::new(ChangesPane::open(target)),
        list,
        diff,
        branch,
        status,
        refs,
        search,
        new_name,
        repo_controls,
        init: init.clone(),
    });
    let initing = view.clone();
    init.connect_clicked(move |_| {
        initing.pane.borrow_mut().init();
        initing.render();
    });
    let searching = view.clone();
    view.search.connect_changed(move |entry| {
        searching.pane.borrow_mut().ref_search = entry.text().to_string();
        searching.render();
    });
    let branching = view.clone();
    new_branch.connect_clicked(move |_| {
        let name = branching.new_name.text().trim().to_string();
        if !name.is_empty() {
            branching.new_name.set_text("");
            branching.pane.borrow_mut().create_ref(&name, false);
        }
    });
    let worktreeing = view.clone();
    new_worktree.connect_clicked(move |_| {
        let name = worktreeing.new_name.text().trim().to_string();
        if !name.is_empty() {
            worktreeing.new_name.set_text("");
            worktreeing.pane.borrow_mut().create_ref(&name, true);
        }
    });
    let selecting = view.clone();
    view.list.connect_row_selected(move |_, row| {
        let Some(index) = row.map(|row| row.index() as usize) else {
            return;
        };
        if selecting.pane.borrow().selected != Some(index) {
            selecting.pane.borrow_mut().select(index);
        }
    });
    let draining = view.clone();
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
        if draining.list.root().is_none() {
            return gtk4::glib::ControlFlow::Break;
        }
        let changed = draining.pane.borrow_mut().drain();
        if changed {
            draining.render();
        }
        gtk4::glib::ControlFlow::Continue
    });
    view.render();
    (view, layout, message, commit, pr, update)
}

pub fn present(parent: &adw::ApplicationWindow, target: Target) {
    let window = adw::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Changes")
        .default_width(980)
        .default_height(640)
        .build();
    let (view, layout, message, commit, pr, update) = build(target);
    window.set_content(Some(&layout));
    let committing = view.clone();
    commit.connect_clicked(move |_| {
        let text = message.text().trim().to_string();
        if !text.is_empty() {
            message.set_text("");
            committing.pane.borrow_mut().commit(&text);
        }
    });
    let updating = view.clone();
    update.connect_clicked(move |_| updating.pane.borrow_mut().update());
    pr.connect_clicked(move |_| view.pane.borrow_mut().open_pr());
    window.present();
}
