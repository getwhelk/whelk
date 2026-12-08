use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum TokenKind {
    Comment,
    Str,
    Number,
    Keyword,
    Type,
    Plain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, uniffi::Record)]
pub struct Token {
    pub text: String,
    pub kind: TokenKind,
}

struct Language {
    keywords: &'static [&'static str],
    slash_comments: bool,
    hash_comments: bool,
    single_quotes: bool,
    backticks: bool,
    raw_backticks: bool,
    triple_quotes: bool,
    types: bool,
}

fn language(tag: &str) -> Option<Language> {
    let tag = tag.trim().to_lowercase();
    Some(match tag.as_str() {
        "swift" => Language {
            keywords: &[
                "actor",
                "as",
                "assoc",
                "async",
                "await",
                "break",
                "case",
                "catch",
                "class",
                "continue",
                "default",
                "defer",
                "deinit",
                "do",
                "else",
                "enum",
                "extension",
                "fallthrough",
                "false",
                "final",
                "for",
                "func",
                "guard",
                "if",
                "import",
                "in",
                "init",
                "inout",
                "internal",
                "is",
                "lazy",
                "let",
                "mutating",
                "nil",
                "nonisolated",
                "open",
                "operator",
                "override",
                "private",
                "protocol",
                "public",
                "repeat",
                "rethrows",
                "return",
                "self",
                "Self",
                "some",
                "static",
                "struct",
                "subscript",
                "super",
                "switch",
                "throw",
                "throws",
                "true",
                "try",
                "typealias",
                "var",
                "weak",
                "where",
                "while",
            ],
            slash_comments: true,
            hash_comments: false,
            single_quotes: false,
            backticks: false,
            raw_backticks: false,
            triple_quotes: false,
            types: true,
        },
        "python" | "py" => Language {
            keywords: &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def",
                "del", "elif", "else", "except", "False", "finally", "for", "from", "global", "if",
                "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise",
                "return", "self", "True", "try", "while", "with", "yield",
            ],
            slash_comments: false,
            hash_comments: true,
            single_quotes: true,
            backticks: false,
            raw_backticks: false,
            triple_quotes: true,
            types: true,
        },
        "javascript" | "js" | "typescript" | "ts" | "tsx" | "jsx" => Language {
            keywords: &[
                "abstract",
                "any",
                "as",
                "async",
                "await",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "default",
                "delete",
                "do",
                "else",
                "enum",
                "export",
                "extends",
                "false",
                "finally",
                "for",
                "from",
                "function",
                "if",
                "implements",
                "import",
                "in",
                "instanceof",
                "interface",
                "let",
                "new",
                "null",
                "number",
                "of",
                "private",
                "public",
                "readonly",
                "return",
                "static",
                "string",
                "super",
                "switch",
                "this",
                "throw",
                "true",
                "try",
                "type",
                "typeof",
                "undefined",
                "var",
                "void",
                "while",
                "yield",
            ],
            slash_comments: true,
            hash_comments: false,
            single_quotes: true,
            backticks: true,
            raw_backticks: false,
            triple_quotes: false,
            types: true,
        },
        "json" => Language {
            keywords: &["true", "false", "null"],
            slash_comments: false,
            hash_comments: false,
            single_quotes: false,
            backticks: false,
            raw_backticks: false,
            triple_quotes: false,
            types: false,
        },
        "bash" | "sh" | "zsh" | "shell" => Language {
            keywords: &[
                "case", "do", "done", "echo", "elif", "else", "esac", "exit", "export", "fi",
                "for", "function", "if", "in", "local", "return", "set", "then", "while",
            ],
            slash_comments: false,
            hash_comments: true,
            single_quotes: true,
            backticks: false,
            raw_backticks: false,
            triple_quotes: false,
            types: false,
        },
        "rust" | "rs" => Language {
            keywords: &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
                "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
                "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct",
                "super", "trait", "true", "type", "unsafe", "use", "where", "while",
            ],
            slash_comments: true,
            hash_comments: false,
            single_quotes: false,
            backticks: false,
            raw_backticks: false,
            triple_quotes: false,
            types: true,
        },
        "go" => Language {
            keywords: &[
                "break",
                "case",
                "chan",
                "const",
                "continue",
                "default",
                "defer",
                "else",
                "fallthrough",
                "false",
                "for",
                "func",
                "go",
                "goto",
                "if",
                "import",
                "interface",
                "map",
                "nil",
                "package",
                "range",
                "return",
                "select",
                "struct",
                "switch",
                "true",
                "type",
                "var",
            ],
            slash_comments: true,
            hash_comments: false,
            single_quotes: false,
            backticks: false,
            raw_backticks: true,
            triple_quotes: false,
            types: true,
        },
        _ => return None,
    })
}

#[uniffi::export]
pub fn highlight(code: String, language_tag: Option<String>) -> Vec<Token> {
    let Some(rules) = language_tag.as_deref().and_then(language) else {
        return plain(code);
    };
    let characters: Vec<char> = code.chars().collect();
    let mut tokens: Vec<Token> = Vec::new();
    let mut plain_run = String::new();
    let mut at = 0usize;

    macro_rules! flush {
        () => {
            if !plain_run.is_empty() {
                tokens.push(Token {
                    text: std::mem::take(&mut plain_run),
                    kind: TokenKind::Plain,
                });
            }
        };
    }

    while at < characters.len() {
        if let Some(end) = comment_end(&characters, at, &rules) {
            flush!();
            tokens.push(Token {
                text: characters[at..end].iter().collect(),
                kind: TokenKind::Comment,
            });
            at = end;
            continue;
        }
        if let Some(end) = string_end(&characters, at, &rules) {
            flush!();
            tokens.push(Token {
                text: characters[at..end].iter().collect(),
                kind: TokenKind::Str,
            });
            at = end;
            continue;
        }
        if let Some(end) = number_end(&characters, at) {
            flush!();
            tokens.push(Token {
                text: characters[at..end].iter().collect(),
                kind: TokenKind::Number,
            });
            at = end;
            continue;
        }
        if let Some(end) = word_end(&characters, at) {
            let word: String = characters[at..end].iter().collect();
            let kind = if rules.keywords.contains(&word.as_str()) {
                TokenKind::Keyword
            } else if rules.types && word.chars().next().is_some_and(char::is_uppercase) {
                TokenKind::Type
            } else {
                TokenKind::Plain
            };
            if kind == TokenKind::Plain {
                plain_run.push_str(&word);
            } else {
                flush!();
                tokens.push(Token { text: word, kind });
            }
            at = end;
            continue;
        }
        plain_run.push(characters[at]);
        at += 1;
    }
    flush!();
    tokens
}

fn plain(code: String) -> Vec<Token> {
    if code.is_empty() {
        return Vec::new();
    }
    vec![Token {
        text: code,
        kind: TokenKind::Plain,
    }]
}

fn comment_end(characters: &[char], at: usize, rules: &Language) -> Option<usize> {
    let here = characters[at];
    if rules.hash_comments && here == '#' {
        return Some(line_end(characters, at));
    }
    if rules.slash_comments && here == '/' {
        match characters.get(at + 1) {
            Some('/') => return Some(line_end(characters, at)),
            Some('*') => {
                let mut scan = at + 2;
                while scan + 1 < characters.len() {
                    if characters[scan] == '*' && characters[scan + 1] == '/' {
                        return Some(scan + 2);
                    }
                    scan += 1;
                }
                return Some(characters.len());
            }
            _ => {}
        }
    }
    None
}

fn line_end(characters: &[char], at: usize) -> usize {
    let mut scan = at;
    while scan < characters.len() && characters[scan] != '\n' {
        scan += 1;
    }
    scan
}

fn string_end(characters: &[char], at: usize, rules: &Language) -> Option<usize> {
    let quote = characters[at];
    let raw = quote == '`' && rules.raw_backticks;
    let opens = match quote {
        '"' => true,
        '\'' => rules.single_quotes,
        '`' => rules.backticks || rules.raw_backticks,
        _ => false,
    };
    if !opens {
        return None;
    }
    if rules.triple_quotes
        && quote == '"'
        && characters.get(at + 1) == Some(&'"')
        && characters.get(at + 2) == Some(&'"')
    {
        let mut scan = at + 3;
        while scan + 2 < characters.len() {
            if characters[scan] == '"' && characters[scan + 1] == '"' && characters[scan + 2] == '"'
            {
                return Some(scan + 3);
            }
            scan += 1;
        }
        return Some(characters.len());
    }
    let mut scan = at + 1;
    while scan < characters.len() {
        match characters[scan] {
            '\\' if !raw => scan += 2,
            '\n' if quote != '`' => return Some(scan),
            character if character == quote => return Some(scan + 1),
            _ => scan += 1,
        }
    }
    Some(characters.len())
}

fn number_end(characters: &[char], at: usize) -> Option<usize> {
    if !characters[at].is_ascii_digit() {
        return None;
    }
    if at > 0 && (characters[at - 1].is_alphanumeric() || characters[at - 1] == '_') {
        return None;
    }
    let mut scan = at;
    while scan < characters.len() && (characters[scan].is_ascii_digit() || characters[scan] == '_')
    {
        scan += 1;
    }
    if characters.get(scan) == Some(&'.')
        && characters.get(scan + 1).is_some_and(char::is_ascii_digit)
    {
        scan += 1;
        while scan < characters.len()
            && (characters[scan].is_ascii_digit() || characters[scan] == '_')
        {
            scan += 1;
        }
    }
    if matches!(characters.get(scan), Some('e') | Some('E')) {
        let mut exponent = scan + 1;
        if matches!(characters.get(exponent), Some('+') | Some('-')) {
            exponent += 1;
        }
        if characters.get(exponent).is_some_and(char::is_ascii_digit) {
            scan = exponent;
            while scan < characters.len() && characters[scan].is_ascii_digit() {
                scan += 1;
            }
        }
    }
    Some(scan)
}

fn word_end(characters: &[char], at: usize) -> Option<usize> {
    if !(characters[at].is_alphabetic() || characters[at] == '_') {
        return None;
    }
    let mut scan = at;
    while scan < characters.len() && (characters[scan].is_alphanumeric() || characters[scan] == '_')
    {
        scan += 1;
    }
    Some(scan)
}
