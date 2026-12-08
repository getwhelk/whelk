use ratatui::style::Style;
use ratatui::text::Line;
use whelk_core::route_continuity::{offers_for, route_continuation, RecapTurn, RouteOffers};
use whelk_core::routing::RosterRow;
use whelk_core::session_mode::SessionMode;

use super::{chat_history, now_ms, prose, transcript_mode, App};

impl App {
    pub(super) fn route_offers(&self) -> Option<RouteOffers> {
        let error = self.transcript.turn_error.as_ref()?;
        if transcript_mode(&self.transcript) == SessionMode::Work {
            return None;
        }
        let rows = self
            .record
            .store
            .servers()
            .ok()?
            .into_iter()
            .map(|server| RosterRow {
                id: server.id,
                kind: server.kind,
            })
            .collect();
        let failed = self
            .conversations
            .get(self.selected)
            .and_then(|it| it.server_id.clone());
        offers_for(error, now_ms() / 1000, rows, failed)
    }

    pub(super) fn offered_retry_at(&self) -> Option<i64> {
        if transcript_mode(&self.transcript) == SessionMode::Work {
            let error = self.transcript.turn_error.as_ref()?;
            error.retry_after.filter(|at| *at > now_ms() / 1000)
        } else {
            self.route_offers().and_then(|it| it.retry_at)
        }
    }

    pub(super) fn route_offer_lines(&self) -> Vec<Line<'static>> {
        let quiet = Style::default().fg(self.ledger.secondary);
        let mut lines = Vec::new();
        if let Some(gap) = self
            .model_gap
            .as_ref()
            .filter(|_| transcript_mode(&self.transcript) != SessionMode::Work)
        {
            lines.push(Line::styled(gap.clone(), quiet));
        }
        if transcript_mode(&self.transcript) == SessionMode::Work {
            match self.retry_at.as_ref().filter(|(id, _)| self.is_open(id)) {
                Some((_, at)) => lines.push(Line::styled(
                    format!("This turn retries {}.", clock(*at)),
                    quiet,
                )),
                None => {
                    if let Some(at) = self.offered_retry_at() {
                        lines.push(Line::styled(
                            format!("^K, then Retry later, sends it again {}.", clock(at)),
                            quiet,
                        ));
                    }
                }
            }
            return lines;
        }
        let Some(offers) = self.route_offers() else {
            return lines;
        };
        match self.retry_at.as_ref().filter(|(id, _)| self.is_open(id)) {
            Some((_, at)) => lines.push(Line::styled(
                format!("This turn retries {}.", clock(*at)),
                quiet,
            )),
            None => {
                if let Some(at) = offers.retry_at {
                    lines.push(Line::styled(
                        format!("^K, then Retry later, sends it again {}.", clock(at)),
                        quiet,
                    ));
                }
            }
        }
        if let Some(server) = offers.continue_on.and_then(|id| self.record.server(&id)) {
            let cloud = if offers.continue_is_cloud {
                ", a cloud model,"
            } else {
                ""
            };
            lines.push(Line::styled(
                format!(
                    "^K, then Continue on another route, sends it to {}{cloud} with a recap.",
                    server.name
                ),
                quiet,
            ));
        }
        lines
    }

    fn is_open(&self, conversation: &str) -> bool {
        self.conversations
            .get(self.selected)
            .is_some_and(|it| it.id == conversation)
    }

    pub(super) fn retry_later(&mut self) {
        let Some(at) = self.offered_retry_at() else {
            self.notice = Some((
                "the route gave no time to retry. Retry the last turn now instead.".to_string(),
                false,
            ));
            return;
        };
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            return;
        };
        self.retry_at = Some((conversation, at));
        self.notice = Some((format!("this turn retries {}.", clock(at)), false));
    }

    pub(super) fn drain_retry_later(&mut self) -> bool {
        let Some((conversation, at)) = self.retry_at.clone() else {
            return false;
        };
        if now_ms() / 1000 < at || !self.is_open(&conversation) {
            return false;
        }
        self.retry_at = None;
        self.retry_last_turn();
        true
    }

    pub(super) fn continue_on_route(&mut self) {
        let Some(target) = self.route_offers().and_then(|it| it.continue_on) else {
            self.notice = Some((
                "no other route can take this turn. Press Ctrl+N to add a server, then try again."
                    .to_string(),
                false,
            ));
            return;
        };
        if self.streaming.is_some() || self.sending.is_some() {
            self.notice = Some(("a turn is still in flight. Wait for it.".to_string(), false));
            return;
        }
        let Some(conversation) = self.current().cloned() else {
            return;
        };
        let Some(server) = self.record.server(&target) else {
            return;
        };
        let Some(model) = server
            .default_model
            .clone()
            .or_else(|| server.cached_models().first().cloned())
        else {
            self.notice = Some((
                format!(
                    "{} declares no model. Name one with /model, then try again.",
                    server.name
                ),
                true,
            ));
            return;
        };
        let from = conversation
            .server_id
            .as_deref()
            .and_then(|id| self.record.server(id))
            .or_else(|| self.record.chat_server().ok())
            .map_or_else(|| server.name.clone(), |it| it.name);
        let messages = self.transcript.messages.clone();
        let turns = messages
            .iter()
            .map(|message| RecapTurn {
                role: message.role.wire().to_string(),
                text: prose(message),
            })
            .collect();
        let system = self
            .record
            .store
            .system_prompt_for(&conversation.id)
            .ok()
            .flatten();
        let Some(next) = route_continuation(turns, from, system) else {
            return;
        };
        if let Err(error) =
            self.record
                .store
                .set_conversation_route(&conversation.id, &server.id, &model)
        {
            self.notice = Some((
                format!("the chat could not move to {}: {error}", server.name),
                true,
            ));
            return;
        }
        if let Ok(fresh) = self.record.conversations() {
            self.conversations = fresh;
        }
        self.retry_at = None;
        let prompt = next.prompt_index as usize;
        let supersedes = next
            .supersedes
            .map(|index| messages[index as usize].id.0.clone());
        let history = chat_history(&messages[prompt..=prompt]);
        let images = self
            .record
            .store
            .image_urls(&conversation.id, &messages[prompt].id.0);
        self.notice = None;
        self.stream_chat(
            conversation.id,
            server,
            model,
            history,
            images,
            supersedes,
            Some(next.system_prompt),
        );
    }
}

fn clock(at_seconds: i64) -> String {
    let seconds = (at_seconds - now_ms() / 1000).max(0);
    if seconds < 60 {
        format!("in {seconds} s")
    } else {
        format!("in {} min", (seconds + 59) / 60)
    }
}
