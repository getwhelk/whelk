pub fn expand_home(path: &str, home: Option<&str>) -> String {
    let Some(home) = home.filter(|it| !it.is_empty()) else {
        return path.to_string();
    };
    if path == "~" {
        return home.to_string();
    }
    match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", home.trim_end_matches('/')),
        None => path.to_string(),
    }
}

#[cfg(test)]
mod expand_home_tests {
    use super::*;

    #[test]
    fn a_typed_tilde_reaches_the_same_folder_on_both_clients() {
        assert_eq!(expand_home("~/src", Some("/home/d")), "/home/d/src");
        assert_eq!(expand_home("~", Some("/home/d")), "/home/d");
    }

    #[test]
    fn a_trailing_slash_on_home_does_not_double() {
        assert_eq!(expand_home("~/src", Some("/home/d/")), "/home/d/src");
        assert_eq!(expand_home("~/src", Some("/")), "/src");
    }

    #[test]
    fn a_path_without_a_tilde_is_left_exactly_as_typed() {
        assert_eq!(expand_home("/abs/src", Some("/home/d")), "/abs/src");
        assert_eq!(expand_home("rel/src", Some("/home/d")), "rel/src");
        assert_eq!(expand_home("", Some("/home/d")), "");
    }

    #[test]
    fn another_account_is_not_guessed_at() {
        assert_eq!(expand_home("~other/src", Some("/home/d")), "~other/src");
    }

    #[test]
    fn no_home_leaves_the_path_alone_rather_than_mangling_it() {
        assert_eq!(expand_home("~/src", None), "~/src");
        assert_eq!(expand_home("~/src", Some("")), "~/src");
        assert_eq!(expand_home("~", None), "~");
    }
}
