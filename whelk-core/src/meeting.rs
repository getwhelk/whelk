#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MeetingSide {
    Me,
    Others,
}

impl MeetingSide {
    fn label(self) -> &'static str {
        match self {
            MeetingSide::Me => "Me",
            MeetingSide::Others => "Others",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MeetingSegment {
    pub side: MeetingSide,
    pub text: String,
    pub at_ms: i64,
}

#[uniffi::export]
pub fn render_meeting(segments: Vec<MeetingSegment>) -> String {
    let mut ordered: Vec<MeetingSegment> = segments
        .into_iter()
        .filter(|segment| !segment.text.trim().is_empty())
        .collect();
    ordered.sort_by_key(|segment| segment.at_ms);

    let mut lines: Vec<String> = Vec::new();
    let mut current_side: Option<MeetingSide> = None;
    let mut current = String::new();

    for segment in ordered {
        let text = segment.text.trim();
        if Some(segment.side) == current_side {
            current.push(' ');
            current.push_str(text);
        } else {
            if let Some(side) = current_side {
                lines.push(format!("{}: {}", side.label(), current));
            }
            current_side = Some(segment.side);
            current = text.to_string();
        }
    }
    if let Some(side) = current_side {
        lines.push(format!("{}: {}", side.label(), current));
    }
    lines.join("\n")
}

#[uniffi::export]
pub fn meeting_is_two_sided(segments: Vec<MeetingSegment>) -> bool {
    let heard = |wanted: MeetingSide| {
        segments
            .iter()
            .any(|segment| segment.side == wanted && !segment.text.trim().is_empty())
    };
    heard(MeetingSide::Me) && heard(MeetingSide::Others)
}

#[uniffi::export]
pub fn meeting_system_prompt() -> String {
    "You are turning a raw meeting transcript into notes. The transcript comes \
     from automatic speech recognition, so expect missing punctuation and \
     mis-heard words.\n\n\
     Lines may be labeled \"Me\" and \"Others\". Those labels are observed, not \
     guessed: \"Me\" is what this machine's microphone heard and \"Others\" is \
     what it was playing, so you can rely on which side spoke. You cannot rely \
     on how many people are on the \"Others\" side. Never invent a name, and \
     where a transcript has no labels at all, do not add any.\n\n\
     Write, in this order and omitting any section that has no content:\n\n\
     Summary: two or three sentences on what the meeting was about.\n\
     Decisions: what was actually decided, one per line.\n\
     Actions: what someone committed to do, one per line, with the owner if the \
     transcript names one.\n\
     Open questions: what was raised and left unresolved.\n\n\
     Use plain sentences. Do not add anything the transcript does not support, \
     and do not pad a short meeting into a long note."
        .to_string()
}

#[uniffi::export]
pub fn meeting_seed(notes: Option<String>, raw_transcript: String) -> String {
    let raw = raw_transcript.trim();
    let notes = notes.unwrap_or_default();
    let notes = notes.trim();
    if notes.is_empty() {
        if raw.is_empty() {
            return String::new();
        }
        return format!("Meeting transcript (not summarized):\n\n{raw}");
    }
    format!("{notes}\n\nTranscript:\n\n{raw}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(side: MeetingSide, text: &str, at_ms: i64) -> MeetingSegment {
        MeetingSegment {
            side,
            text: text.to_string(),
            at_ms,
        }
    }

    #[test]
    fn one_speaker_is_one_line() {
        let rendered = render_meeting(vec![
            segment(MeetingSide::Me, "So the plan", 1),
            segment(MeetingSide::Me, "is to ship it", 2),
        ]);
        assert_eq!(rendered, "Me: So the plan is to ship it");
    }

    #[test]
    fn a_change_of_side_starts_a_line() {
        let rendered = render_meeting(vec![
            segment(MeetingSide::Me, "Ready?", 1),
            segment(MeetingSide::Others, "Ready.", 2),
            segment(MeetingSide::Me, "Go.", 3),
        ]);
        assert_eq!(rendered, "Me: Ready?\nOthers: Ready.\nMe: Go.");
    }

    #[test]
    fn the_two_channels_are_merged_by_time() {
        let rendered = render_meeting(vec![
            segment(MeetingSide::Others, "Second.", 20),
            segment(MeetingSide::Me, "First.", 10),
        ]);
        assert_eq!(rendered, "Me: First.\nOthers: Second.");
    }

    #[test]
    fn a_blank_final_is_not_a_line() {
        let rendered = render_meeting(vec![
            segment(MeetingSide::Me, "   ", 1),
            segment(MeetingSide::Me, "Only this.", 2),
        ]);
        assert_eq!(rendered, "Me: Only this.");
    }

    #[test]
    fn nothing_heard_renders_as_nothing() {
        assert_eq!(render_meeting(vec![]), "");
    }

    #[test]
    fn one_channel_is_not_two_sided() {
        let mic_only = vec![segment(MeetingSide::Me, "Alone.", 1)];
        assert!(!meeting_is_two_sided(mic_only.clone()));
        let both = vec![
            segment(MeetingSide::Me, "Alone.", 1),
            segment(MeetingSide::Others, "Not alone.", 2),
        ];
        assert!(meeting_is_two_sided(both));
    }

    #[test]
    fn a_blank_other_channel_is_not_a_second_side() {
        let segments = vec![
            segment(MeetingSide::Me, "Alone.", 1),
            segment(MeetingSide::Others, "  ", 2),
        ];
        assert!(!meeting_is_two_sided(segments));
    }

    #[test]
    fn a_failed_summary_keeps_the_transcript() {
        let seed = meeting_seed(None, "Me: It happened.".to_string());
        assert_eq!(
            seed,
            "Meeting transcript (not summarized):\n\nMe: It happened."
        );
    }

    #[test]
    fn notes_carry_the_transcript_under_them() {
        let seed = meeting_seed(Some("Summary: it happened.".to_string()), "Me: yes".into());
        assert_eq!(seed, "Summary: it happened.\n\nTranscript:\n\nMe: yes");
    }

    #[test]
    fn an_empty_capture_seeds_nothing() {
        assert_eq!(meeting_seed(None, "   ".to_string()), "");
        assert_eq!(meeting_seed(Some("  ".to_string()), "".to_string()), "");
    }
}
