use std::rc::Rc;
use whelk_core::session_mode::SessionMode;

use gtk4::prelude::*;
use whelk_core::event::SessionError;
use whelk_core::route_continuity::{offers_for, route_continuation, RecapTurn, RouteOffers};
use whelk_core::routing::RosterRow;

use super::{
    begin_chat_turn, conversation_mode, dismiss_notices_in, effective_system_prompt, folded_state,
    history_from, message_text, now_ms, present_failure_in, render_transcript, retry_last_turn,
    stream_chat_turn, App, BeginTurn,
};

pub(super) fn offers(app: &App, error: &SessionError) -> Option<RouteOffers> {
    let conversation_id = app.selected.borrow().clone()?;
    let servers = app.store.borrow().servers().ok()?;
    let failed = app
        .server_for(&conversation_id)
        .ok()
        .flatten()
        .map(|it| it.id);
    offers_for(
        error,
        now_ms() / 1000,
        servers
            .iter()
            .map(|server| RosterRow {
                id: server.id.clone(),
                kind: server.kind.clone(),
            })
            .collect(),
        failed,
    )
}

pub(super) fn armed_offers(error: &SessionError, now_seconds: i64) -> Option<RouteOffers> {
    let at = error.retry_after.filter(|at| *at > now_seconds)?;
    Some(RouteOffers {
        retry_at: Some(at),
        continue_on: None,
        continue_is_cloud: false,
    })
}

pub(super) fn actions(app: &Rc<App>, transcript: &gtk4::Box, offers: RouteOffers) -> gtk4::FlowBox {
    let row = gtk4::FlowBox::new();
    row.set_selection_mode(gtk4::SelectionMode::None);
    row.set_column_spacing(8);
    row.set_max_children_per_line(3);

    let retry = gtk4::Button::with_label("Retry");
    {
        let (app, transcript) = (app.clone(), transcript.clone());
        retry.connect_clicked(move |_| retry_last_turn(&app, &transcript));
    }
    row.append(&retry);

    let scheduled = app.retry_at.borrow().clone();
    let selected = app.selected.borrow().clone();
    match scheduled.filter(|(id, _)| Some(id) == selected.as_ref()) {
        Some((_, at)) => {
            let label = gtk4::Label::new(Some(&format!("Retries at {}", clock(at))));
            label.add_css_class("whelk-meta");
            row.append(&label);
        }
        None => {
            if let Some(at) = offers.retry_at {
                let later = gtk4::Button::with_label(&format!("Retry at {}", clock(at)));
                let (app, transcript) = (app.clone(), transcript.clone());
                later.connect_clicked(move |_| retry_later(&app, &transcript, at));
                row.append(&later);
            }
        }
    }

    let target = offers
        .continue_on
        .and_then(|id| app.store.borrow().server_by_id(&id).ok().flatten());
    if let Some(server) = target {
        let label = if offers.continue_is_cloud {
            format!("Continue on {}, a cloud model", server.name)
        } else {
            format!("Continue on {}", server.name)
        };
        let button = gtk4::Button::with_label(&label);
        let (app, transcript) = (app.clone(), transcript.clone());
        button.connect_clicked(move |_| continue_on(&app, &transcript, &server.id));
        row.append(&button);
    }
    row
}

fn clock(at_seconds: i64) -> String {
    gtk4::glib::DateTime::from_unix_local(at_seconds)
        .ok()
        .and_then(|when| when.format("%H:%M").ok())
        .map(|formatted| formatted.to_string())
        .unwrap_or_default()
}

fn retry_later(app: &Rc<App>, transcript: &gtk4::Box, at: i64) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    app.retry_at.replace(Some((conversation_id.clone(), at)));
    let wait = (at - now_ms() / 1000).max(0) as u32;
    let (app_for_timer, transcript_for_timer) = (app.clone(), transcript.clone());
    gtk4::glib::timeout_add_seconds_local_once(wait, move || {
        let due = app_for_timer.retry_at.borrow().as_ref() == Some(&(conversation_id.clone(), at));
        if !due {
            return;
        }
        app_for_timer.retry_at.replace(None);
        if app_for_timer.selected.borrow().as_deref() == Some(conversation_id.as_str()) {
            retry_last_turn(&app_for_timer, &transcript_for_timer);
        }
    });
    render_transcript(app, transcript);
}

fn continue_on(app: &Rc<App>, transcript: &gtk4::Box, server_id: &str) {
    let Some(conversation_id) = app.selected.borrow().clone() else {
        return;
    };
    if conversation_mode(app, &conversation_id) == SessionMode::Work
        || app.turn_is_running(&conversation_id)
    {
        return;
    }
    let Ok(Some(server)) = app.store.borrow().server_by_id(server_id) else {
        return;
    };
    let Some(model) = server
        .default_model
        .clone()
        .or_else(|| server.cached_models().first().cloned())
    else {
        present_failure_in(
            transcript,
            &format!("{} has no model yet. Choose one with /model.", server.name),
        );
        return;
    };
    let from = app
        .server_for(&conversation_id)
        .ok()
        .flatten()
        .map_or_else(|| server.name.clone(), |it| it.name);
    let messages = folded_state(app, &conversation_id).messages;
    let turns = messages
        .iter()
        .map(|message| RecapTurn {
            role: message.role.wire().to_string(),
            text: message_text(message),
        })
        .collect();
    let system = effective_system_prompt(app, &conversation_id)
        .ok()
        .flatten();
    let Some(next) = route_continuation(turns, from, system) else {
        return;
    };
    let moved = app
        .store
        .borrow()
        .set_conversation_route(&conversation_id, &server.id, &model);
    if let Err(error) = moved {
        present_failure_in(
            transcript,
            &format!(
                "The chat could not move to {} ({error}), so nothing was sent.",
                server.name
            ),
        );
        return;
    }
    app.retry_at.replace(None);
    let prompt = next.prompt_index as usize;
    let supersedes = next
        .supersedes
        .map(|index| messages[index as usize].id.0.clone());
    let history = history_from(&messages[prompt..=prompt]);
    dismiss_notices_in(transcript);
    let task = super::turn_task(app, &conversation_id, &message_text(&messages[prompt]));
    let mut start = match begin_chat_turn(app, transcript, &conversation_id, task) {
        BeginTurn::Start(start) => start,
        _ => return,
    };
    start.system_prompt = Some(next.system_prompt).filter(|prompt| !prompt.is_empty());
    stream_chat_turn(app, transcript, conversation_id, start, history, supersedes);
}
