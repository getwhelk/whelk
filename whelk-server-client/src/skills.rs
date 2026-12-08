use crate::{get, probe_agent, HubStreamEnd};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSummary {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
}

pub fn parse(body: &str) -> Option<Vec<SkillSummary>> {
    Some(
        whelk_core::hub_wire::hub_skills(body.to_string())?
            .into_iter()
            .map(|skill| SkillSummary {
                id: skill.id,
                name: skill.name,
                version: skill.version,
                description: skill.description,
            })
            .collect(),
    )
}

pub fn list(base_url: &str, token: Option<&str>) -> Result<Vec<SkillSummary>, HubStreamEnd> {
    let body = get(&probe_agent(), base_url, token, "skills")?;
    parse(&body).ok_or(HubStreamEnd::ServerAnswerUnreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_the_skill_list() {
        let body = r#"{"skills":[
            {"id":"pdf","name":"PDF","version":"1.0.0","description":"Fill PDFs.","skill":"skill://pdf/SKILL.md","resources":[]},
            {"id":"xlsx","name":"Spreadsheets","version":"2.1.0","description":"Edit sheets."}
        ]}"#;
        let skills = parse(body).expect("parses");
        assert_eq!(skills.len(), 2);
        assert_eq!(skills[0].id, "pdf");
        assert_eq!(skills[0].name, "PDF");
        assert_eq!(skills[0].version, "1.0.0");
        assert_eq!(skills[0].description, "Fill PDFs.");
        assert_eq!(skills[1].id, "xlsx");
    }

    #[test]
    fn an_empty_library_is_an_empty_list() {
        assert_eq!(parse(r#"{"skills":[]}"#), Some(Vec::new()));
    }

    #[test]
    fn a_body_without_a_skill_array_is_unreadable() {
        assert_eq!(parse("{}"), None);
    }
}
