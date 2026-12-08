const INTENTS: &[(&str, &[&str])] = &[
    (
        "weather",
        &[
            "weather",
            "temperature",
            "forecast",
            "how hot",
            "how cold",
            "is it raining",
            "will it rain",
            "humidity",
        ],
    ),
    (
        "web_search",
        &[
            "search the web",
            "web search",
            "search online",
            "look it up online",
            "latest news",
            "what is the news",
        ],
    ),
    (
        "markets",
        &[
            "stock price",
            "share price",
            "market cap",
            "stock ticker",
            "exchange rate",
        ],
    ),
    (
        "places",
        &["near me", "nearby", "directions to", "places near"],
    ),
];

pub fn candidate_off_connector(message: &str, off: &[String]) -> Option<String> {
    let text = message.to_lowercase();
    INTENTS
        .iter()
        .filter(|(id, _)| off.iter().any(|candidate| candidate == id))
        .find(|(_, keywords)| keywords.iter().any(|keyword| text.contains(keyword)))
        .map(|(id, _)| (*id).to_string())
}

pub fn connector_label(id: &str) -> String {
    match id {
        "weather" => "Weather",
        "web_search" => "Web search",
        "web_fetch" => "Web fetch",
        "places" => "Places",
        "markets" => "Markets",
        "news" => "News",
        "feeds" => "Feeds",
        other => other,
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn off(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    #[test]
    fn a_weather_question_names_the_weather_connector_when_it_is_off() {
        assert_eq!(
            candidate_off_connector("What is the weather in San Clemente?", &off(&["weather"])),
            Some("weather".to_string())
        );
    }

    #[test]
    fn a_connector_that_is_on_is_never_a_candidate() {
        assert_eq!(
            candidate_off_connector("What is the weather today?", &off(&["web_search"])),
            None,
            "weather is on, so the turn needs no offer"
        );
    }

    #[test]
    fn a_message_with_no_live_data_intent_offers_nothing() {
        assert_eq!(
            candidate_off_connector(
                "Write a poem about the sea.",
                &off(&["weather", "web_search"])
            ),
            None
        );
    }

    #[test]
    fn the_match_is_case_insensitive() {
        assert_eq!(
            candidate_off_connector("WILL IT RAIN tomorrow?", &off(&["weather"])),
            Some("weather".to_string())
        );
    }

    #[test]
    fn each_known_connector_has_a_human_label() {
        assert_eq!(connector_label("weather"), "Weather");
        assert_eq!(connector_label("web_search"), "Web search");
        assert_eq!(connector_label("an_unknown_id"), "an_unknown_id");
    }
}
