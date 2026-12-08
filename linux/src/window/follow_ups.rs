use std::rc::Rc;

use gtk4::prelude::*;
use whelk_core::event::{QueueOutcome, QueueReason};
use whelk_core::outbox::{
    follow_up_route, next_follow_up, outbox_entries, FollowUpRoute, OutboxState,
};
use whelk_core::projection::TranscriptState;
use whelk_record::follow_up::status;

use super::{
    begin_chat_turn, folded_state, history_from, now_ms, render_transcript, stream_chat_turn, App,
    BeginTurn,
};

type Session = (String, Option<String>, Option<String>, String);

fn session(app: &App, conversation_id: &str) -> Option<Session> {
    app.armed.borrow().get(conversation_id).map(|armed| {
        (
            armed.base_url.clone(),
            armed.token.clone(),
            armed.member.clone(),
            armed.session_id.clone(),
        )
    })
}

pub(super) fn queues(app: &App, conversation_id: &str, state: &TranscriptState) -> bool {
    let running = app.turn_is_running(conversation_id) || state.turn_running();
    let waiting = state
        .queued_prompts
        .iter()
        .any(|it| it.reason == QueueReason::FollowUp);
    follow_up_route(running, waiting, false) == FollowUpRoute::Queue
}

pub(super) fn queue(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    text: String,
    files: &[whelk_record::attachment::Attachment],
) {
    let queued = app
        .store
        .borrow_mut()
        .queue_follow_up(conversation_id, text, files, now_ms());
    if let Err(error) = queued {
        super::present_failure_in(transcript, &format!("That message was not queued: {error}"));
    }
    render_transcript(app, transcript);
    drain(app, transcript);
}

pub(super) fn drain(app: &Rc<App>, transcript: &gtk4::Box) {
    let Some(conversation_id) = super::panes::conversation_in(app, transcript) else {
        return;
    };
    let state = folded_state(app, &conversation_id);
    let armed = session(app, &conversation_id);
    let idle = !app.turn_is_running(&conversation_id) && state.phase.is_idle();
    let sending = app.follow_up_sends.borrow().contains(&conversation_id);
    let entries = outbox_entries(&state.queued_prompts);
    let Some(next) = next_follow_up(entries, armed.is_some(), idle, sending) else {
        return;
    };
    match armed {
        Some(armed) => post(app, transcript, conversation_id, next, &state, armed),
        None => deliver(app, transcript, conversation_id, next),
    }
}

fn deliver(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: String, queue_id: String) {
    let text = folded_state(app, &conversation_id)
        .queued_prompts
        .into_iter()
        .find(|it| it.id.0 == queue_id)
        .map(|it| it.text)
        .unwrap_or_default();
    let task = super::turn_task(app, &conversation_id, &text);
    let start = match begin_chat_turn(app, transcript, &conversation_id, task) {
        BeginTurn::Start(start) => start,
        _ => return,
    };
    let snapshots = super::resolve_mentions(app, &conversation_id, &text);
    let mut store = app.store.borrow_mut();
    let asked = store.mention_follow_up(&conversation_id, &queue_id, &text, snapshots, now_ms());
    let _ = store.deliver_follow_up(&conversation_id, &queue_id, now_ms());
    drop(store);
    render_transcript(app, transcript);
    let mut history = history_from(&folded_state(app, &conversation_id).messages);
    if let Some(last) = history.last_mut() {
        last.1 = asked;
    }
    stream_chat_turn(app, transcript, conversation_id, start, history, None);
}

fn post(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: String,
    queue_id: String,
    state: &TranscriptState,
    (base, token, member, session): Session,
) {
    let Some(text) = state
        .queued_prompts
        .iter()
        .find(|it| it.id.0 == queue_id)
        .map(|it| it.text.clone())
    else {
        return;
    };
    app.follow_up_sends
        .borrow_mut()
        .insert(conversation_id.clone());
    render_transcript(app, transcript);
    let images = app.store.borrow().image_urls(&conversation_id, &queue_id);
    let (sender, receiver) = std::sync::mpsc::channel();
    let id = queue_id.clone();
    std::thread::spawn(move || {
        let sent = whelk_server_client::send_turn(
            &base,
            token.as_deref(),
            member.as_deref(),
            &session,
            &text,
            &images,
            Some(&id),
        );
        let _ = sender.send(sent.ok());
    });
    let (app, transcript) = (app.clone(), transcript.clone());
    gtk4::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
        let delivered = match receiver.try_recv() {
            Ok(sent) => sent,
            Err(std::sync::mpsc::TryRecvError::Empty) => return gtk4::glib::ControlFlow::Continue,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        if delivered.is_some_and(|it| it.images_withheld) {
            super::present_failure_in(&transcript, super::IMAGES_WITHHELD);
        }
        let delivered = delivered.is_some();
        let outcome = if delivered {
            QueueOutcome::Delivered
        } else {
            QueueOutcome::Failed
        };
        let _ =
            app.store
                .borrow_mut()
                .settle_follow_up(&conversation_id, &queue_id, outcome, now_ms());
        app.follow_up_sends.borrow_mut().remove(&conversation_id);
        render_transcript(&app, &transcript);
        if delivered {
            drain(&app, &transcript);
        }
        gtk4::glib::ControlFlow::Break
    });
}

fn retry(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: &str, queue_id: &str) {
    if app.follow_up_sends.borrow().contains(conversation_id) {
        return;
    }
    if let Some(armed) = session(app, conversation_id) {
        let state = folded_state(app, conversation_id);
        post(
            app,
            transcript,
            conversation_id.to_string(),
            queue_id.to_string(),
            &state,
            armed,
        );
    }
}

fn cancel(app: &Rc<App>, transcript: &gtk4::Box, conversation_id: &str, queue_id: &str) {
    let _ = app.store.borrow_mut().settle_follow_up(
        conversation_id,
        queue_id,
        QueueOutcome::Cancelled,
        now_ms(),
    );
    render_transcript(app, transcript);
    drain(app, transcript);
}

pub(super) fn rows(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    state: &TranscriptState,
) -> Vec<gtk4::Widget> {
    let sending = app.follow_up_sends.borrow().contains(conversation_id);
    let attached = app
        .store
        .borrow()
        .attachments_in(conversation_id)
        .unwrap_or_default();
    let mut rows = Vec::new();
    for prompt in state
        .queued_prompts
        .iter()
        .filter(|it| it.reason == QueueReason::FollowUp)
    {
        let row = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        row.set_halign(gtk4::Align::End);
        let bubble = gtk4::Label::new(Some(&prompt.text));
        bubble.add_css_class("whelk-code");
        bubble.add_css_class("whelk-prose");
        bubble.set_wrap(true);
        bubble.set_xalign(0.0);
        row.append(&bubble);
        for file in attached.iter().filter(|it| it.message_id == prompt.id.0) {
            let name = gtk4::Label::new(Some(file.filename.as_deref().unwrap_or(&file.mime_type)));
            name.add_css_class("whelk-mono");
            name.add_css_class("whelk-meta");
            name.set_xalign(1.0);
            row.append(&name);
        }
        let footer = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let head_sending = sending && prompt.state == OutboxState::Queued;
        let said = gtk4::Label::new(Some(status(prompt)));
        said.add_css_class("whelk-meta");
        footer.append(&said);
        if prompt.state == OutboxState::Failed {
            footer.append(&action(
                app,
                transcript,
                conversation_id,
                &prompt.id.0,
                "Retry",
                retry,
            ));
        }
        if prompt.state != OutboxState::Delivered && !head_sending {
            footer.append(&action(
                app,
                transcript,
                conversation_id,
                &prompt.id.0,
                "Cancel",
                cancel,
            ));
        }
        row.append(&footer);
        rows.push(row.upcast());
    }
    rows
}

fn action(
    app: &Rc<App>,
    transcript: &gtk4::Box,
    conversation_id: &str,
    queue_id: &str,
    label: &str,
    act: fn(&Rc<App>, &gtk4::Box, &str, &str),
) -> gtk4::Button {
    let button = gtk4::Button::with_label(label);
    button.add_css_class("flat");
    let (app, transcript) = (app.clone(), transcript.clone());
    let (conversation_id, queue_id) = (conversation_id.to_string(), queue_id.to_string());
    button.connect_clicked(move |_| act(&app, &transcript, &conversation_id, &queue_id));
    button
}

#[cfg(test)]
mod tests {
    use super::*;
    use whelk_core::event::SessionEvent;

    fn fold(store: &crate::store::Store) -> TranscriptState {
        let events: Vec<SessionEvent> = store
            .events("c1")
            .unwrap()
            .iter()
            .map(|row| serde_json::from_str(&row.payload).unwrap())
            .collect();
        whelk_core::projection::reduce(&events)
    }

    #[test]
    fn a_follow_up_waits_in_the_record_lands_in_order_retries_and_survives_a_restart() {
        let path =
            std::env::temp_dir().join(format!("whelk-follow-up-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut store = crate::store::Store::open(&path, "test-key").expect("opens");
        store
            .create_conversation(&crate::store::Conversation {
                id: "c1".to_string(),
                title: "c1".to_string(),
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
        let first = store.queue_follow_up("c1", "first".into(), &[], 1).unwrap();
        let second = store
            .queue_follow_up("c1", "second".into(), &[], 2)
            .unwrap();
        drop(store);

        let mut store = crate::store::Store::open(&path, "test-key").expect("reopens");
        let state = fold(&store);
        assert_eq!(state.queued_prompts.len(), 2, "the outbox is in the record");
        assert_eq!(status(&state.queued_prompts[0]), "Queued. It goes next.");

        let snapshot: whelk_core::event::ContextSnapshot = serde_json::from_str(
            r#"{"message_id":"x","mention":"docs/","text":"MENTIONED","files":[]}"#,
        )
        .unwrap();
        let asked = store.mention_follow_up("c1", &first, "first", vec![snapshot], 3);
        assert!(
            asked.contains("MENTIONED"),
            "the turn carries the mention: {asked}"
        );
        store.deliver_follow_up("c1", &first, 3).unwrap();
        store
            .settle_follow_up("c1", &second, QueueOutcome::Failed, 4)
            .unwrap();
        let state = fold(&store);
        assert_eq!(
            state.messages.iter().map(|m| m.text()).collect::<Vec<_>>(),
            ["first"]
        );
        assert_eq!(
            state.messages[0].mentions.len(),
            1,
            "the mention lands on the turn"
        );
        assert_eq!(
            status(&state.queued_prompts[0]),
            "Not sent. Your server didn't take it."
        );
        assert_eq!(
            next_follow_up(outbox_entries(&state.queued_prompts), true, true, false),
            None,
            "a failed head waits for Retry"
        );
    }
}
