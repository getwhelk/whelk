use whelk_core::event::{ModelView, ToolResultPart};

pub fn opens_with_its_diff(parts: &[ToolResultPart]) -> bool {
    parts
        .iter()
        .any(|part| matches!(part, ToolResultPart::Diff { .. }))
}

pub fn model_view_lines(view: &ModelView) -> Vec<(String, &'static str)> {
    let mut lines = Vec::new();
    if !view.fields.is_empty() {
        lines.push((
            "Only these fields of the result reached the model.".to_string(),
            "whelk-prose",
        ));
        lines.push((view.fields.join(", "), "whelk-mono"));
    }
    if let Some(file) = &view.file {
        lines.push((
            "Only a workspace file path and the first lines reached the model.".to_string(),
            "whelk-prose",
        ));
        lines.push((file.clone(), "whelk-mono"));
    }
    if !view.redacted.is_empty() {
        lines.push((
            "These rules removed text before the result reached the model.".to_string(),
            "whelk-prose",
        ));
        lines.push((view.redaction_summary(), "whelk-mono"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_result_opens_on_its_diff_and_a_command_stays_folded() {
        let diff = ToolResultPart::Diff {
            path: "f.txt".to_string(),
            diff: "@@ -1 +1 @@\n-a\n+b".to_string(),
        };
        let text = ToolResultPart::Text {
            text: "Edited f.txt.".to_string(),
        };
        assert!(opens_with_its_diff(&[text.clone(), diff]));
        assert!(!opens_with_its_diff(&[text]));
        assert!(!opens_with_its_diff(&[]));
    }

    #[test]
    fn an_image_result_stays_folded_and_a_diff_beside_it_opens() {
        let image = ToolResultPart::Image {
            media_type: "image/png".to_string(),
            data: "aGVsbG8=".to_string(),
        };
        let diff = ToolResultPart::Diff {
            path: "f.txt".to_string(),
            diff: "@@ -1 +1 @@\n-a\n+b".to_string(),
        };
        assert!(!opens_with_its_diff(std::slice::from_ref(&image)));
        assert!(opens_with_its_diff(&[image, diff]));
    }

    #[test]
    fn a_card_marks_the_fields_and_the_file_that_reached_the_model() {
        let lines = model_view_lines(&ModelView {
            fields: vec!["items.id".to_string(), "total".to_string()],
            file: Some(".whelk/results/s1-t1.txt".to_string()),
            redacted: vec![whelk_core::event::Redacted {
                rule: "github-token".to_string(),
                count: 2,
            }],
        });
        let texts: Vec<&str> = lines.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Only these fields of the result reached the model.",
                "items.id, total",
                "Only a workspace file path and the first lines reached the model.",
                ".whelk/results/s1-t1.txt",
                "These rules removed text before the result reached the model.",
                "github-token: 2",
            ]
        );
        assert!(model_view_lines(&ModelView::default()).is_empty());
    }
}
