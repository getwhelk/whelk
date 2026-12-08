use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use gtk4::gio;
use gtk4::prelude::*;
use whelk_core::brain::BrainCall;
use whelk_core::event::{PermissionRequest, Role, SessionEvent, StopReason};
use whelk_core::projection::{
    CouncilView, Folder, Segment, TranscriptBoundary, TranscriptMessage, TranscriptPatch,
    TranscriptState,
};
use whelk_core::work_turn::{MessageFold, TurnPhase, WorkTurn};

use super::row_item::{kind, RowItem};
use super::{
    attach_message_menu, attachment_view, boundary_divider, brain_facts_view, failure_label,
    mention_badge, message_footer, message_text, message_time, next_generation, notice_label,
    permission_card, reasoning_view, role_label, seal_notice, seal_notice_panel, tool_call_row,
    turn_error_row, turn_indicator, unparent_menu, App, ProseView,
};
use crate::store::{Store, StoredEvent};

pub(super) struct LiveFold {
    conversation: String,
    folder: Folder,
    state: TranscriptState,
    revisions: Vec<u64>,
    last_seq: i64,
    stored: usize,
}

type DrawnSegment = (Segment, Option<gtk4::Widget>, Option<ProseView>);

#[derive(Default)]
struct DrawnEntry {
    widget: Option<gtk4::Box>,
    segments: Vec<DrawnSegment>,
}

#[derive(Clone, Default, PartialEq)]
struct EntryFold {
    fold: MessageFold,
    approval: Option<PermissionRequest>,
}

struct Ctx {
    app: Weak<App>,
    transcript: gtk4::Box,
    conversation: String,
    state: TranscriptState,
    folds: Vec<MessageFold>,
    brain_calls: Vec<BrainCall>,
    first_answer: Option<String>,
    active: Option<(usize, String, DrawnEntry)>,
}

pub(super) struct TranscriptList {
    transcript: gtk4::Box,
    scroll: gtk4::ScrolledWindow,
    empty: gtk4::Box,
    store: gio::ListStore,
    ctx: Rc<RefCell<Ctx>>,
    conversation: RefCell<Option<String>>,
    revisions: RefCell<Vec<u64>>,
    head_sig: RefCell<String>,
    footer_sig: RefCell<String>,
    blank: Cell<bool>,
}

fn parsed(rows: &[StoredEvent]) -> Option<Vec<(i64, SessionEvent)>> {
    rows.iter()
        .map(|row| {
            serde_json::from_str(&row.payload)
                .ok()
                .map(|event| (row.timestamp, event))
        })
        .collect()
}

fn take_patch(folder: &mut Folder, state: &mut TranscriptState, revisions: &mut Vec<u64>) {
    let patch: TranscriptPatch = folder.take_patch();
    let revision = next_generation();
    revisions.truncate(patch.keep_messages);
    if let Some(at) = patch
        .append
        .as_ref()
        .and_then(|append| revisions.get_mut(append.message))
    {
        *at = revision;
    }
    revisions.resize(patch.keep_messages + patch.state.messages.len(), revision);
    patch.apply_to(state);
}

fn fresh_fold(store: &Store, conversation: &str) -> Option<LiveFold> {
    let events = store.events(conversation).ok()?;
    let rows = parsed(&events)?;
    let mut live = LiveFold {
        conversation: conversation.to_string(),
        folder: Folder::new(),
        state: TranscriptState::default(),
        revisions: Vec::new(),
        last_seq: events.iter().map(|row| row.seq).max().unwrap_or(-1),
        stored: events.len(),
    };
    live.folder
        .apply_timed(rows.iter().map(|(at, event)| (Some(*at), event)));
    take_patch(&mut live.folder, &mut live.state, &mut live.revisions);
    Some(live)
}

fn advance(store: &Store, live: &mut LiveFold) -> Option<()> {
    let count = store.event_count(&live.conversation).ok()?;
    let fresh = store.events_after(&live.conversation, live.last_seq).ok()?;
    if live.stored + fresh.len() != count {
        return None;
    }
    let rows = parsed(&fresh)?;
    live.folder
        .apply_timed(rows.iter().map(|(at, event)| (Some(*at), event)));
    live.last_seq = fresh
        .iter()
        .map(|row| row.seq)
        .fold(live.last_seq, i64::max);
    live.stored = count;
    take_patch(&mut live.folder, &mut live.state, &mut live.revisions);
    Some(())
}

fn fold_live(app: &App, conversation: &str) -> bool {
    let store = app.store.borrow();
    let shown = super::panes::shown(app);
    let mut folds = app.live_folds.borrow_mut();
    folds.retain(|live| live.conversation == conversation || shown.contains(&live.conversation));
    let at = folds
        .iter()
        .position(|live| live.conversation == conversation);
    let advanced = at.is_some_and(|at| advance(&store, &mut folds[at]).is_some());
    if advanced {
        return true;
    }
    folds.retain(|live| live.conversation != conversation);
    let Some(fresh) = fresh_fold(&store, conversation) else {
        return false;
    };
    folds.push(fresh);
    true
}

pub(super) fn install(app: &Rc<App>, transcript: &gtk4::Box) {
    let store = gio::ListStore::new::<RowItem>();
    let selection = gtk4::NoSelection::new(Some(store.clone()));
    let factory = gtk4::SignalListItemFactory::new();
    let ctx = Rc::new(RefCell::new(Ctx {
        app: Rc::downgrade(app),
        transcript: transcript.clone(),
        conversation: String::new(),
        state: TranscriptState::default(),
        folds: Vec::new(),
        brain_calls: Vec::new(),
        first_answer: None,
        active: None,
    }));
    {
        let ctx = ctx.clone();
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let Some(row) = item.item().and_downcast::<RowItem>() else {
                return;
            };
            let ctx = ctx.borrow();
            let Some(app) = ctx.app.upgrade() else {
                return;
            };
            let widget = match row.kind() {
                kind::HEAD => build_head(&app, &ctx),
                kind::FOOTER => build_footer(&app, &ctx),
                _ => {
                    let index = row.index() as usize;
                    reused_active(&ctx, index)
                        .unwrap_or_else(|| build_message_row(&app, &ctx, index))
                }
            };
            item.set_child(Some(&widget));
        });
    }
    factory.connect_unbind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
            return;
        };
        if let Some(child) = item.child() {
            unparent_menu(&child);
        }
        item.set_child(gtk4::Widget::NONE);
    });

    let list = gtk4::ListView::new(Some(selection), Some(factory));
    list.add_css_class("whelk-transcript-rows");
    list.set_single_click_activate(false);
    list.set_vexpand(true);

    let scroll = gtk4::ScrolledWindow::new();
    scroll.set_child(Some(&list));
    scroll.set_vexpand(true);

    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(&scroll));
    overlay.set_vexpand(true);

    let empty = empty_notice();
    empty.set_halign(gtk4::Align::Center);
    empty.set_valign(gtk4::Align::Center);
    empty.set_visible(false);
    overlay.add_overlay(&empty);

    let to_bottom = gtk4::Button::from_icon_name("go-bottom-symbolic");
    to_bottom.add_css_class("whelk-scroll-bottom");
    to_bottom.set_halign(gtk4::Align::End);
    to_bottom.set_valign(gtk4::Align::End);
    to_bottom.set_tooltip_text(Some("Scroll to the latest message"));
    to_bottom.update_property(&[gtk4::accessible::Property::Label(
        "Scroll to the latest message",
    )]);
    to_bottom.set_visible(false);
    overlay.add_overlay(&to_bottom);

    {
        let scroll = scroll.clone();
        to_bottom.connect_clicked(move |_| scroll_to_bottom(&scroll));
    }
    {
        let adjustment = scroll.vadjustment();
        let button = to_bottom.clone();
        let update: Rc<dyn Fn(&gtk4::Adjustment)> = Rc::new(move |adjustment| {
            let distance = adjustment.upper() - (adjustment.value() + adjustment.page_size());
            button.set_visible(!whelk_core::transcript_rests_at_end(distance));
        });
        {
            let update = update.clone();
            adjustment.connect_value_changed(move |adjustment| update(adjustment));
        }
        adjustment.connect_notify_local(Some("upper"), move |adjustment, _| update(adjustment));
    }

    transcript.append(&overlay);
    transcript.set_vexpand(true);

    app.lists.borrow_mut().push(TranscriptList {
        transcript: transcript.clone(),
        scroll,
        empty,
        store,
        ctx,
        conversation: RefCell::new(None),
        revisions: RefCell::new(Vec::new()),
        head_sig: RefCell::new(String::new()),
        footer_sig: RefCell::new(String::new()),
        blank: Cell::new(true),
    });
}

fn empty_notice() -> gtk4::Box {
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    column.set_widget_name("whelk-empty-notice");
    column.append(&crate::tuck::figure(96));
    let title = gtk4::Label::new(Some("Nothing on the record yet."));
    title.add_css_class("whelk-prose");
    title.add_css_class("whelk-empty-title");
    title.set_halign(gtk4::Align::Center);
    column.append(&title);
    let hint = gtk4::Label::new(Some(
        "Start a chat and ask anything. Your record stays on this device.",
    ));
    hint.add_css_class("whelk-prose");
    hint.set_wrap(true);
    hint.set_justify(gtk4::Justification::Center);
    hint.set_halign(gtk4::Align::Center);
    hint.set_max_width_chars(36);
    column.append(&hint);
    column
}

pub(super) fn prune_lists(app: &App) {
    app.lists
        .borrow_mut()
        .retain(|list| list.transcript.parent().is_some());
}

fn reused_active(ctx: &Ctx, index: usize) -> Option<gtk4::Widget> {
    let (active, _, entry) = ctx.active.as_ref()?;
    if *active != index {
        return None;
    }
    entry.widget.as_ref().map(|row| row.clone().upcast())
}

pub(super) fn drawn_conversation(app: &App, transcript: &gtk4::Box) -> Option<String> {
    app.lists
        .borrow()
        .iter()
        .find(|list| &list.transcript == transcript)
        .and_then(|list| list.conversation.borrow().clone())
}

pub(super) fn is_blank(app: &App, transcript: &gtk4::Box) -> bool {
    app.lists
        .borrow()
        .iter()
        .find(|list| &list.transcript == transcript)
        .is_none_or(|list| list.blank.get())
}

fn clear_pinned(transcript: &gtk4::Box) {
    let mut child = transcript.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if widget.downcast_ref::<gtk4::Overlay>().is_some() {
            continue;
        }
        unparent_menu(&widget);
        transcript.remove(&widget);
    }
}

fn is_at_end(scroll: &gtk4::ScrolledWindow) -> bool {
    let adjustment = scroll.vadjustment();
    let distance = adjustment.upper() - (adjustment.value() + adjustment.page_size());
    whelk_core::transcript_rests_at_end(distance)
}

fn scroll_to_bottom(scroll: &gtk4::ScrolledWindow) {
    let scroll = scroll.clone();
    gtk4::glib::idle_add_local_once(move || {
        let adjustment = scroll.vadjustment();
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
    });
}

pub(super) fn render_transcript_rows(
    app: &Rc<App>,
    transcript: &gtk4::Box,
) -> Option<PermissionRequest> {
    let lists = app.lists.borrow();
    let list = lists.iter().find(|list| &list.transcript == transcript)?;
    let rested_at_end = is_at_end(&list.scroll);
    clear_pinned(transcript);

    let Some(id) = super::panes::conversation_in(app, transcript) else {
        list.store.remove_all();
        list.ctx.borrow_mut().active = None;
        *list.conversation.borrow_mut() = None;
        list.revisions.borrow_mut().clear();
        list.blank.set(true);
        list.empty.set_visible(true);
        return None;
    };
    let changed = list.conversation.borrow().as_deref() != Some(id.as_str());
    let following = whelk_core::transcript_scrolls_to_end(changed, rested_at_end);

    if !fold_live(app, &id) {
        list.store.remove_all();
        list.ctx.borrow_mut().active = None;
        *list.conversation.borrow_mut() = Some(id.clone());
        list.revisions.borrow_mut().clear();
        list.blank.set(true);
        list.empty.set_visible(false);
        let label = gtk4::Label::new(Some(
            "This chat could not be read, so nothing is shown rather than part of it. The record is unchanged.",
        ));
        label.add_css_class("whelk-failure");
        label.set_wrap(true);
        label.set_xalign(0.0);
        transcript.append(&label);
        return None;
    }

    let first_answer = app.setting(crate::tuck::FIRST_ANSWER_KEY).ok().flatten();
    let new_revisions;
    let head = head_signature(app, &id);
    let footer;
    let parked;
    let active_index;
    let fast_grown;
    {
        let folds_cell = app.live_folds.borrow();
        let live = folds_cell.iter().find(|live| live.conversation == id)?;
        let state = &live.state;
        new_revisions = live.revisions.clone();
        footer = footer_signature(app, &id, state);
        parked = state.pending_permission.clone();

        let agent_turn = state.turn_running();
        if app.note_agent_turn(&id, agent_turn) {
            let _ = transcript.activate_action("whelk.turn-state-changed", None);
        }

        active_index =
            (state.is_streaming() && !state.messages.is_empty()).then(|| state.messages.len() - 1);

        let can_grow = !changed
            && *list.revisions.borrow() != new_revisions
            && new_revisions.len() == list.revisions.borrow().len()
            && *list.head_sig.borrow() == head
            && *list.footer_sig.borrow() == footer
            && list.first_answer_matches(&first_answer)
            && active_index.is_some_and(|active| {
                only_changed_at(&list.revisions.borrow(), &new_revisions, active)
            });
        fast_grown = can_grow && try_grow(&list.ctx, state, active_index.unwrap());
    }

    if fast_grown {
        *list.revisions.borrow_mut() = new_revisions;
        list.empty.set_visible(false);
        if following {
            scroll_to_bottom(&list.scroll);
        }
        return parked;
    }

    rebuild(app, list, &id, first_answer, active_index);
    *list.conversation.borrow_mut() = Some(id);
    *list.revisions.borrow_mut() = new_revisions;
    *list.head_sig.borrow_mut() = head;
    *list.footer_sig.borrow_mut() = footer;
    list.empty.set_visible(list.blank.get());
    if following {
        scroll_to_bottom(&list.scroll);
    }
    parked
}

impl TranscriptList {
    fn first_answer_matches(&self, first_answer: &Option<String>) -> bool {
        self.ctx.borrow().first_answer == *first_answer
    }
}

fn only_changed_at(before: &[u64], after: &[u64], index: usize) -> bool {
    before
        .iter()
        .zip(after)
        .enumerate()
        .all(|(at, (old, new))| (at == index) == (old != new))
}

fn head_signature(app: &Rc<App>, conversation: &str) -> String {
    format!(
        "{}|{}",
        seal_notice(app, conversation).unwrap_or_default(),
        app.arming.borrow().contains(conversation),
    )
}

fn footer_signature(app: &Rc<App>, conversation: &str, state: &TranscriptState) -> String {
    format!(
        "{:?}|{}|{}|{:?}|{:?}|{}",
        state.phase,
        state.is_streaming(),
        state.turn_error.is_some(),
        state.pending_permission.as_ref().map(|it| &it.request_id),
        state.queued_prompts,
        app.follow_up_sends.borrow().contains(conversation),
    )
}

fn try_grow(ctx: &Rc<RefCell<Ctx>>, state: &TranscriptState, index: usize) -> bool {
    let mut ctx = ctx.borrow_mut();
    let Some((active, id, entry)) = ctx.active.as_mut() else {
        return false;
    };
    if *active != index {
        return false;
    }
    let Some(message) = state.messages.get(index) else {
        return false;
    };
    if *id != message.id.0 {
        return false;
    }
    grow_active(entry, message)
}

fn grow_active(entry: &mut DrawnEntry, message: &TranscriptMessage) -> bool {
    if message.segments.len() != entry.segments.len() {
        return false;
    }
    for (index, segment) in message.segments.iter().enumerate() {
        let (old, _, prose) = &mut entry.segments[index];
        if *old == *segment {
            continue;
        }
        match (segment, prose.as_mut()) {
            (Segment::Text(text), Some(view)) => {
                view.show(text.trim());
                *old = segment.clone();
            }
            _ => return false,
        }
    }
    true
}

fn rebuild(
    app: &Rc<App>,
    list: &TranscriptList,
    conversation: &str,
    first_answer: Option<String>,
    active_index: Option<usize>,
) {
    let state = {
        let folds = app.live_folds.borrow();
        let Some(live) = folds.iter().find(|live| live.conversation == conversation) else {
            return;
        };
        live.state.clone()
    };
    let brain_calls = whelk_core::brain::calls_in(&state.messages);
    let folds = whelk_core::work_turn::work_turns(&state);
    let count = state.messages.len();

    let head_present = head_has_content(app, conversation, &state);
    let active = active_index.and_then(|index| {
        let message = state.messages.get(index)?;
        let entry = message_entry_for(
            app,
            &list.transcript,
            conversation,
            &brain_calls,
            &state,
            &folds,
            first_answer.as_deref(),
            index,
            message,
        );
        Some((index, message.id.0.clone(), entry))
    });

    list.blank.set(count == 0 && !head_present);

    {
        let mut ctx = list.ctx.borrow_mut();
        ctx.conversation = conversation.to_string();
        ctx.state = state;
        ctx.folds = folds;
        ctx.brain_calls = brain_calls;
        ctx.first_answer = first_answer;
        ctx.active = active;
    }

    let generation = next_generation();
    let mut items: Vec<RowItem> = Vec::with_capacity(count + 2);
    items.push(RowItem::new(kind::HEAD, 0, generation));
    for index in 0..count {
        items.push(RowItem::new(kind::MESSAGE, index as u32, generation));
    }
    items.push(RowItem::new(kind::FOOTER, 0, generation));
    list.store.splice(0, list.store.n_items(), &items);
}

fn head_has_content(app: &Rc<App>, conversation: &str, state: &TranscriptState) -> bool {
    (seal_notice(app, conversation).is_some()
        && whelk_core::conversation_banner::conversation_banner(true, state.turn_error.is_some())
            == whelk_core::conversation_banner::ConversationBanner::BrokenSeal)
        || app.arming.borrow().contains(conversation)
        || state
            .boundaries
            .iter()
            .any(|boundary| boundary.after_message_count == 0)
}

fn build_head(app: &Rc<App>, ctx: &Ctx) -> gtk4::Widget {
    let holder = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    holder.set_widget_name("whelk-head");
    let id = &ctx.conversation;
    if let Some(sentence) = seal_notice(app, id) {
        if whelk_core::conversation_banner::conversation_banner(
            true,
            ctx.state.turn_error.is_some(),
        ) == whelk_core::conversation_banner::ConversationBanner::BrokenSeal
        {
            holder.append(&seal_notice_panel(app, &ctx.transcript, id, &sentence));
        }
    }
    if app.arming.borrow().contains(id) {
        holder.append(&notice_label("Adding a workspace\u{2026}"));
    }
    for boundary in &ctx.state.boundaries {
        if boundary.after_message_count == 0 {
            holder.append(&boundary_divider(boundary));
        }
    }
    holder.upcast()
}

fn build_footer(app: &Rc<App>, ctx: &Ctx) -> gtk4::Widget {
    let holder = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    holder.set_widget_name("whelk-foot");
    let id = &ctx.conversation;
    let state = &ctx.state;
    if let Some(indicator) = turn_indicator(&state.phase) {
        holder.append(&indicator);
    }
    if state.is_streaming() {
        holder.append(&streaming_caret());
        if let Some(label) = state
            .messages
            .iter()
            .rev()
            .find(|message| message.role == Role::Assistant && message.is_streaming())
            .and_then(|message| whelk_core::work_turn::progress_label(message, super::now_ms()))
        {
            let progress = gtk4::Label::new(Some(&label));
            progress.add_css_class("whelk-mono");
            progress.add_css_class("whelk-meta");
            progress.set_xalign(0.0);
            holder.append(&progress);
        }
    }
    for row in super::follow_ups::rows(app, &ctx.transcript, id, state) {
        holder.append(&row);
    }
    if state.turn_error.is_none() && !state.is_streaming() {
        if let Some(row) = super::move_offer::row(app, id) {
            holder.append(&row);
        }
    }
    if let Some(error) = &state.turn_error {
        let armed = state
            .boundaries
            .last()
            .is_some_and(|boundary| boundary.armed);
        holder.append(&turn_error_row(app, &ctx.transcript, error, armed));
    } else if state.pending_permission.is_none()
        && !state.turn_running()
        && state
            .messages
            .iter()
            .rfind(|message| message.role == Role::Assistant)
            .is_some_and(|message| message.stop_reason == Some(StopReason::Cancelled))
    {
        let armed = state
            .boundaries
            .last()
            .is_some_and(|boundary| boundary.armed);
        holder.append(&super::cancelled_turn_row(app, &ctx.transcript, armed));
    }
    let held = whelk_core::work_turn::work_turns(state).iter().any(|fold| {
        fold.turn
            .is_some_and(|turn| turn.phase == TurnPhase::AwaitingApproval)
    });
    if let Some(request) = state.pending_permission.as_ref().filter(|_| !held) {
        holder.append(&permission_card(app, id, request));
    }
    holder.upcast()
}

pub(crate) fn render_watched(app: &Rc<App>, holder: &gtk4::Box, state: &TranscriptState) {
    while let Some(child) = holder.first_child() {
        unparent_menu(&child);
        holder.remove(&child);
    }
    let ctx = Ctx {
        app: Rc::downgrade(app),
        transcript: holder.clone(),
        conversation: String::new(),
        state: state.clone(),
        folds: whelk_core::work_turn::work_turns(state),
        brain_calls: whelk_core::brain::calls_in(&state.messages),
        first_answer: None,
        active: None,
    };
    for index in 0..state.messages.len() {
        holder.append(&build_message_row(app, &ctx, index));
    }
}

fn build_message_row(app: &Rc<App>, ctx: &Ctx, index: usize) -> gtk4::Widget {
    let Some(message) = ctx.state.messages.get(index) else {
        return empty_row();
    };
    let owned_by_council = ctx.state.councils.iter().any(|council| {
        council
            .opinions
            .iter()
            .any(|column| column.message_id == message.id)
            || council.synthesis.as_ref() == Some(&message.id)
    });
    if let Some(council) = ctx.state.councils.iter().find(|council| {
        council.opinions.first().map(|column| &column.message_id) == Some(&message.id)
            || (council.opinions.is_empty() && council.synthesis.as_ref() == Some(&message.id))
    }) {
        return build_council_row(ctx, council);
    }
    if owned_by_council {
        return empty_row();
    }
    let entry = message_entry_for(
        app,
        &ctx.transcript,
        &ctx.conversation,
        &ctx.brain_calls,
        &ctx.state,
        &ctx.folds,
        ctx.first_answer.as_deref(),
        index,
        message,
    );
    entry
        .widget
        .map(|row| row.upcast())
        .unwrap_or_else(empty_row)
}

/// The council render (WHK-608): the seats side by side, each opinion in its
/// own column with its exposure badge, then the peer rankings, then the
/// chairman synthesis. A failed seat shows its per-column error in place of an
/// answer.
fn build_council_row(ctx: &Ctx, council: &CouncilView) -> gtk4::Widget {
    let holder = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    holder.set_widget_name("whelk-council");

    let heading = gtk4::Label::new(Some("COUNCIL"));
    heading.add_css_class("whelk-mono");
    heading.add_css_class("whelk-meta");
    heading.set_xalign(0.0);
    holder.append(&heading);

    let columns = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
    for column in &council.opinions {
        let seat = council
            .seats
            .iter()
            .find(|seat| seat.server == column.server);
        let message = ctx
            .state
            .messages
            .iter()
            .find(|message| message.id == column.message_id);
        columns.append(&council_column(&column.server, seat, message));
    }
    let scroller = gtk4::ScrolledWindow::new();
    scroller.set_policy(gtk4::PolicyType::Automatic, gtk4::PolicyType::Never);
    scroller.set_child(Some(&columns));
    holder.append(&scroller);

    if !council.rankings.is_empty() {
        holder.append(&council_rankings(council));
    }

    if let Some(synthesis_id) = &council.synthesis {
        if let Some(message) = ctx
            .state
            .messages
            .iter()
            .find(|message| &message.id == synthesis_id)
        {
            holder.append(&council_synthesis(council.chairman.as_deref(), message));
        }
    }

    holder.upcast()
}

fn council_column(
    server: &str,
    seat: Option<&whelk_core::event::CouncilSeat>,
    message: Option<&TranscriptMessage>,
) -> gtk4::Widget {
    let exposure = seat.and_then(|seat| seat.exposure.as_deref());
    let is_cloud = exposure.map(str::to_ascii_lowercase).as_deref() == Some("cloud");
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    card.add_css_class("whelk-council-column");
    if is_cloud {
        card.add_css_class("whelk-council-cloud");
    }

    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let name = gtk4::Label::new(Some(server));
    name.add_css_class("whelk-mono");
    name.set_xalign(0.0);
    name.set_hexpand(true);
    header.append(&name);
    let badge = gtk4::Label::new(Some(&exposure.unwrap_or("").to_uppercase()));
    badge.add_css_class("whelk-mono");
    badge.add_css_class("whelk-meta");
    if is_cloud {
        badge.add_css_class("whelk-work");
    }
    header.append(&badge);
    card.append(&header);

    if let Some(model) = seat.map(|seat| seat.model.as_str()) {
        let model_label = gtk4::Label::new(Some(model));
        model_label.add_css_class("whelk-mono");
        model_label.add_css_class("whelk-meta");
        model_label.set_xalign(0.0);
        card.append(&model_label);
    }

    let answer = council_answer(message);
    let body = gtk4::Label::new(Some(&answer));
    body.add_css_class("whelk-prose");
    body.set_wrap(true);
    body.set_xalign(0.0);
    body.set_selectable(true);
    card.append(&body);

    card.upcast()
}

fn council_answer(message: Option<&TranscriptMessage>) -> String {
    match message {
        Some(message) if !message.text().is_empty() => message.text(),
        Some(message) => message
            .error
            .as_ref()
            .map(|error| error.display_message())
            .unwrap_or_else(|| "Waiting for an answer.".to_string()),
        None => "Waiting for an answer.".to_string(),
    }
}

fn council_rankings(council: &CouncilView) -> gtk4::Widget {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    card.add_css_class("whelk-council-column");
    let heading = gtk4::Label::new(Some("PEER REVIEW"));
    heading.add_css_class("whelk-mono");
    heading.add_css_class("whelk-meta");
    heading.set_xalign(0.0);
    card.append(&heading);
    for ranking in &council.rankings {
        let row = gtk4::Label::new(Some(&format!(
            "{}  {}",
            ranking.ranker,
            ranking.ranked.join(" > ")
        )));
        row.add_css_class("whelk-mono");
        row.set_xalign(0.0);
        row.set_wrap(true);
        card.append(&row);
    }
    card.upcast()
}

fn council_synthesis(server: Option<&str>, message: &TranscriptMessage) -> gtk4::Widget {
    let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
    card.add_css_class("whelk-council-synthesis");
    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let heading = gtk4::Label::new(Some("SYNTHESIS"));
    heading.add_css_class("whelk-mono");
    heading.add_css_class("whelk-meta");
    header.append(&heading);
    if let Some(server) = server {
        let who = gtk4::Label::new(Some(server));
        who.add_css_class("whelk-mono");
        who.add_css_class("whelk-meta");
        header.append(&who);
    }
    card.append(&header);
    let body = gtk4::Label::new(Some(&council_answer(Some(message))));
    body.add_css_class("whelk-prose");
    body.set_wrap(true);
    body.set_xalign(0.0);
    body.set_selectable(true);
    card.append(&body);
    card.upcast()
}

fn streaming_caret() -> gtk4::Box {
    let caret = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    caret.add_css_class("whelk-caret");
    caret.set_halign(gtk4::Align::Start);
    caret.set_valign(gtk4::Align::Center);
    let weak = caret.downgrade();
    let on = std::cell::Cell::new(true);
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
        let Some(caret) = weak.upgrade() else {
            return gtk4::glib::ControlFlow::Break;
        };
        on.set(!on.get());
        caret.set_opacity(if on.get() { 1.0 } else { 0.0 });
        gtk4::glib::ControlFlow::Continue
    });
    caret
}

fn empty_row() -> gtk4::Widget {
    let holder = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    holder.set_widget_name("whelk-empty");
    holder.upcast()
}

#[allow(clippy::too_many_arguments)]
fn message_entry_for(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation: &str,
    brain_calls: &[BrainCall],
    state: &TranscriptState,
    folds: &[MessageFold],
    first_answer: Option<&str>,
    index: usize,
    message: &TranscriptMessage,
) -> DrawnEntry {
    let first = first_answer == Some(message.id.0.as_str());
    let fold = entry_fold(state, folds, index);
    let boundaries: Vec<TranscriptBoundary> = state
        .boundaries
        .iter()
        .filter(|boundary| boundary.after_message_count as usize == index + 1)
        .cloned()
        .collect();
    message_entry(
        app,
        transcript,
        conversation,
        brain_calls,
        message,
        first,
        fold,
        state,
        &boundaries,
    )
}

#[allow(clippy::too_many_arguments)]
fn message_entry(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation: &str,
    brain_calls: &[BrainCall],
    message: &TranscriptMessage,
    first_answer: bool,
    fold: EntryFold,
    state: &TranscriptState,
    boundaries: &[TranscriptBoundary],
) -> DrawnEntry {
    let text = message_text(message);
    let attached = app
        .store
        .borrow()
        .attachments_for(conversation, &message.id.0)
        .unwrap_or_default();
    let mut entry = DrawnEntry::default();
    if text.trim().is_empty()
        && message.error.is_none()
        && attached.is_empty()
        && message.segments.is_empty()
    {
        return entry;
    }

    let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    row.set_widget_name("whelk-msg");
    let heading = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let who = gtk4::Label::new(Some(
        &if conversation.is_empty() && message.role == Role::User {
            "OWNER".to_string()
        } else {
            role_label(message.role)
        },
    ));
    who.add_css_class("whelk-label");
    who.set_xalign(0.0);
    heading.append(&who);
    if let Some(when) = message.started_at_ms {
        heading.append(&message_time(when));
    }
    row.append(&heading);
    if let Some(turn) = &fold.fold.turn {
        if let Some(request) = &fold.approval {
            row.append(&permission_card(app, conversation, request));
        }
        row.append(&turn_summary(turn, state));
    }
    let turn_messages = match &fold.fold.turn {
        Some(turn) => {
            let last = (turn.last_message as usize + 1).min(state.messages.len());
            &state.messages[(turn.first_message as usize).min(last)..last]
        }
        None if !fold.fold.folded => std::slice::from_ref(message),
        None => &[],
    };
    for call in whelk_core::doc_artifact::calls_in(turn_messages) {
        row.append(&crate::document_view::card(app, conversation, &call));
    }

    for segment in &message.segments {
        let (widget, prose) = drawn_segment(app, transcript, segment);
        if let Some(widget) = &widget {
            row.append(widget);
        }
        entry.segments.push((segment.clone(), widget, prose));
    }

    if !brain_calls.is_empty() {
        let cited = whelk_core::brain::brain_citations(text.clone(), brain_calls.to_vec());
        if !cited.is_empty() {
            row.append(&brain_facts_view(&cited, &[], true, false, None));
        }
    }
    for attachment in &attached {
        row.append(&attachment_view(attachment));
    }
    if let Some(error) = &message.error {
        row.append(&failure_label(error));
    }
    for snapshot in &message.mentions {
        row.append(&mention_badge(snapshot));
    }
    if message.role == Role::Assistant && (!fold.fold.folded || fold.fold.ends_turn) {
        if let Some(footer) = message_footer(app, transcript, message) {
            row.append(&footer);
        }
    }
    if first_answer {
        row.append(&crate::tuck::empty_state(
            96,
            crate::tuck::FIRST_ANSWER_SENTENCE,
        ));
    }
    for boundary in boundaries {
        row.append(&boundary_divider(boundary));
    }
    crate::drag_and_drop::drag_text_out(&row, &text);
    attach_message_menu(app, transcript, &row, conversation, &message.id, &text);
    entry.widget = Some(row);
    entry
}

fn entry_fold(state: &TranscriptState, folds: &[MessageFold], index: usize) -> EntryFold {
    let fold = folds[index].clone();
    EntryFold {
        approval: state.pending_permission.clone().filter(|_| {
            fold.turn
                .is_some_and(|turn| turn.phase == TurnPhase::AwaitingApproval)
        }),
        fold,
    }
}

fn turn_summary(turn: &WorkTurn, state: &TranscriptState) -> gtk4::Box {
    let status = match turn.phase {
        TurnPhase::Working => "Working\u{2026}".to_string(),
        TurnPhase::RunningTool => turn
            .live_tool
            .and_then(|step| {
                match state.messages[step.message as usize]
                    .segments
                    .get(step.step as usize)
                {
                    Some(Segment::ToolCall(call)) => Some(format!("{} running", call.name)),
                    _ => None,
                }
            })
            .unwrap_or_else(|| "Running a tool".to_string()),
        TurnPhase::AwaitingApproval => "Waiting for you".to_string(),
        TurnPhase::Done => "Done".to_string(),
        TurnPhase::Stopped => "Stopped".to_string(),
    };
    let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    line.add_css_class("whelk-turn-summary");
    let label = gtk4::Label::new(Some(&status));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    line.append(&label);
    let mut counts = format!("tools: {}", turn.tools);
    if turn.failed > 0 {
        counts.push_str(&format!(" \u{b7} failed: {}", turn.failed));
    }
    let meta = gtk4::Label::new(Some(&counts.to_uppercase()));
    meta.add_css_class("whelk-mono");
    meta.add_css_class("whelk-meta");
    line.append(&meta);
    line
}

fn drawn_segment(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    segment: &Segment,
) -> (Option<gtk4::Widget>, Option<ProseView>) {
    match segment {
        Segment::Text(text) if !text.trim().is_empty() => {
            let view = ProseView::new(text.trim());
            (Some(view.widget()), Some(view))
        }
        Segment::Text(_) => (None, None),
        Segment::ToolCall(call) => (Some(tool_call_row(app, transcript, call).upcast()), None),
        Segment::Reasoning(thought) if !thought.trim().is_empty() => {
            (Some(reasoning_view(thought).upcast()), None)
        }
        _ => (None, None),
    }
}

#[cfg(test)]
mod tests {
    use super::super::{
        notices_in, present_notice_action_in, present_notice_in, render_transcript, NoticeAction,
    };
    use super::*;
    use crate::store::Conversation;

    const ID: &str = "c-rows";

    fn store_path(name: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory =
            std::env::temp_dir().join(format!("whelk-linux-rows-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("temp dir");
        let path = directory.join(format!("{name}-{unique}.sqlite"));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn row(json: String) -> (String, String) {
        let value: serde_json::Value = serde_json::from_str(&json).expect("json");
        let kind = value["type"].as_str().expect("type").to_string();
        (kind, json)
    }

    fn message(id: &str, role: &str, text: &str) -> Vec<(String, String)> {
        vec![
            row(format!(
                r#"{{"type":"message_start","message_id":"{id}","role":"{role}"}}"#
            )),
            row(format!(
                r#"{{"type":"message_delta","message_id":"{id}","channel":"text","text":"{text}"}}"#
            )),
            row(format!(
                r#"{{"type":"message_end","message_id":"{id}","stop_reason":"natural"}}"#
            )),
        ]
    }

    fn delta(id: &str, text: &str) -> (String, String) {
        row(format!(
            r#"{{"type":"message_delta","message_id":"{id}","channel":"text","text":"{text}"}}"#
        ))
    }

    fn seeded(name: &str) -> (Store, std::path::PathBuf) {
        let path = store_path(name);
        let mut store = Store::open(&path, "test-key").expect("opens");
        store
            .create_conversation(&Conversation {
                id: ID.to_string(),
                title: "Rows".to_string(),
                created_at: 1,
                updated_at: 1,
                pinned: false,
                server_id: None,
                model_id: None,
                system_prompt: None,
                reasoning_effort: None,
                preset_connector_ids: Vec::new(),
            })
            .expect("writes");
        let mut rows = message("m0", "user", "Hello");
        rows.extend(message("m1", "assistant", "Hi"));
        rows.push(row(
            r#"{"type":"message_start","message_id":"live","role":"assistant"}"#.to_string(),
        ));
        rows.push(delta("live", "One"));
        store.append_batch(ID, 10, &rows).expect("appends");
        (store, path)
    }

    #[test]
    fn a_streamed_delta_changes_only_the_open_message() {
        let (mut store, _) = seeded("delta");
        let mut live = fresh_fold(&store, ID).expect("folds");
        let before = live.revisions.clone();
        assert_eq!(before.len(), 3);

        store
            .append_batch(ID, 11, &[delta("live", " two")])
            .expect("appends");
        advance(&store, &mut live).expect("advances");

        assert_eq!(live.revisions[..2], before[..2]);
        assert_ne!(live.revisions[2], before[2]);
        assert_eq!(message_text(&live.state.messages[2]), "One two");
        assert_eq!(live.state, fresh_fold(&store, ID).expect("folds").state);
    }

    #[test]
    fn a_new_message_adds_a_revision_and_keeps_the_rest() {
        let (mut store, _) = seeded("append");
        let mut live = fresh_fold(&store, ID).expect("folds");
        let before = live.revisions.clone();

        store
            .append_batch(ID, 12, &message("m3", "user", "Next"))
            .expect("appends");
        advance(&store, &mut live).expect("advances");

        assert_eq!(live.revisions.len(), 4);
        assert_eq!(live.revisions[..3], before[..]);
        assert_eq!(live.state, fresh_fold(&store, ID).expect("folds").state);
    }

    #[test]
    fn a_row_the_fold_did_not_count_starts_the_fold_again() {
        let (store, _) = seeded("count");
        let mut live = fresh_fold(&store, ID).expect("folds");
        live.stored -= 1;
        assert!(advance(&store, &mut live).is_none());
    }

    #[test]
    fn only_changed_at_matches_a_single_tail_delta() {
        assert!(only_changed_at(&[1, 2, 3], &[1, 2, 9], 2));
        assert!(!only_changed_at(&[1, 2, 3], &[1, 7, 9], 2));
        assert!(!only_changed_at(&[1, 2, 3], &[1, 2, 3], 2));
    }

    fn children(container: &gtk4::Widget) -> Vec<gtk4::Widget> {
        let mut found = Vec::new();
        let mut child = container.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            found.push(widget);
        }
        found
    }

    fn named_within(widget: &gtk4::Widget, name: &str, found: &mut Vec<gtk4::Widget>) {
        if widget.widget_name() == name {
            found.push(widget.clone());
            return;
        }
        for child in children(widget) {
            named_within(&child, name, found);
        }
    }

    fn message_rows(transcript: &gtk4::Box) -> Vec<gtk4::Widget> {
        let mut found = Vec::new();
        named_within(transcript.upcast_ref(), "whelk-msg", &mut found);
        found
    }

    fn labels_in(widget: &gtk4::Widget) -> Vec<String> {
        let mut found = Vec::new();
        if let Some(label) = widget.downcast_ref::<gtk4::Label>() {
            found.push(label.text().to_string());
        }
        for child in children(widget) {
            found.extend(labels_in(&child));
        }
        found
    }

    fn button_in(widget: &gtk4::Widget, label: &str) -> Option<gtk4::Button> {
        if let Some(button) = widget.downcast_ref::<gtk4::Button>() {
            if button.label().as_deref() == Some(label) {
                return Some(button.clone());
            }
        }
        children(widget)
            .iter()
            .find_map(|child| button_in(child, label))
    }

    #[test]
    #[ignore = "needs a display on the main GTK thread: xvfb-run cargo test window::rows -- --ignored --test-threads=1"]
    fn the_waiting_section_answers_in_place() {
        if gtk4::init().is_err() {
            return;
        }
        let (mut store, path) = seeded("waiting");
        store
            .append_batch(
                ID,
                14,
                &[row(r#"{"type":"permission_request","request_id":"p1","title":"Run cargo test?","options":[{"id":"once","label":"Allow once","kind":"allow"}]}"#.to_string())],
            )
            .expect("appends");
        let app = App::new(store, path, "test-key".to_string());
        let sidebar = gtk4::ListBox::new();

        super::super::waiting_section(&app, &sidebar);
        let rows = children(sidebar.upcast_ref());
        assert_eq!(rows.len(), 2, "a heading and one waiting row");
        let texts = labels_in(&rows[1]);
        assert!(texts.contains(&"Rows".to_string()), "{texts:?}");
        assert!(texts.contains(&"Run cargo test?".to_string()), "{texts:?}");

        let card = unsafe { rows[1].data::<gtk4::Popover>("whelk-waiting-card") }
            .map(|popover| unsafe { popover.as_ref().clone() })
            .and_then(|popover| popover.child())
            .expect("the row carries its card");
        button_in(&card, "Allow once")
            .expect("the request's own option")
            .emit_clicked();
        assert!(
            labels_in(&card)
                .iter()
                .any(|text| text.contains("not attached to its session")),
            "the answer goes through the chat's own path"
        );
        super::super::clear_rows(&sidebar);
    }

    fn label_named(widget: &gtk4::Widget, text: &str) -> Option<gtk4::Widget> {
        if widget
            .downcast_ref::<gtk4::Label>()
            .is_some_and(|label| label.text() == text)
        {
            return Some(widget.clone());
        }
        children(widget)
            .iter()
            .find_map(|child| label_named(child, text))
    }

    fn mounted(app: &Rc<App>) -> (gtk4::Window, gtk4::Box) {
        let transcript = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        install(app, &transcript);
        let window = gtk4::Window::new();
        window.set_default_size(900, 700);
        window.set_child(Some(&transcript));
        window.present();
        settle();
        (window, transcript)
    }

    fn settle() {
        let context = gtk4::glib::MainContext::default();
        for _ in 0..10_000 {
            if !context.iteration(false) {
                return;
            }
        }
    }

    #[test]
    #[ignore = "needs a display on the main GTK thread: xvfb-run cargo test window::rows -- --ignored --test-threads=1"]
    fn a_streamed_delta_keeps_the_closed_blocks_of_the_open_message() {
        if gtk4::init().is_err() {
            return;
        }
        let (store, path) = seeded("prose");
        let app = App::new(store, path, "test-key".to_string());
        *app.selected.borrow_mut() = Some(ID.to_string());
        let (_window, transcript) = mounted(&app);
        let streamed = |text: &str| {
            app.store
                .borrow_mut()
                .append_batch(ID, 13, &[delta("live", text)])
                .expect("appends");
            render_transcript(&app, &transcript);
            settle();
            label_named(&message_rows(&transcript)[2], "One").expect("the closed paragraph")
        };

        let first = streamed("\\n\\nTwo");
        let second = streamed(" more\\n\\nThree");

        assert_eq!(first, second);
        assert!(label_named(&message_rows(&transcript)[2], "Two more").is_some());
    }

    #[test]
    #[ignore = "needs a display on the main GTK thread: xvfb-run cargo test window::rows -- --ignored --test-threads=1"]
    fn a_wake_grows_the_open_row_in_place_and_keeps_the_notices() {
        if gtk4::init().is_err() {
            return;
        }
        let (store, path) = seeded("gtk");
        let app = App::new(store, path, "test-key".to_string());
        *app.selected.borrow_mut() = Some(ID.to_string());
        let (_window, transcript) = mounted(&app);

        render_transcript(&app, &transcript);
        settle();
        let first = message_rows(&transcript);
        assert_eq!(first.len(), 3);
        present_notice_in(&transcript, "The server is busy.");

        app.store
            .borrow_mut()
            .append_batch(ID, 13, &[delta("live", " more")])
            .expect("appends");
        render_transcript(&app, &transcript);
        settle();
        let second = message_rows(&transcript);

        assert_eq!(second.len(), 3);
        assert_eq!(second, first, "the streamed row grows in place");
        assert!(label_named(&second[2], "One more").is_some());
        assert_eq!(
            notices_in(&transcript),
            vec![("The server is busy.".to_string(), false, None)]
        );
        let last = transcript.last_child().and_downcast::<gtk4::Label>();
        assert_eq!(
            last.map(|label| label.text().to_string()),
            Some("The server is busy.".to_string())
        );
    }

    #[test]
    #[ignore = "needs a display on the main GTK thread: xvfb-run cargo test window::rows -- --ignored --test-threads=1"]
    fn an_action_notice_keeps_its_action_across_a_redraw() {
        if gtk4::init().is_err() {
            return;
        }
        let (store, path) = seeded("gtk");
        let app = App::new(store, path, "test-key".to_string());
        *app.selected.borrow_mut() = Some(ID.to_string());
        let (_window, transcript) = mounted(&app);

        render_transcript(&app, &transcript);
        settle();
        present_notice_action_in(
            &transcript,
            "No server yet. Add one, or paste a pairing code.",
            NoticeAction::AddServer,
            &app,
        );

        app.store
            .borrow_mut()
            .append_batch(ID, 13, &[delta("live", " more")])
            .expect("appends");
        render_transcript(&app, &transcript);
        settle();

        assert_eq!(
            notices_in(&transcript),
            vec![(
                "No server yet. Add one, or paste a pairing code.".to_string(),
                false,
                Some(NoticeAction::AddServer),
            )],
            "the redraw keeps the notice and its action"
        );
    }

    fn widget_named(transcript: &gtk4::Box, name: &str) -> Option<gtk4::Widget> {
        let mut found = Vec::new();
        named_within(transcript.upcast_ref(), name, &mut found);
        found.into_iter().next()
    }

    #[test]
    #[ignore = "needs a display on the main GTK thread: xvfb-run cargo test window::rows -- --ignored --test-threads=1"]
    fn the_first_use_notice_hides_once_the_transcript_has_a_message() {
        if gtk4::init().is_err() {
            return;
        }
        let (store, path) = seeded("empty-notice");
        let app = App::new(store, path, "test-key".to_string());
        let (_window, transcript) = mounted(&app);

        render_transcript(&app, &transcript);
        settle();
        let notice = widget_named(&transcript, "whelk-empty-notice").expect("the first-use notice");
        assert!(notice.is_visible(), "it shows when no chat is selected");

        *app.selected.borrow_mut() = Some(ID.to_string());
        render_transcript(&app, &transcript);
        settle();
        assert!(!notice.is_visible(), "it hides once the chat has messages");
        assert_eq!(message_rows(&transcript).len(), 3);
    }
}
