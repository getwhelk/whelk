use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize, uniffi::Enum)]
pub enum ComposerInput {
    Message,
    Loop {
        command: LoopCommand,
    },
    Stop,
    Model {
        model: String,
    },
    Spend,
    Folder {
        action: FolderAction,
    },
    Net {
        action: NetAction,
    },
    Invalid {
        refusal: CommandRefusal,
        args: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum FolderAction {
    Add { path: String },
    List,
    Forget { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum NetAction {
    Status,
    Join,
    Leave,
    Open,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, uniffi::Enum)]
pub enum CommandRefusal {
    UnknownCommand,
    UnknownFlag,
    FlagNeedsValue,
    IterationsOutOfRange,
    SpendNotAnAmount,
    PromptRequired,
    UnclosedQuote,
    TakesNoArguments,
    ModelRequired,
    FolderNameRequired,
    UnknownFolderAction,
    UnknownNetAction,
}

#[uniffi::export]
pub fn command_refusal_key(refusal: CommandRefusal) -> String {
    match refusal {
        CommandRefusal::UnknownCommand => "unknown_command",
        CommandRefusal::UnknownFlag => "unknown_flag",
        CommandRefusal::FlagNeedsValue => "flag_needs_value",
        CommandRefusal::IterationsOutOfRange => "iterations_out_of_range",
        CommandRefusal::SpendNotAnAmount => "spend_not_an_amount",
        CommandRefusal::PromptRequired => "prompt_required",
        CommandRefusal::UnclosedQuote => "unclosed_quote",
        CommandRefusal::TakesNoArguments => "takes_no_arguments",
        CommandRefusal::ModelRequired => "model_required",
        CommandRefusal::FolderNameRequired => "folder_name_required",
        CommandRefusal::UnknownFolderAction => "unknown_folder_action",
        CommandRefusal::UnknownNetAction => "unknown_net_action",
    }
    .to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, uniffi::Record)]
pub struct LoopCommand {
    pub prompt: String,
    pub max_iterations: u32,
    pub done_marker: Option<String>,
    pub max_spend_micros: u64,
}

pub const DEFAULT_MAX_ITERATIONS: u32 = 10;

const MAX_ITERATIONS: u32 = 1000;

const MAX_SPEND_MICROS: u64 = 1_000_000 * 1_000_000;

#[uniffi::export]
pub fn parse_command(text: &str) -> ComposerInput {
    let trimmed = text.trim_start();
    let Some(rest) = trimmed.strip_prefix('/') else {
        return ComposerInput::Message;
    };
    let (name, remainder) = split_first_word(rest);
    if name.is_empty() || !is_bare_word(name) {
        return ComposerInput::Message;
    }
    match name {
        "loop" => parse_loop(remainder),
        "stop" => no_arguments(ComposerInput::Stop, "stop", remainder),
        "spend" => no_arguments(ComposerInput::Spend, "spend", remainder),
        "model" => parse_model(remainder),
        "folder" => parse_folder(remainder),
        "net" => parse_net(remainder),
        other => invalid(CommandRefusal::UnknownCommand, vec![other.to_string()]),
    }
}

fn no_arguments(input: ComposerInput, name: &str, rest: &str) -> ComposerInput {
    if rest.trim().is_empty() {
        input
    } else {
        invalid(CommandRefusal::TakesNoArguments, vec![name.to_string()])
    }
}

fn parse_net(rest: &str) -> ComposerInput {
    match rest.trim() {
        "" | "status" => ComposerInput::Net {
            action: NetAction::Status,
        },
        "join" => ComposerInput::Net {
            action: NetAction::Join,
        },
        "leave" => ComposerInput::Net {
            action: NetAction::Leave,
        },
        "open" => ComposerInput::Net {
            action: NetAction::Open,
        },
        other => invalid(CommandRefusal::UnknownNetAction, vec![other.to_string()]),
    }
}

fn parse_model(rest: &str) -> ComposerInput {
    let model = rest.trim();
    if model.is_empty() {
        return invalid(CommandRefusal::ModelRequired, Vec::new());
    }
    ComposerInput::Model {
        model: model.to_string(),
    }
}

fn parse_folder(rest: &str) -> ComposerInput {
    let (action, remainder) = split_first_word(rest);
    match action {
        "" | "list" => ComposerInput::Folder {
            action: FolderAction::List,
        },
        "add" => ComposerInput::Folder {
            action: FolderAction::Add {
                path: remainder.trim().to_string(),
            },
        },
        "forget" => {
            let name = remainder.trim();
            if name.is_empty() {
                invalid(CommandRefusal::FolderNameRequired, Vec::new())
            } else {
                ComposerInput::Folder {
                    action: FolderAction::Forget {
                        name: name.to_string(),
                    },
                }
            }
        }
        other => invalid(CommandRefusal::UnknownFolderAction, vec![other.to_string()]),
    }
}

fn is_bare_word(word: &str) -> bool {
    !word.is_empty()
        && word.starts_with(|c: char| c.is_ascii_alphabetic())
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn split_first_word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    match text.find(char::is_whitespace) {
        Some(at) => (&text[..at], &text[at..]),
        None => (text, ""),
    }
}

fn parse_loop(rest: &str) -> ComposerInput {
    let mut max_iterations = DEFAULT_MAX_ITERATIONS;
    let mut done_marker = None;
    let mut max_spend_micros = 0u64;
    let mut remainder = rest.trim_start();

    while let Some(after_dashes) = remainder.strip_prefix("--") {
        let (flag, tail) = split_first_word(after_dashes);
        let (value, next) = match take_value(tail) {
            Ok(pair) => pair,
            Err(()) => return invalid(CommandRefusal::UnclosedQuote, vec![flag.to_string()]),
        };
        if value.is_empty() {
            return invalid(CommandRefusal::FlagNeedsValue, vec![flag.to_string()]);
        }
        match flag {
            "iterations" => match value.parse::<u32>() {
                Ok(n) if (1..=MAX_ITERATIONS).contains(&n) => max_iterations = n,
                _ => {
                    return invalid(
                        CommandRefusal::IterationsOutOfRange,
                        vec![value.clone(), MAX_ITERATIONS.to_string()],
                    )
                }
            },
            "until" => done_marker = Some(value.clone()),
            "spend" => match parse_spend(&value) {
                Some(micros) => max_spend_micros = micros,
                None => return invalid(CommandRefusal::SpendNotAnAmount, vec![value.clone()]),
            },
            other => return invalid(CommandRefusal::UnknownFlag, vec![other.to_string()]),
        }
        remainder = next.trim_start();
    }

    let prompt = remainder.trim();
    if prompt.is_empty() {
        return invalid(CommandRefusal::PromptRequired, Vec::new());
    }

    ComposerInput::Loop {
        command: LoopCommand {
            prompt: prompt.to_string(),
            max_iterations,
            done_marker,
            max_spend_micros,
        },
    }
}

fn invalid(refusal: CommandRefusal, args: Vec<String>) -> ComposerInput {
    ComposerInput::Invalid { refusal, args }
}

fn take_value(tail: &str) -> Result<(String, &str), ()> {
    let tail = tail.trim_start();
    let Some(rest) = tail.strip_prefix('"') else {
        let (value, next) = split_first_word(tail);
        return Ok((value.to_string(), next));
    };
    match rest.find('"') {
        Some(end) => Ok((rest[..end].to_string(), &rest[end + 1..])),
        None => Err(()),
    }
}

fn parse_spend(value: &str) -> Option<u64> {
    let (whole, fraction) = match value.split_once('.') {
        Some((w, f)) => (w, f),
        None => (value, ""),
    };
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    if !whole.chars().all(|c| c.is_ascii_digit())
        || !fraction.chars().all(|c| c.is_ascii_digit())
        || fraction.len() > 6
    {
        return None;
    }
    let whole: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let mut micros_fraction = fraction.to_string();
    while micros_fraction.len() < 6 {
        micros_fraction.push('0');
    }
    let fraction: u64 = if micros_fraction.is_empty() {
        0
    } else {
        micros_fraction.parse().ok()?
    };
    let micros = whole.checked_mul(1_000_000)?.checked_add(fraction)?;
    (micros <= MAX_SPEND_MICROS).then_some(micros)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loop_command(text: &str) -> LoopCommand {
        match parse_command(text) {
            ComposerInput::Loop { command } => command,
            other => panic!("expected a loop, got {other:?}"),
        }
    }

    fn refusal(text: &str) -> (CommandRefusal, Vec<String>) {
        match parse_command(text) {
            ComposerInput::Invalid { refusal, args } => (refusal, args),
            other => panic!("expected invalid, got {other:?}"),
        }
    }

    #[test]
    fn ordinary_text_is_a_message() {
        assert_eq!(
            parse_command("fix the failing tests"),
            ComposerInput::Message
        );
        assert_eq!(parse_command(""), ComposerInput::Message);
    }

    #[test]
    fn a_path_is_a_message() {
        assert_eq!(parse_command("/usr/bin/env python"), ComposerInput::Message);
        assert_eq!(
            parse_command("/2 of the tests fail"),
            ComposerInput::Message
        );
        assert_eq!(parse_command("/"), ComposerInput::Message);
    }

    #[test]
    fn an_unknown_command_says_so() {
        let (refusal, args) = refusal("/lop fix the tests");
        assert_eq!(refusal, CommandRefusal::UnknownCommand);
        assert_eq!(
            args,
            vec!["lop".to_string()],
            "the name is the client's to quote"
        );
    }

    #[test]
    fn every_refusal_has_a_stable_key() {
        let keys = [
            CommandRefusal::UnknownCommand,
            CommandRefusal::UnknownFlag,
            CommandRefusal::FlagNeedsValue,
            CommandRefusal::IterationsOutOfRange,
            CommandRefusal::SpendNotAnAmount,
            CommandRefusal::PromptRequired,
            CommandRefusal::UnclosedQuote,
            CommandRefusal::TakesNoArguments,
            CommandRefusal::ModelRequired,
        ]
        .map(command_refusal_key);
        let unique: std::collections::HashSet<&String> = keys.iter().collect();
        assert_eq!(
            unique.len(),
            keys.len(),
            "two refusals sharing a key render alike"
        );
        assert!(keys.iter().all(|k| !k.is_empty()));
    }

    #[test]
    fn a_bare_loop_takes_the_default_budget_and_no_paid_calls() {
        let command = loop_command("/loop keep fixing the failing tests");
        assert_eq!(command.prompt, "keep fixing the failing tests");
        assert_eq!(command.max_iterations, DEFAULT_MAX_ITERATIONS);
        assert_eq!(command.done_marker, None);
        assert_eq!(
            command.max_spend_micros, 0,
            "no paid calls is the default, and there is no value meaning unlimited"
        );
    }

    #[test]
    fn flags_are_read_and_the_rest_is_the_prompt() {
        let command =
            loop_command("/loop --iterations 3 --until <<DONE>> --spend 2.50 fix the tests");
        assert_eq!(command.prompt, "fix the tests");
        assert_eq!(command.max_iterations, 3);
        assert_eq!(command.done_marker.as_deref(), Some("<<DONE>>"));
        assert_eq!(command.max_spend_micros, 2_500_000);
    }

    #[test]
    fn a_prompt_may_contain_dashes() {
        let command = loop_command("/loop run cargo test --all-features until it passes");
        assert_eq!(
            command.prompt,
            "run cargo test --all-features until it passes"
        );
    }

    #[test]
    fn an_amount_becomes_exact_millionths() {
        assert_eq!(
            loop_command("/loop --spend 0.1 go").max_spend_micros,
            100_000
        );
        assert_eq!(
            loop_command("/loop --spend 1 go").max_spend_micros,
            1_000_000
        );
        assert_eq!(
            loop_command("/loop --spend 0.000001 go").max_spend_micros,
            1
        );
        assert_eq!(loop_command("/loop --spend 0 go").max_spend_micros, 0);
    }

    #[test]
    fn an_amount_with_a_symbol_is_refused() {
        for line in [
            "/loop --spend $2.50 go",
            "/loop --spend two go",
            "/loop --spend 1.2345678 go",
        ] {
            assert_eq!(refusal(line).0, CommandRefusal::SpendNotAnAmount, "{line}");
        }
    }

    #[test]
    fn an_absurd_amount_is_refused_rather_than_carried() {
        assert_eq!(
            refusal("/loop --spend 18446744073709 go").0,
            CommandRefusal::SpendNotAnAmount
        );
        assert_eq!(
            loop_command("/loop --spend 1000000 go").max_spend_micros,
            1_000_000_000_000
        );
    }

    #[test]
    fn an_iteration_count_outside_the_hub_bound_is_refused_here() {
        assert_eq!(
            refusal("/loop --iterations 0 go").0,
            CommandRefusal::IterationsOutOfRange
        );
        assert_eq!(
            refusal("/loop --iterations 1001 go").0,
            CommandRefusal::IterationsOutOfRange
        );
        assert_eq!(
            refusal("/loop --iterations many go").0,
            CommandRefusal::IterationsOutOfRange
        );
        assert_eq!(
            loop_command("/loop --iterations 250 go").max_iterations,
            250
        );
        assert_eq!(
            loop_command("/loop --iterations 1000 go").max_iterations,
            1000
        );
    }

    #[test]
    fn a_quoted_value_keeps_its_spaces() {
        let command = loop_command(r#"/loop --until "all tests pass" fix the tests"#);
        assert_eq!(command.done_marker.as_deref(), Some("all tests pass"));
        assert_eq!(command.prompt, "fix the tests");
    }

    #[test]
    fn an_unclosed_quote_is_refused() {
        let (refusal, args) = refusal(r#"/loop --until "all tests pass fix it"#);
        assert_eq!(refusal, CommandRefusal::UnclosedQuote);
        assert_eq!(args, vec!["until".to_string()]);
    }

    #[test]
    fn an_unknown_flag_names_the_one_that_was_typed() {
        let (refusal, args) = refusal("/loop --budget 5 go");
        assert_eq!(refusal, CommandRefusal::UnknownFlag);
        assert_eq!(args, vec!["budget".to_string()]);
    }

    #[test]
    fn a_loop_needs_a_prompt() {
        assert_eq!(refusal("/loop").0, CommandRefusal::PromptRequired);
        assert_eq!(
            refusal("/loop --iterations 5").0,
            CommandRefusal::PromptRequired
        );
    }

    #[test]
    fn a_flag_without_a_value_says_which_one() {
        let (refusal, args) = refusal("/loop --spend");
        assert_eq!(refusal, CommandRefusal::FlagNeedsValue);
        assert_eq!(args, vec!["spend".to_string()]);
    }

    #[test]
    fn stop_and_spend_take_nothing() {
        assert_eq!(parse_command("/stop"), ComposerInput::Stop);
        assert_eq!(parse_command("/spend"), ComposerInput::Spend);
        assert_eq!(parse_command("  /stop  "), ComposerInput::Stop);
    }

    #[test]
    fn an_argument_to_a_command_that_takes_none_is_refused() {
        let (reason, args) = refusal("/stop now");
        assert_eq!(reason, CommandRefusal::TakesNoArguments);
        assert_eq!(args, vec!["stop".to_string()]);
        assert_eq!(
            refusal("/spend last week").0,
            CommandRefusal::TakesNoArguments
        );
    }

    #[test]
    fn a_model_id_is_taken_whole() {
        match parse_command("/model qwen3-coder:30b-a3b") {
            ComposerInput::Model { model } => assert_eq!(model, "qwen3-coder:30b-a3b"),
            other => panic!("expected a model, got {other:?}"),
        }
        match parse_command("/model  Meta Llama 3.3 70B  ") {
            ComposerInput::Model { model } => assert_eq!(model, "Meta Llama 3.3 70B"),
            other => panic!("expected a model, got {other:?}"),
        }
    }

    #[test]
    fn a_model_needs_an_id() {
        assert_eq!(refusal("/model").0, CommandRefusal::ModelRequired);
        assert_eq!(refusal("/model   ").0, CommandRefusal::ModelRequired);
    }

    #[test]
    fn leading_whitespace_does_not_hide_a_command() {
        assert_eq!(loop_command("   /loop go").prompt, "go");
    }
}

#[uniffi::export]
pub fn lands_in_a_conversation(configured: bool, conversation_count: u32) -> bool {
    configured && conversation_count == 0
}

#[cfg(test)]
mod first_run_tests {
    use super::lands_in_a_conversation;

    #[test]
    fn a_configured_flow_on_an_empty_record_opens_one() {
        assert!(lands_in_a_conversation(true, 0));
    }

    #[test]
    fn a_flow_that_configured_nothing_opens_none() {
        assert!(!lands_in_a_conversation(false, 0));
    }

    #[test]
    fn a_record_that_already_holds_conversations_is_left_alone() {
        assert!(!lands_in_a_conversation(true, 1));
        assert!(!lands_in_a_conversation(true, 42));
    }

    #[test]
    fn neither_condition_on_its_own_is_enough() {
        assert!(!lands_in_a_conversation(false, 1));
    }
}

#[cfg(test)]
mod folder_command_tests {
    use super::*;

    fn folder(text: &str) -> FolderAction {
        match parse_command(text) {
            ComposerInput::Folder { action } => action,
            other => panic!("expected a folder command, got {other:?}"),
        }
    }

    #[test]
    fn a_bare_folder_command_lists() {
        assert_eq!(folder("/folder"), FolderAction::List);
        assert_eq!(folder("/folder list"), FolderAction::List);
        assert_eq!(folder("  /folder   "), FolderAction::List);
    }

    #[test]
    fn add_carries_the_path_a_desktop_typed() {
        assert_eq!(
            folder("/folder add /home/alice/notes"),
            FolderAction::Add {
                path: "/home/alice/notes".to_string()
            }
        );
    }

    #[test]
    fn add_with_no_path_is_the_platform_picker() {
        assert_eq!(
            folder("/folder add"),
            FolderAction::Add {
                path: String::new()
            }
        );
    }

    #[test]
    fn forget_takes_the_name_it_is_listed_under() {
        assert_eq!(
            folder("/folder forget notes"),
            FolderAction::Forget {
                name: "notes".to_string()
            }
        );
    }

    #[test]
    fn forget_with_no_name_is_refused_in_its_own_words() {
        match parse_command("/folder forget") {
            ComposerInput::Invalid { refusal, args } => {
                assert_eq!(refusal, CommandRefusal::FolderNameRequired);
                assert!(args.is_empty());
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_action_is_refused_and_names_itself() {
        match parse_command("/folder frobnicate x") {
            ComposerInput::Invalid { refusal, args } => {
                assert_eq!(refusal, CommandRefusal::UnknownFolderAction);
                assert_eq!(args, vec!["frobnicate".to_string()]);
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn the_new_refusals_have_keys() {
        assert_eq!(
            command_refusal_key(CommandRefusal::FolderNameRequired),
            "folder_name_required"
        );
        assert_eq!(
            command_refusal_key(CommandRefusal::UnknownFolderAction),
            "unknown_folder_action"
        );
    }
}

#[cfg(test)]
mod net_command_tests {
    use super::*;

    #[test]
    fn net_with_no_argument_asks_where_this_device_stands() {
        assert_eq!(
            parse_command("/net"),
            ComposerInput::Net {
                action: NetAction::Status
            }
        );
    }

    #[test]
    fn open_asks_the_router_to_forward_the_port() {
        assert_eq!(
            parse_command("/net open"),
            ComposerInput::Net {
                action: NetAction::Open
            }
        );
    }

    #[test]
    fn join_and_leave_are_the_two_things_a_person_can_do() {
        assert_eq!(
            parse_command("/net join"),
            ComposerInput::Net {
                action: NetAction::Join
            }
        );
        assert_eq!(
            parse_command("/net leave"),
            ComposerInput::Net {
                action: NetAction::Leave
            }
        );
    }

    #[test]
    fn an_action_nobody_offers_is_refused_by_name() {
        assert_eq!(
            parse_command("/net sideways"),
            ComposerInput::Invalid {
                refusal: CommandRefusal::UnknownNetAction,
                args: vec!["sideways".to_string()],
            }
        );
    }
}
