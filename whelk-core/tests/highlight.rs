use whelk_core::highlight::*;

fn kinds(code: &str, language: &str) -> Vec<(TokenKind, String)> {
    highlight(code.to_string(), Some(language.to_string()))
        .into_iter()
        .map(|token| (token.kind, token.text))
        .collect()
}

fn rebuilt(code: &str, language: Option<&str>) -> String {
    highlight(code.to_string(), language.map(String::from))
        .into_iter()
        .map(|token| token.text)
        .collect()
}

#[test]
fn nothing_is_ever_lost() {
    let samples = [
        ("swift", "let x = 1 // note\nstruct A {}\n"),
        ("python", "def f():\n    return \"a\\n\"  # done\n"),
        ("javascript", "const a = `t${b}`; /* c */ let n = 1.5e3;\n"),
        ("json", "{\"a\": [1, 2, null]}\n"),
        ("bash", "echo 'hi' # comment\nexport A=1\n"),
        ("rust", "fn main() { let s = \"x\"; } // end\n"),
        ("go", "func main() { s := `raw` }\n"),
        ("rust", "/* never closed"),
        ("rust", "\"never closed"),
        ("python", "\"\"\"never closed"),
        ("swift", ""),
        ("swift", "   \n\t  \n"),
        ("swift", "café := \"ünïcode 🐚\" // 🐚"),
        ("rust", "1_000_000.5e-3"),
    ];
    for (language, code) in samples {
        assert_eq!(
            rebuilt(code, Some(language)),
            code,
            "{language} lost or added characters"
        );
    }
    assert_eq!(
        rebuilt("anything at all", Some("brainfuck")),
        "anything at all"
    );
    assert_eq!(rebuilt("anything at all", None), "anything at all");
}

#[test]
fn an_unknown_language_is_one_plain_token() {
    let tokens = highlight("let x = 1".to_string(), Some("cobol".to_string()));
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0].kind, TokenKind::Plain);
    assert!(highlight(String::new(), None).is_empty());
}

#[test]
fn a_comment_runs_to_the_end_of_its_line() {
    let tokens = kinds("let a = 1 // note\nlet b = 2", "swift");
    assert!(tokens.contains(&(TokenKind::Comment, "// note".to_string())));
    assert!(tokens
        .iter()
        .any(|(kind, text)| *kind == TokenKind::Plain && text.starts_with('\n')));
}

#[test]
fn an_unterminated_block_comment_takes_the_rest() {
    let tokens = kinds("a /* b\nc", "rust");
    assert_eq!(tokens.last().expect("tokens").0, TokenKind::Comment);
    assert_eq!(tokens.last().expect("tokens").1, "/* b\nc");
}

#[test]
fn an_escaped_quote_stays_inside_the_string() {
    let tokens = kinds(r#"let s = "a\"b" ;"#, "swift");
    assert!(
        tokens.contains(&(TokenKind::Str, r#""a\"b""#.to_string())),
        "{tokens:?}"
    );
}

#[test]
fn an_unclosed_string_stops_at_its_line() {
    let tokens = kinds("let a = \"oops\nlet b = 2", "swift");
    assert_eq!(tokens[2].0, TokenKind::Str);
    assert_eq!(tokens[2].1, "\"oops");
    assert!(
        tokens
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Keyword && text == "let"),
        "the second line is still code: {tokens:?}"
    );
}

#[test]
fn a_triple_quoted_string_closes_on_three() {
    let tokens = kinds("x = \"\"\"a \" b\"\"\"\ny = 1", "python");
    assert!(
        tokens.contains(&(TokenKind::Str, "\"\"\"a \" b\"\"\"".to_string())),
        "{tokens:?}"
    );
    assert!(tokens.contains(&(TokenKind::Number, "1".to_string())));
}

#[test]
fn a_backtick_string_spans_lines() {
    let tokens = kinds("const a = `one\ntwo`;", "javascript");
    assert!(
        tokens.contains(&(TokenKind::Str, "`one\ntwo`".to_string())),
        "{tokens:?}"
    );
}

#[test]
fn a_quote_the_language_lacks_is_not_a_string() {
    let tokens = kinds("let c = 'a'", "swift");
    assert!(
        !tokens.iter().any(|(kind, _)| *kind == TokenKind::Str),
        "{tokens:?}"
    );
    let json = kinds("{\"a\": 1} // not a comment", "json");
    assert!(
        !json.iter().any(|(kind, _)| *kind == TokenKind::Comment),
        "{json:?}"
    );
}

#[test]
fn a_keyword_is_matched_whole_and_exactly() {
    let tokens = kinds("let letter = 1", "swift");
    assert!(tokens.contains(&(TokenKind::Keyword, "let".to_string())));
    assert!(
        !tokens.contains(&(TokenKind::Keyword, "letter".to_string())),
        "{tokens:?}"
    );
    assert!(kinds("self", "swift").contains(&(TokenKind::Keyword, "self".to_string())));
    assert!(kinds("Self", "swift").contains(&(TokenKind::Keyword, "Self".to_string())));
}

#[test]
fn a_capital_is_a_type_only_where_the_language_has_types() {
    assert!(kinds("Foo", "swift").contains(&(TokenKind::Type, "Foo".to_string())));
    assert!(
        !kinds("PATH", "bash")
            .iter()
            .any(|(kind, _)| *kind == TokenKind::Type),
        "shell has no types"
    );
}

#[test]
fn a_digit_inside_a_word_is_not_a_number() {
    let tokens = kinds("let utf8 = 1", "swift");
    assert!(
        !tokens
            .iter()
            .any(|(kind, text)| *kind == TokenKind::Number && text == "8"),
        "{tokens:?}"
    );
    assert!(tokens.contains(&(TokenKind::Number, "1".to_string())));
}

#[test]
fn a_number_takes_its_separators_and_its_exponent() {
    assert!(kinds("1_000", "rust").contains(&(TokenKind::Number, "1_000".to_string())));
    assert!(kinds("1.5e-3", "rust").contains(&(TokenKind::Number, "1.5e-3".to_string())));
    let range = kinds("1..2", "rust");
    assert!(
        range.contains(&(TokenKind::Number, "1".to_string())),
        "{range:?}"
    );
}

#[test]
fn every_alias_the_apple_client_had_is_here() {
    for tag in [
        "swift",
        "python",
        "py",
        "javascript",
        "js",
        "typescript",
        "ts",
        "tsx",
        "jsx",
        "json",
        "bash",
        "sh",
        "zsh",
        "shell",
        "rust",
        "rs",
        "go",
    ] {
        let tokens = highlight("let a = 1".to_string(), Some(tag.to_string()));
        assert!(
            tokens.len() > 1 || tokens.first().is_some_and(|t| t.kind != TokenKind::Plain),
            "{tag} produced no styling at all, so it is not recognized"
        );
    }
    assert_eq!(
        kinds("let a = 1", "Swift"),
        kinds("let a = 1", "swift"),
        "a fence tag is typed by a person"
    );
}

#[test]
fn a_go_raw_string_ends_at_its_backtick() {
    let tokens = kinds("s := `C:\\`\nt := 1", "go");
    assert!(
        tokens.contains(&(TokenKind::Str, "`C:\\`".to_string())),
        "the raw string must end at its own backtick: {tokens:?}"
    );
    assert!(
        tokens.contains(&(TokenKind::Number, "1".to_string())),
        "the block after it was swallowed: {tokens:?}"
    );
}

#[test]
fn a_javascript_template_literal_takes_escapes() {
    let tokens = kinds("const a = `x\\`y`;", "javascript");
    assert!(
        tokens.contains(&(TokenKind::Str, "`x\\`y`".to_string())),
        "an escaped backtick stays inside: {tokens:?}"
    );
}
