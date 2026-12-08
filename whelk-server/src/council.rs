use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use whelk_core::event::{
    Channel, CouncilEnd, CouncilRanking, CouncilReview, CouncilSeat, CouncilStart, ErrorCode,
    MessageDelta, MessageEnd, MessageId, MessageStart, Role, SessionError, SessionEvent,
    StopReason,
};

/// One endpoint the council fans a prompt to: the server it answers on, the
/// model it runs, and its exposure class (local or cloud).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub server: String,
    pub model: String,
    pub exposure: Option<String>,
}

impl Seat {
    fn to_event(&self) -> CouncilSeat {
        CouncilSeat {
            server: self.server.clone(),
            model: self.model.clone(),
            exposure: self.exposure.clone(),
        }
    }
}

/// What the client asked the council to do.
#[derive(Debug, Clone)]
pub struct CouncilPlan {
    pub council_id: String,
    pub seats: Vec<Seat>,
    pub review: bool,
    pub chairman: Option<String>,
    pub prompt: String,
}

/// One chat message in a request to a seat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMsg {
    pub role: &'static str,
    pub content: String,
}

type AnswerFuture = Pin<Box<dyn Future<Output = Result<String, String>> + Send>>;

/// The one call the council makes: ask a seat for an answer to a set of
/// messages. The real implementation sends to the seat's upstream through the
/// gateway; a test supplies a canned answer. A failure is a per-column error,
/// never a council stop.
pub trait Oracle: Send + Sync + 'static {
    fn ask(&self, server: String, model: String, messages: Vec<ChatMsg>) -> AnswerFuture;
}

/// The result of one seat's stage-1 answer, kept for review and synthesis.
struct Opinion {
    server: String,
    answer: Option<String>,
}

/// Run a council to completion, emitting every stage into `emit`. The stages
/// are a structured, inspectable record: `CouncilStart`, one message per seat
/// (an opinion column, or a per-column error), `CouncilReview` (the anonymized
/// rankings, or empty when review is off), the chairman synthesis message, and
/// `CouncilEnd`. A dead seat degrades to a visible per-column error and never
/// blocks the others.
pub async fn run_council(
    plan: &CouncilPlan,
    oracle: Arc<dyn Oracle>,
    mut next_id: impl FnMut() -> MessageId,
    mut emit: impl FnMut(SessionEvent),
) {
    emit(SessionEvent::CouncilStart(CouncilStart {
        council_id: plan.council_id.clone(),
        seats: plan.seats.iter().map(Seat::to_event).collect(),
        review: plan.review,
        chairman: plan.chairman.clone(),
    }));

    let answers = gather_opinions(plan, &oracle).await;
    let mut opinions: Vec<Opinion> = Vec::with_capacity(answers.len());
    for (seat, result) in plan.seats.iter().zip(answers) {
        let message_id = next_id();
        emit(SessionEvent::MessageStart(MessageStart {
            message_id: message_id.clone(),
            role: Role::Assistant,
            model: Some(seat.model.clone()),
            server: Some(seat.server.clone()),
            supersedes: None,
            access: None,
        }));
        match result {
            Ok(text) => {
                emit(SessionEvent::MessageDelta(MessageDelta {
                    message_id: message_id.clone(),
                    channel: Channel::Text,
                    text: text.clone(),
                    output_tokens: None,
                }));
                emit(SessionEvent::MessageEnd(MessageEnd {
                    message_id,
                    stop_reason: StopReason::Natural,
                    usage: None,
                }));
                opinions.push(Opinion {
                    server: seat.server.clone(),
                    answer: Some(text),
                });
            }
            Err(why) => {
                emit(SessionEvent::Error(seat_error(
                    &message_id,
                    &seat.server,
                    &why,
                )));
                emit(SessionEvent::MessageEnd(MessageEnd {
                    message_id,
                    stop_reason: StopReason::Cancelled,
                    usage: None,
                }));
                opinions.push(Opinion {
                    server: seat.server.clone(),
                    answer: None,
                });
            }
        }
    }

    let rankings = if plan.review {
        review_stage(plan, &oracle, &opinions).await
    } else {
        Vec::new()
    };
    emit(SessionEvent::CouncilReview(CouncilReview {
        council_id: plan.council_id.clone(),
        rankings,
    }));

    if let Some(chairman) = &plan.chairman {
        synthesis_stage(plan, &oracle, chairman, &opinions, &mut next_id, &mut emit).await;
    }

    emit(SessionEvent::CouncilEnd(CouncilEnd {
        council_id: plan.council_id.clone(),
    }));
}

/// Fan the prompt to every seat at once. Each seat answers on its own, so one
/// slow or dead endpoint never holds up the rest; the order of the result
/// matches the order of the seats.
async fn gather_opinions(
    plan: &CouncilPlan,
    oracle: &Arc<dyn Oracle>,
) -> Vec<Result<String, String>> {
    let messages = vec![ChatMsg {
        role: "user",
        content: plan.prompt.clone(),
    }];
    let handles: Vec<_> = plan
        .seats
        .iter()
        .map(|seat| {
            let oracle = oracle.clone();
            let server = seat.server.clone();
            let model = seat.model.clone();
            let messages = messages.clone();
            tokio::spawn(async move { oracle.ask(server, model, messages).await })
        })
        .collect();
    let mut out = Vec::with_capacity(handles.len());
    for handle in handles {
        out.push(match handle.await {
            Ok(answer) => answer,
            Err(join) => Err(format!("the council seat did not finish: {join}")),
        });
    }
    out
}

/// Stage 2: each seat with an answer ranks the others, with every identity
/// stripped to an anonymous label before the prompt leaves the server. A seat
/// that gave no answer does not rank, and a seat that fails to rank is left
/// out, never blocking the review.
async fn review_stage(
    plan: &CouncilPlan,
    oracle: &Arc<dyn Oracle>,
    opinions: &[Opinion],
) -> Vec<CouncilRanking> {
    let answered: Vec<(&str, &str)> = opinions
        .iter()
        .filter_map(|opinion| {
            opinion
                .answer
                .as_deref()
                .map(|text| (opinion.server.as_str(), text))
        })
        .collect();
    if answered.len() < 2 {
        return Vec::new();
    }
    let mut rankings = Vec::new();
    for (ranker, _) in &answered {
        let Some(seat) = plan.seats.iter().find(|seat| &seat.server == ranker) else {
            continue;
        };
        let others: Vec<(&str, &str)> = answered
            .iter()
            .copied()
            .filter(|(server, _)| server != ranker)
            .collect();
        let (prompt, labels) = anonymized_ranking_prompt(&plan.prompt, &others);
        let messages = vec![ChatMsg {
            role: "user",
            content: prompt,
        }];
        let Ok(reply) = oracle
            .ask(seat.server.clone(), seat.model.clone(), messages)
            .await
        else {
            continue;
        };
        let ranked = parse_ranking(&reply, &labels);
        if !ranked.is_empty() {
            rankings.push(CouncilRanking {
                ranker: (*ranker).to_string(),
                ranked,
            });
        }
    }
    rankings
}

/// Stage 3: the chairman composes the final answer from the stage-1 answers.
/// It is a message that carries the chairman's server, so the fold records it
/// as the synthesis. A chairman that fails leaves a visible per-column error.
async fn synthesis_stage(
    plan: &CouncilPlan,
    oracle: &Arc<dyn Oracle>,
    chairman: &str,
    opinions: &[Opinion],
    next_id: &mut impl FnMut() -> MessageId,
    emit: &mut impl FnMut(SessionEvent),
) {
    let Some(seat) = plan.seats.iter().find(|seat| seat.server == chairman) else {
        return;
    };
    let message_id = next_id();
    emit(SessionEvent::MessageStart(MessageStart {
        message_id: message_id.clone(),
        role: Role::Assistant,
        model: Some(seat.model.clone()),
        server: Some(seat.server.clone()),
        supersedes: None,
        access: None,
    }));
    let messages = vec![ChatMsg {
        role: "user",
        content: synthesis_prompt(&plan.prompt, opinions),
    }];
    match oracle
        .ask(seat.server.clone(), seat.model.clone(), messages)
        .await
    {
        Ok(text) => {
            emit(SessionEvent::MessageDelta(MessageDelta {
                message_id: message_id.clone(),
                channel: Channel::Text,
                text,
                output_tokens: None,
            }));
            emit(SessionEvent::MessageEnd(MessageEnd {
                message_id,
                stop_reason: StopReason::Natural,
                usage: None,
            }));
        }
        Err(why) => {
            emit(SessionEvent::Error(seat_error(
                &message_id,
                &seat.server,
                &why,
            )));
            emit(SessionEvent::MessageEnd(MessageEnd {
                message_id,
                stop_reason: StopReason::Cancelled,
                usage: None,
            }));
        }
    }
}

fn seat_error(message_id: &MessageId, server: &str, why: &str) -> SessionError {
    SessionError {
        code: ErrorCode::Server,
        message: format!("The council seat {server} did not answer. {why}"),
        underlying: Some(why.to_string()),
        message_id: Some(message_id.clone()),
        retry_after: None,
        message_key: None,
        message_args: None,
    }
}

/// Label the answers A, B, C, so the ranker never sees which endpoint wrote
/// which. The returned map carries each label back to its server.
fn anonymized_ranking_prompt(
    prompt: &str,
    answers: &[(&str, &str)],
) -> (String, Vec<(char, String)>) {
    let mut labels = Vec::with_capacity(answers.len());
    let mut body = String::new();
    body.push_str("Rank these answers to the prompt from best to worst. ");
    body.push_str(
        "Reply with only the letters, best first, separated by commas, like: B, A, C.\n\n",
    );
    body.push_str("Prompt:\n");
    body.push_str(prompt);
    body.push_str("\n\n");
    for (index, (server, text)) in answers.iter().enumerate() {
        let letter = (b'A' + index as u8) as char;
        labels.push((letter, (*server).to_string()));
        body.push_str(&format!("Answer {letter}:\n{text}\n\n"));
    }
    (body, labels)
}

/// Read the ranker's reply back into a list of servers, best first. Every
/// label it names in order maps to its server; a label it omits or repeats is
/// dropped.
fn parse_ranking(reply: &str, labels: &[(char, String)]) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut ranked = Vec::new();
    for raw in reply.chars() {
        let upper = raw.to_ascii_uppercase();
        if let Some((_, server)) = labels.iter().find(|(letter, _)| *letter == upper) {
            if seen.insert(upper) {
                ranked.push(server.clone());
            }
        }
    }
    ranked
}

fn synthesis_prompt(prompt: &str, opinions: &[Opinion]) -> String {
    let mut body = String::new();
    body.push_str("Several assistants answered the same prompt. ");
    body.push_str("Compose one final answer that takes the best of each. ");
    body.push_str("Do not name the assistants.\n\n");
    body.push_str("Prompt:\n");
    body.push_str(prompt);
    body.push_str("\n\n");
    let mut index = 0u8;
    for opinion in opinions {
        if let Some(answer) = &opinion.answer {
            let letter = (b'A' + index) as char;
            index += 1;
            body.push_str(&format!("Answer {letter}:\n{answer}\n\n"));
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use crate::lock::LockRecover;

    struct FakeOracle {
        answers: HashMap<String, Result<String, String>>,
        ranks: Mutex<HashMap<String, String>>,
    }

    impl Oracle for FakeOracle {
        fn ask(&self, server: String, _model: String, messages: Vec<ChatMsg>) -> AnswerFuture {
            let content = messages
                .last()
                .map(|m| m.content.clone())
                .unwrap_or_default();
            let is_ranking = content.contains("Rank these answers");
            let is_synthesis = content.contains("Compose one final answer");
            let answer = if is_ranking {
                self.ranks
                    .lock_recover()
                    .get(&server)
                    .cloned()
                    .map(Ok)
                    .unwrap_or_else(|| Ok(String::new()))
            } else if is_synthesis {
                Ok(format!("synthesis by {server}"))
            } else {
                self.answers
                    .get(&server)
                    .cloned()
                    .unwrap_or_else(|| Err("no canned answer".into()))
            };
            Box::pin(async move { answer })
        }
    }

    fn id_source() -> impl FnMut() -> MessageId {
        let counter = AtomicUsize::new(0);
        move || MessageId(format!("m{}", counter.fetch_add(1, Ordering::SeqCst)))
    }

    fn collect(plan: &CouncilPlan, oracle: FakeOracle) -> Vec<SessionEvent> {
        let events = std::sync::Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(run_council(
            plan,
            Arc::new(oracle),
            id_source(),
            move |event| {
                sink.lock_recover().push(event);
            },
        ));
        Arc::try_unwrap(events).unwrap().into_inner().unwrap()
    }

    fn seat(server: &str) -> Seat {
        Seat {
            server: server.into(),
            model: format!("{server}-model"),
            exposure: Some(if server == "cloud" { "cloud" } else { "local" }.into()),
        }
    }

    #[test]
    fn the_stages_frame_the_columns_the_review_and_the_synthesis() {
        let mut answers = HashMap::new();
        answers.insert("local".to_string(), Ok("local says hi".to_string()));
        answers.insert("cloud".to_string(), Ok("cloud says hi".to_string()));
        let mut ranks = HashMap::new();
        ranks.insert("local".to_string(), "A".to_string());
        ranks.insert("cloud".to_string(), "A".to_string());
        let plan = CouncilPlan {
            council_id: "c1".into(),
            seats: vec![seat("local"), seat("cloud")],
            review: true,
            chairman: Some("local".into()),
            prompt: "why the sky".into(),
        };
        let events = collect(
            &plan,
            FakeOracle {
                answers,
                ranks: Mutex::new(ranks),
            },
        );

        assert!(matches!(
            events.first(),
            Some(SessionEvent::CouncilStart(_))
        ));
        assert!(matches!(events.last(), Some(SessionEvent::CouncilEnd(_))));
        let review = events
            .iter()
            .position(|e| matches!(e, SessionEvent::CouncilReview(_)))
            .expect("a review boundary");
        // Two opinion columns start before the review.
        let starts_before: Vec<&str> = events[..review]
            .iter()
            .filter_map(|e| match e {
                SessionEvent::MessageStart(s) => s.server.as_deref(),
                _ => None,
            })
            .collect();
        assert_eq!(starts_before, vec!["local", "cloud"]);
        // The synthesis message starts after the review.
        let synthesis = events[review..].iter().find_map(|e| match e {
            SessionEvent::MessageStart(s) => s.server.as_deref(),
            _ => None,
        });
        assert_eq!(synthesis, Some("local"));
        if let SessionEvent::CouncilReview(r) = &events[review] {
            assert_eq!(r.rankings.len(), 2, "both answered seats ranked");
        }
    }

    #[test]
    fn a_dead_seat_is_a_per_column_error_not_a_council_stop() {
        let mut answers = HashMap::new();
        answers.insert("local".to_string(), Ok("local answer".to_string()));
        answers.insert("cloud".to_string(), Err("connection refused".to_string()));
        let plan = CouncilPlan {
            council_id: "c1".into(),
            seats: vec![seat("local"), seat("cloud")],
            review: false,
            chairman: None,
            prompt: "a prompt".into(),
        };
        let events = collect(
            &plan,
            FakeOracle {
                answers,
                ranks: Mutex::new(HashMap::new()),
            },
        );
        // The council still finishes.
        assert!(matches!(events.last(), Some(SessionEvent::CouncilEnd(_))));
        // The dead seat produced one error that names it.
        let errors: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                SessionEvent::Error(err) => Some(err.message.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("cloud"), "{}", errors[0]);
        // The live seat still has its column.
        let delivered = events
            .iter()
            .any(|e| matches!(e, SessionEvent::MessageDelta(d) if d.text == "local answer"));
        assert!(delivered);
        // Review off still emits an empty boundary.
        let review = events.iter().find_map(|e| match e {
            SessionEvent::CouncilReview(r) => Some(r),
            _ => None,
        });
        assert_eq!(review.map(|r| r.rankings.len()), Some(0));
    }

    #[test]
    fn the_ranking_is_read_back_into_servers_best_first() {
        let labels = vec![('A', "local".to_string()), ('B', "cloud".to_string())];
        assert_eq!(parse_ranking("B, A", &labels), vec!["cloud", "local"]);
        assert_eq!(parse_ranking("a then b", &labels), vec!["local", "cloud"]);
        // A repeat or an unknown label is dropped.
        assert_eq!(parse_ranking("A A C B", &labels), vec!["local", "cloud"]);
        // A reply that names no label of this set ranks nothing.
        assert!(parse_ranking("zzz zzz", &labels).is_empty());
    }

    #[test]
    fn the_ranking_prompt_hides_the_servers() {
        let answers = vec![("local", "the first reply"), ("cloud", "the second reply")];
        let (prompt, labels) = anonymized_ranking_prompt("the question", &answers);
        assert!(!prompt.contains("local"));
        assert!(!prompt.contains("cloud"));
        assert!(prompt.contains("Answer A"));
        assert!(prompt.contains("Answer B"));
        assert_eq!(
            labels,
            vec![('A', "local".to_string()), ('B', "cloud".to_string())]
        );
    }
}
