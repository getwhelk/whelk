use crate::hooks::{self, HookEvent, HookPayload, HookSet};
use crate::rules::RuleVerdict;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Proceed(RuleVerdict),
    Blocked {
        by: &'static str,
        rule: String,
        why: String,
    },
    Unanswerable {
        rule: String,
        why: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub by: &'static str,
    pub rule: String,
    pub why: String,
}

impl Decision {
    pub fn into_verdict(self) -> Result<RuleVerdict, Refusal> {
        match self {
            Decision::Proceed(verdict) => Ok(verdict),
            Decision::Blocked { by, rule, why } => Err(Refusal { by, rule, why }),
            Decision::Unanswerable { rule, why } => Err(Refusal {
                by: "rule",
                rule,
                why,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallGate {
    Run,
    Ask {
        verdict: RuleVerdict,
        remember: bool,
    },
    Refuse(Refusal),
}

#[derive(Debug, Clone, Copy)]
pub struct GateFacts {
    pub needs_permission: bool,
    pub asks_every_time: bool,
    pub is_always_approved: bool,
}

impl CallGate {
    pub fn classify(decision: Decision, facts: GateFacts) -> CallGate {
        let verdict = match decision.into_verdict() {
            Ok(verdict) => verdict,
            Err(refusal) => return CallGate::Refuse(refusal),
        };
        let ladder_asks =
            facts.needs_permission && (facts.asks_every_time || !facts.is_always_approved);
        if ladder_asks || verdict.needs_a_card() {
            CallGate::Ask {
                verdict,
                remember: !facts.asks_every_time,
            }
        } else {
            CallGate::Run
        }
    }
}

pub struct Asker<'a> {
    pub session_id: &'a str,
    pub workspace: &'a str,
    pub can_ask: bool,
}

pub async fn decide(
    verdict: RuleVerdict,
    hooks: &HookSet,
    asker: &Asker<'_>,
    tool: &str,
    args: &Value,
) -> (Decision, Vec<String>) {
    if let Some(decision) = settle(&verdict, asker.can_ask, "rule") {
        return (decision, Vec::new());
    }
    if hooks.is_empty() {
        return (Decision::Proceed(verdict), Vec::new());
    }
    let payload = HookPayload {
        event: HookEvent::PreToolCall.wire(),
        session_id: asker.session_id,
        workspace: asker.workspace,
        tool: Some(tool),
        arguments: Some(args),
        result: None,
    };
    let (hook_verdict, ran) = hooks::judge(hooks, HookEvent::PreToolCall, tool, &payload).await;
    if let Some(decision) = settle(&hook_verdict, true, "hook") {
        return (decision, ran);
    }
    (Decision::Proceed(verdict.strictest(hook_verdict)), ran)
}

fn settle(verdict: &RuleVerdict, can_ask: bool, by: &'static str) -> Option<Decision> {
    match verdict {
        RuleVerdict::Block { rule, why } => Some(Decision::Blocked {
            by,
            rule: rule.clone(),
            why: why.clone(),
        }),
        RuleVerdict::Ask { rule, why } if !can_ask => Some(Decision::Unanswerable {
            rule: rule.clone(),
            why: why.clone(),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hook_set(script: &str) -> HookSet {
        HookSet::from_json(&format!(
            r#"{{"hooks":[{{"id":"gate","event":"pre_tool_call","matcher":"*",
                "command":["/bin/sh","-c","{script}"],"timeout_ms":4000}}]}}"#
        ))
        .expect("valid hookset")
    }

    fn asker(can_ask: bool) -> Asker<'static> {
        Asker {
            session_id: "s",
            workspace: "/tmp/w",
            can_ask,
        }
    }

    fn ask() -> RuleVerdict {
        RuleVerdict::Ask {
            rule: "R1".into(),
            why: "sends mail".into(),
        }
    }

    #[tokio::test]
    async fn a_blocking_rule_refuses_before_any_hook_runs() {
        let verdict = RuleVerdict::Block {
            rule: "R0".into(),
            why: "never".into(),
        };
        let (decision, ran) = decide(
            verdict,
            &hook_set("exit 0"),
            &asker(true),
            "bash",
            &json!({}),
        )
        .await;
        assert!(matches!(decision, Decision::Blocked { by: "rule", ref rule, .. } if rule == "R0"));
        assert!(ran.is_empty());
    }

    #[tokio::test]
    async fn an_asking_rule_with_nobody_to_answer_refuses_before_any_hook_runs() {
        let (decision, ran) = decide(
            ask(),
            &hook_set("exit 2"),
            &asker(false),
            "bash",
            &json!({}),
        )
        .await;
        assert!(matches!(decision, Decision::Unanswerable { ref rule, .. } if rule == "R1"));
        assert!(ran.is_empty(), "a call that is refused anyway runs no hook");
    }

    #[tokio::test]
    async fn an_asking_rule_with_someone_to_answer_still_runs_the_hooks() {
        let (decision, ran) =
            decide(ask(), &hook_set("exit 0"), &asker(true), "bash", &json!({})).await;
        assert_eq!(decision, Decision::Proceed(ask()));
        assert_eq!(ran, vec!["gate".to_string()]);
    }

    #[tokio::test]
    async fn a_blocking_hook_refuses_an_asking_call_before_the_card() {
        let (decision, ran) =
            decide(ask(), &hook_set("exit 2"), &asker(true), "bash", &json!({})).await;
        assert!(
            matches!(decision, Decision::Blocked { by: "hook", ref rule, .. } if rule == "gate")
        );
        assert_eq!(ran, vec!["gate".to_string()]);
    }

    #[tokio::test]
    async fn a_blocking_hook_refuses_an_allowed_call() {
        let (decision, ran) = decide(
            RuleVerdict::Allow,
            &hook_set("exit 2"),
            &asker(true),
            "bash",
            &json!({}),
        )
        .await;
        assert!(matches!(decision, Decision::Blocked { by: "hook", .. }));
        assert_eq!(ran, vec!["gate".to_string()]);
    }

    fn facts(needs_permission: bool, asks_every_time: bool, is_always_approved: bool) -> GateFacts {
        GateFacts {
            needs_permission,
            asks_every_time,
            is_always_approved,
        }
    }

    #[test]
    fn a_blocked_decision_refuses_whatever_the_ladder_says() {
        let gate = CallGate::classify(
            Decision::Blocked {
                by: "rule",
                rule: "R0".into(),
                why: "never".into(),
            },
            facts(false, false, true),
        );
        assert!(
            matches!(gate, CallGate::Refuse(Refusal { by: "rule", ref rule, .. }) if rule == "R0")
        );
    }

    #[test]
    fn an_unanswerable_decision_refuses() {
        let gate = CallGate::classify(
            Decision::Unanswerable {
                rule: "R1".into(),
                why: "sends mail".into(),
            },
            facts(true, false, false),
        );
        assert!(matches!(gate, CallGate::Refuse(Refusal { by: "rule", .. })));
    }

    #[test]
    fn an_asking_rule_shows_a_card_even_when_the_scope_is_always_approved() {
        let gate = CallGate::classify(Decision::Proceed(ask()), facts(false, false, true));
        assert!(matches!(gate, CallGate::Ask { remember: true, .. }));
    }

    #[test]
    fn a_parked_call_shows_a_card_until_the_scope_is_always_approved() {
        let asks = CallGate::classify(
            Decision::Proceed(RuleVerdict::Allow),
            facts(true, false, false),
        );
        assert!(matches!(asks, CallGate::Ask { remember: true, .. }));
        let runs = CallGate::classify(
            Decision::Proceed(RuleVerdict::Allow),
            facts(true, false, true),
        );
        assert_eq!(runs, CallGate::Run);
    }

    #[test]
    fn a_call_that_asks_every_time_never_remembers_and_ignores_a_standing_answer() {
        let gate = CallGate::classify(
            Decision::Proceed(RuleVerdict::Allow),
            facts(true, true, true),
        );
        assert!(matches!(
            gate,
            CallGate::Ask {
                remember: false,
                ..
            }
        ));
    }

    #[test]
    fn an_allowed_call_that_the_ladder_does_not_park_runs() {
        let gate = CallGate::classify(
            Decision::Proceed(RuleVerdict::Allow),
            facts(false, false, false),
        );
        assert_eq!(gate, CallGate::Run);
    }

    #[tokio::test]
    async fn no_hooks_and_an_allowing_rule_proceeds() {
        let flag = RuleVerdict::Flag {
            rule: "F".into(),
            why: "noted".into(),
        };
        let (decision, ran) = decide(
            flag.clone(),
            &HookSet::default(),
            &asker(false),
            "bash",
            &json!({}),
        )
        .await;
        assert_eq!(decision, Decision::Proceed(flag));
        assert!(ran.is_empty());
    }
}
