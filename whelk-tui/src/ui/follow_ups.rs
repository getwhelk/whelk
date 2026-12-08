use ratatui::style::Style;
use ratatui::text::Line;
use whelk_core::event::{QueueOutcome, QueueReason};
use whelk_core::outbox::{
    follow_up_route, next_follow_up, outbox_entries, FollowUpRoute, OutboxState,
};
use whelk_core::projection::QueuedPrompt;
use whelk_record::follow_up::status;

use super::{chat_history, now_ms, text_lines, App, ChatRoute};

pub(super) struct FollowUpSend {
    conversation: String,
    queue_id: String,
    answer: std::sync::mpsc::Receiver<Option<whelk_server_client::TurnSent>>,
}

impl App {
    fn follow_ups(&self) -> impl Iterator<Item = &QueuedPrompt> {
        self.transcript
            .queued_prompts
            .iter()
            .filter(|it| it.reason == QueueReason::FollowUp)
    }

    pub(super) fn queues_follow_up(&self) -> bool {
        let running =
            self.streaming.is_some() || self.sending.is_some() || self.agent_turn_running();
        follow_up_route(running, self.follow_ups().next().is_some(), false) == FollowUpRoute::Queue
    }

    pub(super) fn queue_follow_up(
        &mut self,
        conversation: &str,
        text: String,
        files: &[whelk_record::attachment::Attachment],
    ) {
        match self
            .record
            .store
            .queue_follow_up(conversation, text, files, now_ms())
        {
            Ok(_) => {
                self.typed.clear();
                self.notice = None;
            }
            Err(error) => {
                self.notice = Some((format!("that message was not queued: {error}"), true))
            }
        }
        self.refold(conversation);
    }

    fn settle(&mut self, conversation: &str, queue_id: &str, outcome: QueueOutcome) {
        let _ = self
            .record
            .store
            .settle_follow_up(conversation, queue_id, outcome, now_ms());
        self.refold(conversation);
    }

    pub(super) fn drain_follow_ups(&mut self) -> bool {
        if let Some(send) = &self.follow_up_send {
            let delivered = match send.answer.try_recv() {
                Ok(sent) => sent,
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
            };
            if delivered.is_some_and(|it| it.images_withheld) {
                self.notice = Some((super::IMAGES_WITHHELD.to_string(), true));
            }
            let outcome = if delivered.is_some() {
                QueueOutcome::Delivered
            } else {
                QueueOutcome::Failed
            };
            let (conversation, queue_id) = (send.conversation.clone(), send.queue_id.clone());
            self.follow_up_send = None;
            self.settle(&conversation, &queue_id, outcome);
            return true;
        }
        let Some(conversation) = self.current().map(|it| it.id.clone()) else {
            return false;
        };
        let idle =
            self.streaming.is_none() && self.sending.is_none() && self.transcript.phase.is_idle();
        let armed = self.armed.contains_key(&conversation);
        let entries = outbox_entries(&self.transcript.queued_prompts);
        let Some(next) = next_follow_up(entries, armed, idle, false) else {
            return false;
        };
        if armed {
            self.post_follow_up(&conversation, &next);
        } else {
            let text = self
                .follow_ups()
                .find(|it| it.id.0 == next)
                .map(|it| it.text.clone())
                .unwrap_or_default();
            let task = self.turn_task(&conversation, &text);
            if let ChatRoute::Ready(server, model) = self.chat_route(task) {
                let (snapshots, _) = self.resolve_mentions(&text);
                let store = &mut self.record.store;
                let asked =
                    store.mention_follow_up(&conversation, &next, &text, snapshots, now_ms());
                let _ = store.deliver_follow_up(&conversation, &next, now_ms());
                self.refold(&conversation);
                let mut history = chat_history(&self.transcript.messages);
                if let Some(last) = history.last_mut() {
                    last.1 = asked;
                }
                let images = self.record.store.image_urls(&conversation, &next);
                self.stream_chat(conversation, *server, model, history, images, None, None);
            }
        }
        true
    }

    fn post_follow_up(&mut self, conversation: &str, queue_id: &str) {
        let text = self
            .follow_ups()
            .find(|it| it.id.0 == queue_id)
            .map(|it| it.text.clone());
        let (Some(session), Some(text)) = (self.armed.get(conversation), text) else {
            return;
        };
        let (base, token, member, id) = (
            session.base_url.clone(),
            session.token.clone(),
            session.member.clone(),
            session.session_id.clone(),
        );
        let (mut snapshots, remote) = self.resolve_mentions(&text);
        let images = self.record.store.image_urls(conversation, queue_id);
        let (sender, answer) = std::sync::mpsc::channel();
        let queued = queue_id.to_string();
        std::thread::spawn(move || {
            for target in remote {
                let (token, member) = (token.as_deref(), member.as_deref());
                let asked =
                    whelk_server_client::resolve_mention(&base, token, member, &id, "", &target);
                snapshots.extend(asked.ok());
            }
            let text = whelk_core::mention::prompt_with_mentions(&text, &snapshots);
            let sent = whelk_server_client::send_turn(
                &base,
                token.as_deref(),
                member.as_deref(),
                &id,
                &text,
                &images,
                Some(&queued),
            );
            let _ = sender.send(sent.ok());
        });
        self.follow_up_send = Some(FollowUpSend {
            conversation: conversation.to_string(),
            queue_id: queue_id.to_string(),
            answer,
        });
    }

    pub(super) fn retry_follow_up(&mut self) -> bool {
        let failed = self
            .follow_ups()
            .find(|it| it.state == OutboxState::Failed)
            .map(|it| it.id.0.clone());
        let (Some(failed), Some(conversation)) = (failed, self.current().map(|it| it.id.clone()))
        else {
            return false;
        };
        if self.follow_up_send.is_none() {
            self.post_follow_up(&conversation, &failed);
        }
        true
    }

    pub(super) fn drop_follow_up(&mut self) {
        let waiting = self
            .follow_ups()
            .find(|it| it.state != OutboxState::Delivered)
            .map(|it| it.id.0.clone());
        match (waiting, self.current().map(|it| it.id.clone())) {
            (Some(queue_id), Some(conversation)) => {
                self.settle(&conversation, &queue_id, QueueOutcome::Cancelled)
            }
            _ => self.notice = Some(("no message is queued.".to_string(), false)),
        }
    }
}

pub(super) fn follow_up_lines(app: &App) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for prompt in app.follow_ups() {
        lines.push(Line::from(""));
        lines.extend(text_lines(
            &prompt.text,
            "  > ",
            Style::default().fg(app.ledger.foreground),
        ));
        let mut said = status(prompt).to_string();
        if prompt.state == OutboxState::Failed {
            said.push_str(" ^K, then Retry the last turn, sends it again.");
        }
        lines.push(Line::styled(
            format!("    {said}"),
            Style::default().fg(app.ledger.secondary),
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::tests::headless;
    use super::super::Turn;
    use super::*;

    fn streaming_app() -> App {
        streaming_to("http://127.0.0.1:9")
    }

    fn streaming_to(base_url: &str) -> App {
        let mut app = headless();
        let conversation = whelk_record::store::Conversation {
            id: "c1".to_string(),
            title: "c1".to_string(),
            created_at: 1,
            updated_at: 1,
            pinned: false,
            server_id: None,
            model_id: Some("m".to_string()),
            system_prompt: None,
            reasoning_effort: None,
            preset_connector_ids: Vec::new(),
        };
        app.record
            .store
            .create_conversation(&conversation)
            .expect("writes");
        let server = whelk_record::store::Server {
            id: whelk_record::mint_server_id(),
            name: "Home".to_string(),
            base_url: base_url.to_string(),
            kind: whelk_record::store::KIND_WHELK_HUB.to_string(),
            dialect: "generic".to_string(),
            default_model: Some("m".to_string()),
            has_api_key: true,
            workspace: None,
            cached_models_json: whelk_record::store::models_json(&["m"]),
            shared_from: None,
            created_at: 1,
        };
        app.record.store.upsert_server(&server).expect("writes");
        app.conversations = app.record.conversations().expect("reads");
        app.load_selected();
        let (_updates, receiver) = std::sync::mpsc::channel();
        app.streaming = Some(Turn {
            conversation: "c1".to_string(),
            cloud: false,
            updates: receiver,
            waiting: false,
            supersedes: None,
        });
        app
    }

    #[test]
    fn a_message_sent_during_a_turn_shows_at_once_lands_in_order_and_retries() {
        let mut app = streaming_app();
        for text in ["first", "second"] {
            app.typed = text.to_string();
            app.submit();
        }
        assert!(
            app.typed.is_empty(),
            "the composer is free for the next one"
        );
        assert_eq!(
            app.follow_ups()
                .map(|it| it.text.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert!(follow_up_lines(&app)
            .iter()
            .map(|line| line.to_string())
            .collect::<String>()
            .contains("Queued. It goes next."));
        assert!(
            !app.drain_follow_ups(),
            "nothing goes while the turn streams"
        );

        app.streaming = None;
        assert!(app.drain_follow_ups());
        assert_eq!(
            app.transcript
                .messages
                .iter()
                .map(|it| it.text())
                .collect::<Vec<_>>(),
            ["first"]
        );
        assert_eq!(
            app.follow_ups()
                .map(|it| it.text.as_str())
                .collect::<Vec<_>>(),
            ["second"]
        );
        assert!(app.streaming.is_some(), "the delivered message runs a turn");

        app.streaming = None;
        let id = app.follow_ups().next().unwrap().id.0.clone();
        app.settle("c1", &id, QueueOutcome::Failed);
        assert!(follow_up_lines(&app)
            .iter()
            .map(|line| line.to_string())
            .collect::<String>()
            .contains("Not sent. Your server didn't take it."));
        assert!(!app.drain_follow_ups(), "a failed head holds the queue");
        assert!(
            app.retry_follow_up(),
            "Retry takes the failed message first"
        );
        app.drop_follow_up();
        assert_eq!(app.follow_ups().count(), 0);
    }

    #[test]
    fn a_queued_message_sends_its_image_when_it_is_delivered() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
        let mut app = streaming_to(&format!("http://{}", listener.local_addr().unwrap()));
        let image = whelk_record::attachment::Attachment {
            kind: whelk_core::document::DocumentKind::Image,
            mime_type: "image/png".to_string(),
            filename: Some("shot.png".to_string()),
            bytes: vec![1, 2, 3],
        };
        app.queue_follow_up("c1", "what is this?".to_string(), &[image]);
        app.streaming = None;
        assert!(app.drain_follow_ups());

        assert!(
            received(&listener).contains("data:image/png;base64,AQID"),
            "the queued image goes with the delivered turn"
        );

        app.streaming = None;
        app.retry_last_turn();
        assert!(
            received(&listener).contains("data:image/png;base64,AQID"),
            "Retry sends the image again"
        );
    }

    #[test]
    fn a_queued_message_expands_its_mention_when_it_is_delivered() {
        let folder = std::env::temp_dir().join(format!("whelk-mention-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.md"), "MENTIONED").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
        let mut app = streaming_to(&format!("http://{}", listener.local_addr().unwrap()));
        let grant = whelk_record::store::MentionGrant {
            id: "g1".to_string(),
            name: "notes".to_string(),
            token: folder.to_string_lossy().to_string(),
            granted_at: 1,
        };
        app.record.store.add_mention_grant(&grant).unwrap();
        app.queue_follow_up("c1", "read @notes/a.md".to_string(), &[]);
        app.streaming = None;
        assert!(app.drain_follow_ups());
        assert!(
            received(&listener).contains("MENTIONED"),
            "the queued mention goes with the delivered turn"
        );
        assert_eq!(app.transcript.messages[0].mentions.len(), 1);
    }

    fn received(listener: &std::net::TcpListener) -> String {
        use std::io::Read;
        let (mut stream, _) = listener.accept().expect("the turn reaches the server");
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(read) = stream.read(&mut chunk) {
            request.extend_from_slice(&chunk[..read]);
            if read == 0 || String::from_utf8_lossy(&request).contains("AQID") {
                break;
            }
        }
        String::from_utf8_lossy(&request).to_string()
    }
}
