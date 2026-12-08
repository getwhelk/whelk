use serde_json::Value;
use whelk_core::link::*;

const FIXTURE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../WhelkKit/Tests/WhelkKitTests/Fixtures/wire/links.json"
));

fn fixture() -> Value {
    serde_json::from_str(FIXTURE).expect("the fixture is JSON")
}

fn expected(case: &Value) -> Option<WhelkLink> {
    let text = |key: &str| case[key].as_str().map(str::to_string);
    match case["route"].as_str()? {
        "new" => Some(WhelkLink::NewChat { text: text("text") }),
        "conversation" => Some(WhelkLink::Conversation {
            id: text("id").expect("a conversation case names its id"),
        }),
        "settings" => Some(WhelkLink::Settings {
            section: text("section").map(|name| {
                LinkSettingsSection::ALL
                    .into_iter()
                    .find(|section| section.name() == name)
                    .expect("the section is in the table")
            }),
        }),
        other => panic!("the fixture names an unknown route: {other}"),
    }
}

#[test]
fn every_case_parses_to_its_route() {
    let fixture = fixture();
    let cases = fixture["cases"].as_array().expect("cases");
    assert_eq!(
        cases.len(),
        35,
        "a new case changes the count in all three suites"
    );
    for case in cases {
        let url = case["url"].as_str().expect("url");
        assert_eq!(parse_whelk_link(url.to_string()), expected(case), "{url}");
    }
}

#[test]
fn the_sections_are_the_table() {
    let names: Vec<String> = LinkSettingsSection::ALL
        .into_iter()
        .map(link_settings_section_name)
        .collect();
    let listed: Vec<String> = fixture()["sections"]
        .as_array()
        .expect("sections")
        .iter()
        .map(|name| name.as_str().expect("a name").to_string())
        .collect();
    assert_eq!(names, listed);
}
