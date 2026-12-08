use std::collections::HashSet;

use serde_json::{json, Value};

/// The tool groups the classifier may name for a task (WHK-1784). The read
/// group is always on, so the classifier never names it. Each other group maps
/// to a set of built-in tools.
pub const EDIT: &str = "edit";
pub const SHELL: &str = "shell";

/// The built-in tools that change or create a file. These are the write tools
/// that are not a command tool.
const EDIT_TOOLS: [&str; 2] = ["write_file", "edit_file"];

/// The read group: every built-in read tool. A read is free and almost every
/// task reads, so this group is always in scope.
pub fn read_group() -> HashSet<String> {
    whelk_tools::read_tools()
        .iter()
        .map(|tool| tool.name().to_string())
        .collect()
}

/// The edit group: the file-write tools.
pub fn edit_group() -> HashSet<String> {
    EDIT_TOOLS.iter().map(|name| name.to_string()).collect()
}

/// The shell group: the command tools. These are the write tools that are not
/// in the edit group, so a bash, run or job-start tool.
pub fn shell_group() -> HashSet<String> {
    let edit = edit_group();
    whelk_tools::write_tools()
        .iter()
        .map(|tool| tool.name().to_string())
        .filter(|name| !edit.contains(name))
        .collect()
}

/// The classifier prompt. It names the groups and asks for a JSON array of the
/// groups the task needs. The user message is the task prompt.
pub fn classifier_messages(prompt: &str) -> Vec<Value> {
    let system = "You choose the tool groups an assistant needs for one task. \
        The groups are: \"edit\" to change or create files, and \"shell\" to run commands, tests or builds. \
        A read group is always on, so never name it. \
        Reply with only a JSON array of the group names the task needs. \
        Name a group only when the task needs it. \
        Reply with [] for a task that only reads.";
    vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": prompt }),
    ]
}

/// Read the groups out of the classifier reply. The reply holds a JSON array of
/// group names. The parser finds the array in the text, so a reply that wraps
/// the array in prose still parses. An unknown group name drops out.
pub fn parse_classes(content: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let (Some(start), Some(end)) = (content.find('['), content.rfind(']')) else {
        return out;
    };
    if end <= start {
        return out;
    }
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&content[start..=end]) else {
        return out;
    };
    for item in items {
        if let Some(name) = item.as_str() {
            let name = name.trim().to_ascii_lowercase();
            if name == EDIT || name == SHELL {
                out.insert(name);
            }
        }
    }
    out
}

/// The tool scope for a set of groups. The read group is always in the scope.
/// The edit group and the shell group join it when the task needs them.
pub fn scope_for_classes(classes: &HashSet<String>) -> HashSet<String> {
    let mut scope = read_group();
    if classes.contains(EDIT) {
        scope.extend(edit_group());
    }
    if classes.contains(SHELL) {
        scope.extend(shell_group());
    }
    scope
}

/// The derived scope for a classifier reply: parse the groups, then map them to
/// a tool set.
pub fn scope_for_reply(content: &str) -> HashSet<String> {
    scope_for_classes(&parse_classes(content))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_built_in_names() -> HashSet<String> {
        whelk_tools::read_tools()
            .iter()
            .chain(whelk_tools::write_tools().iter())
            .map(|tool| tool.name().to_string())
            .collect()
    }

    #[test]
    fn the_edit_group_names_are_real_built_in_tools() {
        let all = all_built_in_names();
        for name in EDIT_TOOLS {
            assert!(all.contains(name), "{name} is not a built-in tool");
        }
    }

    #[test]
    fn the_read_group_is_the_floor_of_every_scope() {
        let read = read_group();
        assert!(read.contains("read_file"));
        assert!(read.contains("list_capabilities"));
        let empty = scope_for_classes(&HashSet::new());
        assert_eq!(empty, read, "no group named means the read group only");
    }

    #[test]
    fn the_edit_group_adds_only_the_file_write_tools() {
        let scope = scope_for_classes(&HashSet::from([EDIT.to_string()]));
        assert!(scope.contains("edit_file"));
        assert!(scope.contains("write_file"));
        assert!(
            !scope.contains("bash"),
            "edit alone does not add a command tool"
        );
    }

    #[test]
    fn the_shell_group_adds_the_command_tools_not_the_edit_tools() {
        let scope = scope_for_classes(&HashSet::from([SHELL.to_string()]));
        assert!(scope.contains("bash"));
        assert!(scope.contains("run_tests"));
        assert!(
            !scope.contains("edit_file"),
            "shell alone does not add a file-write tool"
        );
    }

    #[test]
    fn a_reply_with_both_groups_scopes_to_both() {
        let scope = scope_for_reply("[\"edit\", \"shell\"]");
        assert!(scope.contains("edit_file"));
        assert!(scope.contains("bash"));
        assert!(scope.contains("read_file"));
    }

    #[test]
    fn a_reply_wrapped_in_prose_still_parses() {
        let classes = parse_classes("The task needs [\"edit\"] to work.");
        assert_eq!(classes, HashSet::from([EDIT.to_string()]));
    }

    #[test]
    fn an_empty_array_is_a_read_only_task() {
        assert!(parse_classes("[]").is_empty());
        assert_eq!(scope_for_reply("[]"), read_group());
    }

    #[test]
    fn an_unknown_group_name_drops_out() {
        assert!(parse_classes("[\"network\", \"paint\"]").is_empty());
    }

    #[test]
    fn a_reply_with_no_array_gives_no_groups() {
        assert!(parse_classes("I need to edit and run the file.").is_empty());
    }
}
