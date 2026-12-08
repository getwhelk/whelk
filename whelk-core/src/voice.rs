const TERMINATORS: [char; 4] = ['.', '!', '?', '\n'];

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SpeakableChunk {
    pub text: String,
    pub spoken_prefix: u32,
}

#[uniffi::export]
pub fn speakable_chunk(text: &str, spoken_prefix: u32) -> Option<SpeakableChunk> {
    let pending: String = text.chars().skip(spoken_prefix as usize).collect();
    let boundary = pending
        .char_indices()
        .rfind(|(_, character)| TERMINATORS.contains(character))
        .map(|(index, character)| index + character.len_utf8())?;
    let spoken = pending[..boundary].chars().count() as u32;
    let sentence = pending[..boundary].trim();
    if sentence.is_empty() {
        return None;
    }
    Some(SpeakableChunk {
        text: sentence.to_string(),
        spoken_prefix: spoken_prefix + spoken,
    })
}

#[uniffi::export]
pub fn speakable_tail(text: &str, spoken_prefix: u32) -> Option<SpeakableChunk> {
    let pending: String = text.chars().skip(spoken_prefix as usize).collect();
    let total = text.chars().count() as u32;
    let remainder = pending.trim();
    if remainder.is_empty() {
        return None;
    }
    Some(SpeakableChunk {
        text: remainder.to_string(),
        spoken_prefix: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_speakable_until_a_sentence_ends() {
        assert_eq!(speakable_chunk("The answer is", 0), None);
    }

    #[test]
    fn a_finished_sentence_is_spoken_and_the_fragment_is_not() {
        let chunk = speakable_chunk("One. Two", 0).unwrap();
        assert_eq!(chunk.text, "One.");
        assert_eq!(chunk.spoken_prefix, 4);
    }

    #[test]
    fn every_finished_sentence_goes_in_one_chunk() {
        let chunk = speakable_chunk("One. Two! Three? Four", 0).unwrap();
        assert_eq!(chunk.text, "One. Two! Three?");
    }

    #[test]
    fn a_growing_reply_is_never_spoken_twice() {
        let first = speakable_chunk("One. ", 0).unwrap();
        let second = speakable_chunk("One. Two. ", first.spoken_prefix).unwrap();
        assert_eq!(second.text, "Two.");
    }

    #[test]
    fn a_newline_ends_a_sentence() {
        let chunk = speakable_chunk("- milk\n- eggs", 0).unwrap();
        assert_eq!(chunk.text, "- milk");
    }

    #[test]
    fn the_tail_speaks_an_unpunctuated_ending() {
        let spoken = speakable_chunk("Ready. Set", 0).unwrap();
        let tail = speakable_tail("Ready. Set", spoken.spoken_prefix).unwrap();
        assert_eq!(tail.text, "Set");
        assert_eq!(tail.spoken_prefix, 10);
    }

    #[test]
    fn a_finished_reply_has_no_tail() {
        let spoken = speakable_chunk("Done.", 0).unwrap();
        assert_eq!(speakable_tail("Done.", spoken.spoken_prefix), None);
    }

    #[test]
    fn the_prefix_counts_characters_rather_than_bytes() {
        let chunk = speakable_chunk("🐚 Hello. Next", 0).unwrap();
        assert_eq!(chunk.text, "🐚 Hello.");
        assert_eq!(chunk.spoken_prefix, 8);
        let tail = speakable_tail("🐚 Hello. Next", chunk.spoken_prefix).unwrap();
        assert_eq!(tail.text, "Next");
    }

    #[test]
    fn punctuation_alone_is_not_worth_speaking() {
        assert_eq!(speakable_chunk("\n\n", 0), None);
    }
}
