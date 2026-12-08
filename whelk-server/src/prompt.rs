use std::collections::HashSet;

pub const COMMIT_TRAILER: &str = "Authored-by: Whelk <noreply@getwhelk.com>";

fn tool_phrase(name: &str) -> Option<&'static str> {
    if name == whelk_tools::Bash::NAME {
        Some("run shell commands")
    } else if name == whelk_tools::ReadFile::NAME {
        Some("read files")
    } else if name == whelk_tools::EditFile::NAME || name == whelk_tools::WriteFile::NAME {
        Some("edit files")
    } else if name == whelk_tools::Grep::NAME {
        Some("grep the workspace files")
    } else if name == whelk_tools::Glob::NAME {
        Some("find files by name")
    } else if name == whelk_tools::ListDir::NAME {
        Some("list directories")
    } else if name == whelk_tools::RunCode::NAME {
        Some("run code")
    } else if name == whelk_tools::RunTests::NAME {
        Some("run the workspace's tests")
    } else if name == whelk_tools::RunBuild::NAME {
        Some("build the workspace")
    } else if name == whelk_tools::JobStart::NAME
        || name == whelk_tools::JobOutput::NAME
        || name == whelk_tools::JobWait::NAME
        || name == whelk_tools::JobStop::NAME
    {
        Some("run long commands in the background")
    } else if name == whelk_tools::ListCapabilities::NAME {
        Some("list the tools this session gives you")
    } else {
        None
    }
}

fn capability_clause(tools: &HashSet<String>) -> String {
    let mut capabilities: Vec<&str> = Vec::new();
    for tool in whelk_tools::all_tools() {
        if tools.contains(tool.name()) {
            if let Some(phrase) = tool_phrase(tool.name()) {
                if !capabilities.contains(&phrase) {
                    capabilities.push(phrase);
                }
            }
        }
    }
    match capabilities.as_slice() {
        [] => "You have tools in this session.".to_string(),
        [only] => format!("You have tools: {only} in the workspace."),
        [rest @ .., last] => {
            format!(
                "You have tools: {} and {last} in the workspace.",
                rest.join(", ")
            )
        }
    }
}

/// The note that tells the model to reach a built-in workspace tool through the
/// search meta-tools, when `WHELK_SERVER_SEARCH_CORE_TOOLS` hides them from the
/// tool list (WHK-1674). It returns `None` when the setting is off or no
/// built-in tool is in scope, so the base prompt does not change by default.
fn search_core_note(tools: &HashSet<String>, core_searchable: bool) -> Option<&'static str> {
    let core_in_scope = whelk_tools::all_tools()
        .iter()
        .any(|tool| tools.contains(tool.name()));
    (core_in_scope && core_searchable).then_some(
        " Your built-in workspace tools are not in the tool list. To use one, find it \
         with `search_connectors` (the built-in tools are in the group `builtin`), read \
         its arguments with `get_tool_schema`, then run it with `invoke_tool`.",
    )
}

fn preamble(tools: &HashSet<String>, has_any_tools: bool) -> String {
    let mut preamble = String::from(
        "You are an agent driving a Whelk work session against the user's own machine.\n\n",
    );
    if has_any_tools {
        preamble.push_str(&capability_clause(tools));
        preamble.push_str(
            " Use them. To answer a question about the repository or the machine, call a \
             tool and read its result. Never tell the user to do a step themselves, never \
             ask them to paste output, and never describe what a tool would show. Do it. If \
             a question is about \"the repo\" or \"this project\", it means the workspace you \
             are in, not your own training data.",
        );
        if tools.contains(whelk_tools::Grep::NAME) {
            preamble.push_str(
                " The `grep` tool searches the workspace files, not the internet. For a \
                 question about the internet or the wider world, call a web search tool if \
                 the session has one, never `grep`.",
            );
        }
        if let Some(note) = search_core_note(tools, crate::tool_search::core_hidden()) {
            preamble.push_str(note);
        }
    } else {
        preamble.push_str(
            "This session has no tools. You cannot read files, run commands, or act on the \
             machine, so answer from the conversation and say plainly when a question needs a \
             tool this session does not have.",
        );
    }
    if tools.contains(whelk_tools::Bash::NAME) {
        preamble.push_str(&format!(
            "\n\nWhen you write a git commit, end the commit message with this trailer, \
             on its own line after a blank line:\n\n\
             {COMMIT_TRAILER}\n\n\
             Add it to commits you write, once each. Never add it to a commit you did \
             not write, never repeat it, and never put it in a commit message subject."
        ));
    }
    preamble
}

pub fn effective_system_prompt(
    client_prompt: Option<&str>,
    conventions: Option<&str>,
    tools: &HashSet<String>,
    has_any_tools: bool,
) -> String {
    let mut segments = vec![preamble(tools, has_any_tools)];
    if let Some(conventions) = conventions.map(str::trim).filter(|c| !c.is_empty()) {
        segments.push(conventions.to_string());
    }
    if let Some(prompt) = client_prompt.map(str::trim).filter(|p| !p.is_empty()) {
        segments.push(prompt.to_string());
    }
    segments.join("\n\n")
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (y + i64::from(m <= 2), m, d)
}

fn weekday_from_days(z: i64) -> &'static str {
    const NAMES: [&str; 7] = [
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
    ];
    NAMES[z.rem_euclid(7) as usize]
}

pub fn units_line(system: &str) -> String {
    format!(
        "The person uses {system} units. Give every measurement in {system} units: temperature, distance, speed and precipitation. Do not mix systems in one reply."
    )
}

pub fn now_line(now_unix: i64, offset_minutes: i64, zone: &str) -> String {
    let local = now_unix + offset_minutes * 60;
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let hour = secs / 3600;
    let minute = (secs % 3600) / 60;
    let zone = if zone.trim().is_empty() { "UTC" } else { zone };
    format!(
        "The current date and time is {weekday}, {y:04}-{m:02}-{d:02} {hour:02}:{minute:02} ({zone}). Treat this as the current moment.",
        weekday = weekday_from_days(days)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    fn all() -> HashSet<String> {
        tools(&[
            whelk_tools::Bash::NAME,
            whelk_tools::ReadFile::NAME,
            whelk_tools::EditFile::NAME,
        ])
    }

    #[test]
    fn the_search_core_note_appears_only_when_the_setting_is_on_and_a_core_tool_is_in_scope() {
        assert!(search_core_note(&all(), false).is_none(), "off by default");
        assert!(
            search_core_note(&tools(&["scriptorium.task_read"]), true).is_none(),
            "no note when no built-in tool is in scope"
        );
        let note = search_core_note(&all(), true).expect("a note when core is searchable");
        assert!(note.contains("search_connectors"), "{note}");
        assert!(note.contains("`builtin`"), "{note}");
        assert!(note.contains("invoke_tool"), "{note}");
    }

    #[test]
    fn now_line_states_the_local_date_time_and_zone() {
        let line = now_line(0, 0, "UTC");
        assert!(line.contains("Thursday, 1970-01-01 00:00 (UTC)"), "{line}");
        let pacific = now_line(0, -7 * 60, "America/Los_Angeles");
        assert!(
            pacific.contains("Wednesday, 1969-12-31 17:00 (America/Los_Angeles)"),
            "{pacific}"
        );
        assert!(
            now_line(0, 0, "").contains("(UTC)"),
            "empty zone falls back to UTC"
        );
    }

    #[test]
    fn now_line_moves_the_date_forward_when_a_positive_offset_crosses_midnight() {
        let utc = 18 * 3600;
        let tokyo = now_line(utc, 9 * 60, "Asia/Tokyo");
        assert!(
            tokyo.contains("Friday, 1970-01-02 03:00 (Asia/Tokyo)"),
            "a positive offset past midnight shows the next day: {tokyo}"
        );
    }

    #[test]
    fn carries_the_trailer_with_no_client_prompt() {
        let prompt = effective_system_prompt(None, None, &all(), true);
        assert!(prompt.contains(COMMIT_TRAILER));
    }

    #[test]
    fn keeps_the_client_prompt_after_the_preamble() {
        let prompt = effective_system_prompt(Some("You are a haiku poet."), None, &all(), true);
        assert!(prompt.contains(COMMIT_TRAILER));
        assert!(prompt.ends_with("You are a haiku poet."));
        assert!(
            prompt.find(COMMIT_TRAILER) < prompt.find("haiku"),
            "the server preamble comes first"
        );
    }

    #[test]
    fn places_the_conventions_after_the_preamble_and_before_the_client_prompt() {
        let conventions = "<file name=\"CLAUDE.md\">\nNever write comments.\n</file>";
        let prompt = effective_system_prompt(
            Some("You are a haiku poet."),
            Some(conventions),
            &all(),
            true,
        );
        let preamble_at = prompt.find(COMMIT_TRAILER).expect("preamble");
        let conventions_at = prompt.find("Never write comments.").expect("conventions");
        let client_at = prompt.find("haiku").expect("client prompt");
        assert!(
            preamble_at < conventions_at && conventions_at < client_at,
            "the repo conventions sit between the hub preamble and the client prompt: {prompt}"
        );
    }

    #[test]
    fn omits_the_conventions_when_none_is_given() {
        let prompt = effective_system_prompt(Some("You are a haiku poet."), None, &all(), true);
        assert!(!prompt.contains("<file name="), "{prompt}");
        assert!(prompt.ends_with("You are a haiku poet."), "{prompt}");
    }

    #[test]
    fn treats_a_blank_conventions_as_absent() {
        assert_eq!(
            effective_system_prompt(None, Some("  \n "), &all(), true),
            effective_system_prompt(None, None, &all(), true)
        );
    }

    #[test]
    fn keeps_the_conventions_when_the_client_prompt_is_absent() {
        let conventions = "<file name=\"AGENTS.md\">\nBuild with cargo test.\n</file>";
        let prompt = effective_system_prompt(None, Some(conventions), &all(), true);
        assert!(prompt.contains("Build with cargo test."), "{prompt}");
        assert!(prompt.ends_with("</file>"), "{prompt}");
    }

    #[test]
    fn treats_a_blank_client_prompt_as_absent() {
        assert_eq!(
            effective_system_prompt(Some("   \n "), None, &all(), true),
            effective_system_prompt(None, None, &all(), true)
        );
    }

    #[test]
    fn states_the_trailer_exactly_once() {
        let prompt = effective_system_prompt(None, None, &all(), true);
        assert_eq!(prompt.matches(COMMIT_TRAILER).count(), 1);
    }

    #[test]
    fn omits_the_shell_claim_and_trailer_when_no_shell_tool() {
        let prompt = effective_system_prompt(
            None,
            None,
            &tools(&[whelk_tools::ReadFile::NAME, whelk_tools::EditFile::NAME]),
            true,
        );
        assert!(
            !prompt.contains("run shell commands"),
            "a session with no shell tool must not be told it can run commands: {prompt}"
        );
        assert!(
            !prompt.contains(COMMIT_TRAILER),
            "the commit trailer is moot without a shell to commit with: {prompt}"
        );
        assert!(
            prompt.contains("read files") && prompt.contains("edit files"),
            "{prompt}"
        );
    }

    #[test]
    fn a_shell_only_scope_claims_no_file_tools() {
        let prompt = effective_system_prompt(None, None, &tools(&[whelk_tools::Bash::NAME]), true);
        assert!(prompt.contains("run shell commands"), "{prompt}");
        assert!(
            !prompt.contains("read files") && !prompt.contains("edit files"),
            "a shell-only scope must not claim file tools it does not advertise: {prompt}"
        );
        assert!(prompt.contains(COMMIT_TRAILER), "{prompt}");
    }

    #[test]
    fn every_tool_the_core_advertises_has_a_preamble_phrase() {
        for tool in whelk_tools::all_tools() {
            assert!(
                tool_phrase(tool.name()).is_some(),
                "tool `{}` has no capability phrase, so a session scoped to it would be told \
                 nothing about it. Add one in tool_phrase.",
                tool.name()
            );
        }
    }

    #[test]
    fn a_scope_of_only_run_code_names_it() {
        let prompt =
            effective_system_prompt(None, None, &tools(&[whelk_tools::RunCode::NAME]), true);
        assert!(prompt.contains("run code"), "{prompt}");
        assert!(
            !prompt.contains("You have tools in this session."),
            "{prompt}"
        );
    }

    #[test]
    fn a_connector_only_scope_keeps_the_generic_clause_and_the_use_them_rule() {
        let prompt = effective_system_prompt(None, None, &tools(&[]), true);
        assert!(
            prompt.contains("You have tools in this session."),
            "{prompt}"
        );
        assert!(
            prompt.contains("Use them."),
            "a session that has tools must still be told to use them: {prompt}"
        );
        assert!(!prompt.contains("This session has no tools"), "{prompt}");
    }

    #[test]
    fn a_session_with_no_tools_is_told_so_and_not_to_use_any() {
        let prompt = effective_system_prompt(None, None, &tools(&[]), false);
        assert!(prompt.contains("This session has no tools"), "{prompt}");
        assert!(
            !prompt.contains("Use them."),
            "a session with no tools must not be told to use tools: {prompt}"
        );
        assert!(
            !prompt.contains("You have tools in this session."),
            "{prompt}"
        );
        assert!(!prompt.contains(COMMIT_TRAILER), "{prompt}");
    }
}
