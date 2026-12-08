use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::text::{plain, py_list_repr, read_text};
use super::xml;
use super::Outcome;
use crate::tree::Tree;

const LANGUAGES: [&str; 7] = ["de", "es", "fr", "ja", "ko", "pt-rBR", "zh-rCN"];
const ANDROID_RESOURCE_ROOTS: [&str; 2] = ["android/core/src/main/res", "android/app/src/main/res"];
const EM_DASH: char = '\u{2014}';

static SPECIFIER: LazyLock<Regex> = LazyLock::new(|| plain(r"%(?:\d+\$)?[a-zA-Z]"));
static NOT_A_LANGUAGE: LazyLock<Regex> = LazyLock::new(|| {
    plain(
        r"^(night|v\d+|w\d+dp|h\d+dp|sw\d+dp|land|port|(x{0,3})(h|m|l)dpi|ldrtl|round|television|car|watch)$",
    )
});

type Strings = BTreeMap<String, String>;
type Plurals = BTreeMap<String, BTreeMap<String, String>>;

fn plural_quantities(language: &str) -> Option<BTreeSet<&'static str>> {
    match language {
        "de" | "es" | "fr" | "pt-rBR" => Some(BTreeSet::from(["one", "other"])),
        "ja" | "ko" | "zh-rCN" => Some(BTreeSet::from(["other"])),
        _ => None,
    }
}

pub fn run(tree: &Tree, _: &[String]) -> Outcome {
    match report(tree) {
        Ok(outcome) => outcome,
        Err(problem) => Outcome::fail(vec![format!("lint-translations: {problem}")]),
    }
}

fn report(tree: &Tree) -> Result<Outcome, String> {
    let mut findings = unlisted_resource_roots(&tree.root);
    for relative in ANDROID_RESOURCE_ROOTS {
        findings.extend(check_resources(&tree.path(relative), &tree.root)?);
    }
    if !findings.is_empty() {
        let mut lines = vec!["==> translations that would not render:".to_string()];
        lines.extend(findings.iter().map(|finding| format!("  {finding}")));
        lines.push(String::new());
        lines.push(
            "Every shipped language carries every string. A missing key renders in".to_string(),
        );
        lines.push(
            "English; a missing placeholder throws at runtime, in the error path,".to_string(),
        );
        lines.push("where the person already is when something has gone wrong.".to_string());
        return Ok(Outcome::fail(lines));
    }
    let mut lines = Vec::new();
    for relative in ANDROID_RESOURCE_ROOTS {
        let root = tree.path(relative);
        let (strings, plurals) = parse(&root.join("values/strings.xml"))?;
        let checked: BTreeSet<String> = qualifiers(&root)
            .into_iter()
            .chain(LANGUAGES.iter().map(|language| language.to_string()))
            .collect();
        lines.push(format!(
            "{} strings and {} plurals in {relative}, {} languages, every key and placeholder matched",
            strings.len(),
            plurals.len(),
            checked.len()
        ));
    }
    lines.push("not read here: the Apple catalogs, which Xcode extracts (RD-453)".to_string());
    Ok(Outcome::pass(lines))
}

fn arguments(text: &str) -> BTreeSet<String> {
    SPECIFIER
        .find_iter(text)
        .map(|found| {
            let specifier = found.as_str();
            if specifier.contains('$') {
                specifier.to_string()
            } else {
                format!("%1${}", &specifier[specifier.len() - 1..])
            }
        })
        .collect()
}

fn parse(path: &Path) -> Result<(Strings, Plurals), String> {
    let text = read_text(path)?;
    let root = xml::parse(&text).map_err(|why| {
        format!(
            "{} is not well-formed XML: {why}. Fix the file so Android can build it, then run the gate again.",
            path.display()
        )
    })?;
    let mut strings = Strings::new();
    let mut plurals = Plurals::new();
    for element in root.elements() {
        let Some(name) = element.get("name").filter(|name| !name.is_empty()) else {
            continue;
        };
        if element.get("translatable") == Some("false") {
            continue;
        }
        if element.tag == "string" {
            strings.insert(name.to_string(), element.itertext());
        } else if element.tag == "plurals" {
            let items = element
                .elements()
                .filter(|item| item.tag == "item")
                .map(|item| {
                    (
                        item.get("quantity").unwrap_or_default().to_string(),
                        item.itertext(),
                    )
                })
                .collect();
            plurals.insert(name.to_string(), items);
        }
    }
    Ok((strings, plurals))
}

fn shown(path: &Path, repo: &Path) -> String {
    path.strip_prefix(repo)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn unescaped_apostrophe(value: &str) -> bool {
    let mut previous = None;
    for char in value.chars() {
        if char == '\'' && previous != Some('\\') {
            return true;
        }
        previous = Some(char);
    }
    false
}

fn apostrophe_finding(rel: &str, key: &str) -> String {
    format!(
        "{rel}: `{key}` has an unescaped apostrophe. Android refuses the whole file for it and names no string, so write it as \\'."
    )
}

fn em_dash_finding(rel: &str) -> String {
    format!("{rel}: contains an em dash, which the voice rule refuses in any language")
}

fn qualifiers(root: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let qualifier = name.strip_prefix("values-")?.to_string();
            entry
                .path()
                .join("strings.xml")
                .exists()
                .then_some(qualifier)
        })
        .filter(|qualifier| !NOT_A_LANGUAGE.is_match(qualifier))
        .collect();
    found.sort();
    found
}

fn listed(items: &BTreeSet<String>) -> String {
    py_list_repr(&items.iter().collect::<Vec<_>>())
}

fn check_resources(root: &Path, repo: &Path) -> Result<Vec<String>, String> {
    let mut findings = Vec::new();
    let english_path = root.join("values").join("strings.xml");
    if !english_path.exists() {
        return Ok(vec![format!(
            "{} does not exist, so there is nothing to compare against",
            english_path.display()
        )]);
    }
    let (english, english_plurals) = parse(&english_path)?;
    let english_rel = shown(&english_path, repo);
    for (key, value) in &english {
        if unescaped_apostrophe(value) {
            findings.push(apostrophe_finding(&english_rel, key));
        }
    }
    if read_text(&english_path)?.contains(EM_DASH) {
        findings.push(em_dash_finding(&english_rel));
    }
    let languages: BTreeSet<String> = LANGUAGES
        .iter()
        .map(|language| language.to_string())
        .chain(qualifiers(root))
        .collect();
    for language in &languages {
        let path = root.join(format!("values-{language}")).join("strings.xml");
        let rel = shown(&path, repo);
        if !path.exists() {
            findings.push(format!(
                "{rel} is missing, so {language} falls back to English entirely"
            ));
            continue;
        }
        let (translated, translated_plurals) = parse(&path)?;
        let mut wanted_quantities = plural_quantities(language);
        if wanted_quantities.is_none() && !english_plurals.is_empty() {
            findings.push(format!(
                "{rel}: `{language}` has plurals to translate and no entry in PLURAL_QUANTITIES, so nothing knows which quantities it needs"
            ));
            wanted_quantities = Some(BTreeSet::new());
        }
        let wanted_quantities = wanted_quantities.unwrap_or_default();
        for (name, items) in &english_plurals {
            let Some(got) = translated_plurals.get(name) else {
                findings.push(format!(
                    "{rel}: the plural `{name}` is missing, so it renders in English"
                ));
                continue;
            };
            let missing: BTreeSet<String> = wanted_quantities
                .iter()
                .filter(|quantity| !got.contains_key(**quantity))
                .map(|quantity| quantity.to_string())
                .collect();
            if !missing.is_empty() {
                findings.push(format!(
                    "{rel}: the plural `{name}` has no {} form, which {language} needs",
                    listed(&missing)
                ));
            }
            let source = arguments(items.get("other").map_or("", String::as_str));
            for (quantity, text) in got {
                let mine = arguments(text);
                let extra: BTreeSet<String> = mine.difference(&source).cloned().collect();
                if !extra.is_empty() {
                    findings.push(format!(
                        "{rel}: the plural `{name}` ({quantity}) uses {}, which the English `other` form does not pass. getString formats positionally, so this throws.",
                        listed(&extra)
                    ));
                }
                let dropped: BTreeSet<String> = source.difference(&mine).cloned().collect();
                if quantity == "other" && !dropped.is_empty() {
                    findings.push(format!(
                        "{rel}: the plural `{name}` (other) drops {}, so the general case renders without the count. getString formats positionally, so the argument is passed and never printed.",
                        listed(&dropped)
                    ));
                }
            }
        }
        for key in english.keys().filter(|key| !translated.contains_key(*key)) {
            findings.push(format!(
                "{rel}: `{key}` is missing, so it renders in English"
            ));
        }
        for key in translated.keys().filter(|key| !english.contains_key(*key)) {
            findings.push(format!(
                "{rel}: `{key}` is not in the English strings, so nothing reads it"
            ));
        }
        for (key, value) in &english {
            let Some(other) = translated.get(key) else {
                continue;
            };
            let wanted = arguments(value);
            let got = arguments(other);
            if wanted != got {
                let got = if got.is_empty() {
                    "no placeholders".to_string()
                } else {
                    listed(&got)
                };
                let wanted = if wanted.is_empty() {
                    "none".to_string()
                } else {
                    listed(&wanted)
                };
                findings.push(format!(
                    "{rel}: `{key}` has {got} where the English has {wanted}. getString formats positionally, so this throws."
                ));
            }
        }
        for (key, value) in &translated {
            if unescaped_apostrophe(value) {
                findings.push(apostrophe_finding(&rel, key));
            }
        }
        if read_text(&path)?.contains(EM_DASH) {
            findings.push(em_dash_finding(&rel));
        }
    }
    Ok(findings)
}

fn unlisted_resource_roots(repo: &Path) -> Vec<String> {
    let mut roots: Vec<String> = std::fs::read_dir(repo.join("android"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|module| module.path().join("src/main/res"))
        .filter(|res| res.join("values/strings.xml").is_file())
        .map(|res| shown(&res, repo))
        .collect();
    roots.sort();
    roots
        .into_iter()
        .filter(|root| !ANDROID_RESOURCE_ROOTS.contains(&root.as_str()))
        .map(|root| {
            format!(
                "{root} carries strings and is not in ANDROID_RESOURCE_ROOTS, so nothing reads it"
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {

    use super::*;

    const ENGLISH: &str = "<resources><string name=\"a\">Hi %1$s</string><string name=\"b\">Plain</string><string name=\"skipme\" translatable=\"false\">Do not translate</string><plurals name=\"p\"><item quantity=\"one\">%1$d thing</item><item quantity=\"other\">%1$d things</item></plurals><plurals name=\"bare\"><item quantity=\"one\">One thing</item><item quantity=\"other\">%d things</item></plurals></resources>";
    const GOOD: &str = "<string name=\"a\">Hallo %1$s</string><string name=\"b\">Einfach</string><plurals name=\"p\"><item quantity=\"one\">%1$d Ding</item><item quantity=\"other\">%1$d Dinge</item></plurals><plurals name=\"bare\"><item quantity=\"one\">Ein Ding</item><item quantity=\"other\">%d Dinge</item></plurals>";

    struct Fixture {
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().expect("a temporary directory");
            std::fs::create_dir_all(dir.path().join("values")).expect("values/");
            std::fs::write(dir.path().join("values/strings.xml"), ENGLISH).expect("English");
            let fixture = Fixture { dir };
            for language in LANGUAGES {
                fixture.write(language, GOOD);
            }
            fixture
        }

        fn write(&self, language: &str, body: &str) {
            let dir = self.dir.path().join(format!("values-{language}"));
            std::fs::create_dir_all(&dir).expect("the language directory");
            std::fs::write(
                dir.join("strings.xml"),
                format!("<resources>{body}</resources>"),
            )
            .expect("the strings");
        }

        fn findings(&self) -> Vec<String> {
            check_resources(self.dir.path(), Path::new("/nowhere")).expect("the fixture parses")
        }

        fn any(&self, needle: &str) -> bool {
            self.findings()
                .iter()
                .any(|finding| finding.contains(needle))
        }
    }

    #[test]
    fn each_self_test_case_in_order() {
        let f = Fixture::new();
        assert_eq!(f.findings(), Vec::<String>::new(), "a clean set passes");

        f.write("de", "<string name=\"a\">Hallo %1$s</string>");
        assert!(f.any("`b` is missing"), "a missing key");
        f.write("de", GOOD);

        f.write(
            "de",
            "<string name=\"a\">Hallo</string><string name=\"b\">Einfach</string>",
        );
        assert!(f.any("formats positionally"), "a dropped placeholder");

        f.write(
            "de",
            "<string name=\"a\">Hallo %1$d</string><string name=\"b\">Einfach</string>",
        );
        assert!(f.any("formats positionally"), "a changed placeholder type");
        f.write("de", GOOD);

        std::fs::remove_file(f.dir.path().join("values-fr/strings.xml")).expect("fr exists");
        assert!(
            f.any("falls back to English entirely"),
            "a missing language file"
        );
        f.write("fr", GOOD);

        f.write("fr", &GOOD.replace("Hallo", "L'accueil"));
        assert!(f.any("unescaped apostrophe"), "an unescaped apostrophe");
        f.write("fr", &GOOD.replace("Hallo", "L\\'accueil"));

        let english_path = f.dir.path().join("values/strings.xml");
        std::fs::write(&english_path, ENGLISH.replace("Plain", "It's plain")).expect("English");
        assert!(
            f.findings()
                .iter()
                .any(|x| x.contains("values/strings.xml") && x.contains("unescaped apostrophe")),
            "an unescaped apostrophe in the default file"
        );
        std::fs::write(&english_path, ENGLISH).expect("English");
        assert!(
            !f.any("unescaped apostrophe"),
            "an escaped apostrophe was reported"
        );
        f.write("fr", GOOD);

        f.write("fr", &GOOD.replace("Hallo", "Salut \u{2014}"));
        assert!(f.any("em dash"), "an em dash");
        f.write("fr", GOOD);

        f.write("de", &format!("{GOOD}<string name=\"gone\">Weg</string>"));
        assert!(f.any("nothing reads it"), "a stale key");
        f.write("de", GOOD);

        f.write(
            "de",
            "<string name=\"a\">Hallo %1$s</string><string name=\"b\">Einfach</string>",
        );
        assert!(f.any("plural `p` is missing"), "a missing plural");

        f.write(
            "de",
            &GOOD.replace("<item quantity=\"one\">%1$d Ding</item>", ""),
        );
        assert!(f.any("has no ['one']"), "a missing plural quantity");

        f.write("de", &GOOD.replace("%1$d Dinge", "Dinge"));
        assert!(
            f.any("renders without the count"),
            "a dropped placeholder inside a plural"
        );
        f.write("de", GOOD);

        f.write("de", &GOOD.replace("%1$d Ding<", "Ein Ding<"));
        assert!(!f.any("`p`"), "a spelled-out `one` form was reported");

        f.write("de", &GOOD.replace("%1$d Ding<", "%2$d Ding<"));
        assert!(
            f.any("does not pass"),
            "an argument the English plural never passes"
        );
        f.write("de", GOOD);

        f.write(
            "de",
            &GOOD.replace(
                "<item quantity=\"one\">Ein Ding<",
                "<item quantity=\"one\">%1$d Ding<",
            ),
        );
        assert!(
            !f.any("`bare`"),
            "an explicit %1$d for a bare %d was reported"
        );

        f.write(
            "de",
            &GOOD.replace(
                "<item quantity=\"other\">%d Dinge<",
                "<item quantity=\"other\">Dinge<",
            ),
        );
        assert!(f.any("renders without the count"), "a dropped bare %d");
        f.write("de", GOOD);

        f.write("it", "<string name=\"a\">Ciao %1$s</string>");
        assert!(f.any("values-it"), "an undeclared language on disk");
        std::fs::remove_file(f.dir.path().join("values-it/strings.xml")).expect("it exists");

        assert_eq!(f.findings(), Vec::<String>::new(), "a clean set at the end");
    }

    #[test]
    fn the_real_tree_lists_every_root_with_strings() {
        let repo = crate::tree::repo_root();
        let repo = repo.canonicalize().expect("the repository");
        assert_eq!(unlisted_resource_roots(&repo), Vec::<String>::new());
        assert!(ANDROID_RESOURCE_ROOTS.contains(&"android/core/src/main/res"));
        assert!(ANDROID_RESOURCE_ROOTS.contains(&"android/app/src/main/res"));
    }

    #[test]
    fn a_bare_specifier_is_argument_one() {
        assert_eq!(
            arguments("%d of %2$s, 100%% %s"),
            BTreeSet::from(["%1$d".to_string(), "%2$s".to_string(), "%1$s".to_string()])
        );
    }

    #[test]
    fn a_finding_spells_lists_the_python_way() {
        let f = Fixture::new();
        f.write("de", &GOOD.replace("Hallo %1$s", "Hallo %1$d %2$s"));
        assert!(f.any("`a` has ['%1$d', '%2$s'] where the English has ['%1$s']"));
        f.write("de", &GOOD.replace("Hallo %1$s", "Hallo"));
        assert!(f.any("`a` has no placeholders where the English has ['%1$s']"));
    }
}
