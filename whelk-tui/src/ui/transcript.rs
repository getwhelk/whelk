use super::*;

pub(crate) const TOOL_OUTPUT_LINES: usize = 10;
pub(crate) const TOOL_OUTPUT_LINES_FOCUSED: usize = 500;
/// Code tokens take the two neutral inks and nothing else. The ledger's
/// green and red mean "succeeded" and "failed" everywhere else on the screen,
/// so a string in green or an integer in red read as a verdict on a code
/// block that carries none.
pub(crate) fn syntax_color(
    kind: whelk_core::highlight::TokenKind,
    ledger: &Ledger,
) -> ratatui::style::Color {
    use whelk_core::highlight::TokenKind;
    match kind {
        TokenKind::Comment => ledger.secondary,
        TokenKind::Str => ledger.secondary,
        TokenKind::Number => ledger.foreground,
        TokenKind::Keyword => ledger.foreground,
        TokenKind::Type => ledger.secondary,
        TokenKind::Plain => ledger.foreground,
    }
}

pub(crate) fn code_row(row: &str, ledger: &Ledger, lang: Option<&str>) -> Line<'static> {
    let Some(lang) = lang else {
        return Line::styled(
            format!("      {row}"),
            Style::default().fg(ledger.foreground),
        );
    };
    let mut spans = vec![Span::styled(
        "      ".to_string(),
        Style::default().fg(ledger.foreground),
    )];
    for token in whelk_core::highlight::highlight(row.to_string(), Some(lang.to_string())) {
        spans.push(Span::styled(
            token.text,
            Style::default().fg(syntax_color(token.kind, ledger)),
        ));
    }
    Line::from(spans)
}

pub(crate) fn diff_lines(diff: &str, ledger: &Ledger, room: usize) -> Vec<Line<'static>> {
    use whelk_core::diff::PatchLineKind;
    if room == 0 {
        return Vec::new();
    }
    let head: String = diff.lines().take(room).collect::<Vec<_>>().join("\n");
    whelk_core::diff::classify_patch(head)
        .into_iter()
        .map(|line| {
            let (added, removed) = ledger.diff_colors();
            let color = match line.kind {
                PatchLineKind::Addition => added,
                PatchLineKind::Deletion => removed,
                PatchLineKind::Header | PatchLineKind::Meta => ledger.secondary,
                PatchLineKind::Context => ledger.foreground,
            };
            Line::styled(format!("      {}", line.text), Style::default().fg(color))
        })
        .collect()
}

pub(crate) fn tool_output_lines(
    call: &ToolCallView,
    ledger: &Ledger,
    budget: usize,
    lang: Option<&str>,
) -> (Vec<Line<'static>>, bool) {
    use whelk_core::event::ToolResultPart;
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut truncated = false;

    let reserved = |text: String,
                    color: ratatui::style::Color,
                    out: &mut Vec<Line<'static>>,
                    truncated: &mut bool| {
        if budget.saturating_sub(out.len()) > 0 {
            out.push(Line::styled(text, Style::default().fg(color)));
        } else {
            *truncated = true;
        }
    };

    let block = |raw: &str,
                 lang: Option<&str>,
                 force_diff: bool,
                 out: &mut Vec<Line<'static>>,
                 truncated: &mut bool| {
        let room = budget.saturating_sub(out.len());
        let rendered: Vec<Line<'static>> =
            if force_diff || whelk_core::diff::looks_like_diff(raw.to_string()) {
                diff_lines(raw, ledger, room)
            } else {
                raw.lines()
                    .take(room)
                    .map(|row| code_row(row, ledger, lang))
                    .collect()
            };
        let count = rendered.len();
        out.extend(rendered);
        if raw.lines().nth(count).is_some() {
            *truncated = true;
        }
    };

    if call.parts.is_empty() && call.result.is_none() && !call.live_output.is_empty() {
        let shown = whelk_core::projection::live_output_tail(
            call.live_output.clone(),
            budget.min(whelk_core::projection::LIVE_OUTPUT_SHOWN_LINES as usize) as u32,
        );
        for row in shown.lines() {
            out.push(Line::styled(
                format!("      {row}"),
                Style::default().fg(ledger.secondary),
            ));
        }
        return (out, false);
    }

    if call.parts.is_empty() {
        if let Some(result) = call.result.as_deref().filter(|r| !r.trim().is_empty()) {
            block(result, lang, false, &mut out, &mut truncated);
        }
        return (out, truncated);
    }

    for part in &call.parts {
        match part {
            ToolResultPart::Text { text } => {
                block(text, lang, false, &mut out, &mut truncated);
            }
            ToolResultPart::Diff { path, diff } => {
                reserved(
                    format!("      {path}"),
                    ledger.secondary,
                    &mut out,
                    &mut truncated,
                );
                block(diff, None, true, &mut out, &mut truncated);
            }
            ToolResultPart::Terminal {
                command,
                output,
                exit_code,
            } => {
                if let Some(command) = command {
                    block(command, Some("bash"), false, &mut out, &mut truncated);
                }
                if let Some(code) = exit_code.filter(|code| *code != 0) {
                    reserved(
                        format!("      exit {code}"),
                        ledger.failure,
                        &mut out,
                        &mut truncated,
                    );
                }
                block(output, None, false, &mut out, &mut truncated);
            }
            ToolResultPart::Image { media_type, data } => {
                let size =
                    whelk_core::codec::base64_decode(data, whelk_core::codec::Alphabet::Standard)
                        .map(|bytes| bytes.len());
                let line = match size {
                    Some(bytes) => format!("      [image {media_type}, {bytes} bytes]"),
                    None => format!("      [image {media_type}, data did not decode]"),
                };
                reserved(line, ledger.secondary, &mut out, &mut truncated);
            }
        }
    }
    (out, truncated)
}

pub(crate) fn osc52_copy(text: &str) -> String {
    let encoded =
        whelk_core::codec::base64_encode(text.as_bytes(), whelk_core::codec::Alphabet::Standard);
    format!("\u{1b}]52;c;{encoded}\u{7}")
}

pub(crate) const RAW_ARGUMENTS_CHARS: usize = 80;

pub(crate) fn raw_arguments(arguments: &str) -> Option<String> {
    let compact = serde_json::from_str::<serde_json::Value>(arguments)
        .map(|value| value.to_string())
        .unwrap_or_else(|_| arguments.split_whitespace().collect::<Vec<_>>().join(" "));
    if compact.is_empty() || compact == "{}" || compact == "null" {
        return None;
    }
    if compact.chars().count() <= RAW_ARGUMENTS_CHARS {
        return Some(compact);
    }
    Some(format!(
        "{}\u{2026}",
        compact
            .chars()
            .take(RAW_ARGUMENTS_CHARS)
            .collect::<String>()
    ))
}

pub(crate) const FOOTER_MODEL_CHARS: usize = 28;

fn middle_truncate(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let keep = max.saturating_sub(1);
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let head_part: String = chars[..head].iter().collect();
    let tail_part: String = chars[chars.len() - tail..].iter().collect();
    format!("{head_part}\u{2026}{tail_part}")
}

fn completion_rate(message: &whelk_core::projection::TranscriptMessage) -> Option<f64> {
    let tokens = message
        .usage
        .as_ref()
        .and_then(|usage| usage.completion_tokens)?;
    match (message.first_delta_at_ms, message.ended_at_ms) {
        (Some(first), Some(ended)) if ended > first => {
            Some(tokens as f64 / ((ended - first) as f64 / 1000.0))
        }
        _ => None,
    }
}

fn elapsed_label(message: &whelk_core::projection::TranscriptMessage) -> Option<String> {
    match (message.started_at_ms, message.ended_at_ms) {
        (Some(started), Some(ended)) if ended >= started => {
            Some(format!("{:.1}s", (ended - started) as f64 / 1000.0))
        }
        _ => None,
    }
}

pub(crate) fn message_footer(
    message: &whelk_core::projection::TranscriptMessage,
    expanded: bool,
) -> Option<String> {
    let mut parts = Vec::new();
    if expanded {
        if let Some(model) = message.model.as_deref() {
            parts.push(model.to_string());
        }
        if let Some(server) = message.server.as_deref() {
            parts.push(format!("on {server}"));
        }
        if let Some(tokens) = message
            .usage
            .as_ref()
            .and_then(|usage| usage.completion_tokens)
        {
            parts.push(format!("{tokens} tokens"));
            if let Some(rate) = completion_rate(message) {
                parts.push(format!("{rate:.0} tok/s"));
            }
        }
        match message.stop_reason {
            Some(whelk_core::event::StopReason::Cancelled) => parts.push("stopped".to_string()),
            Some(whelk_core::event::StopReason::Length) => {
                parts.push("hit length limit".to_string())
            }
            _ => {}
        }
        if let Some(elapsed) = elapsed_label(message) {
            parts.push(elapsed);
        }
    } else {
        if let Some(model) = message.model.as_deref() {
            parts.push(middle_truncate(model, FOOTER_MODEL_CHARS));
        }
        if message.stop_reason == Some(whelk_core::event::StopReason::Cancelled) {
            parts.push("stopped".to_string());
        }
        if let Some(elapsed) = elapsed_label(message) {
            parts.push(elapsed);
        }
    }
    let sources = message.badged_source_count();
    if sources > 0 {
        parts.push(format!("{sources} sources"));
    }
    (!parts.is_empty()).then(|| parts.join(" \u{b7} "))
}

pub(crate) fn host_of(base_url: &str) -> String {
    let rest = base_url
        .split_once("://")
        .map_or(base_url, |(_, rest)| rest);
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or(rest)
        .to_string()
}

pub(crate) fn workspace_name(path: &str) -> String {
    let trimmed = path.trim();
    trimmed
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(trimmed)
        .to_string()
}

pub(crate) fn tool_call_lines(
    call: &ToolCallView,
    ledger: &Ledger,
    focused: bool,
) -> Vec<Line<'static>> {
    let ran = !(call.status == Some(ToolCallStatus::Completed) && call.result.is_none());
    let (glyph, glyph_color) = match call.status {
        None => ("\u{23f5}", ledger.secondary),
        Some(ToolCallStatus::Completed) if !ran => ("\u{2013}", ledger.secondary),
        Some(ToolCallStatus::Completed) => ("\u{2713}", ledger.success),
        Some(ToolCallStatus::Failed) => ("\u{2717}", ledger.failure),
        Some(ToolCallStatus::Cancelled) => ("\u{2298}", ledger.secondary),
        Some(ToolCallStatus::Unknown) => ("\u{23f5}", ledger.secondary),
    };
    let args = whelk_core::tool_summary::describe_tool_args(&call.name, &call.arguments);
    let lead = if focused { "\u{258c} " } else { "  " };
    let mut header = vec![
        Span::styled(
            format!("{lead}{glyph} "),
            Style::default().fg(if focused { ledger.accent } else { glyph_color }),
        ),
        Span::styled(call.name.clone(), Style::default().fg(ledger.foreground)),
    ];
    if let Some(source) = call.source.as_ref().filter(|source| source.badged) {
        header.push(Span::styled(
            format!("  \u{2601} {}", source.connector_id),
            Style::default().fg(ledger.secondary),
        ));
        if let Some(label) = source.tier.as_deref().and_then(connector_tier_label) {
            header.push(Span::styled(
                format!(" {label}"),
                Style::default().fg(ledger.secondary),
            ));
        }
    }
    if let Some(summary) = args
        .summary
        .clone()
        .or_else(|| raw_arguments(&call.arguments))
    {
        header.push(Span::styled(
            format!("  {summary}"),
            Style::default().fg(ledger.secondary),
        ));
    }
    if !ran {
        header.push(Span::styled(
            "  not executed",
            Style::default().fg(ledger.secondary),
        ));
    }
    let mut out = vec![Line::from(header)];
    out.extend(child_session_lines(call, ledger, focused));

    let answer = call
        .result
        .clone()
        .and_then(|result| whelk_core::brain::brain_answer(call.name.clone(), result));
    if let Some(answer) = answer {
        out.extend(brain_lines(
            &answer.facts,
            &answer.entities,
            false,
            answer.abstained,
            answer.reason.as_deref(),
            ledger,
        ));
        return out;
    }

    let budget = if focused {
        TOOL_OUTPUT_LINES_FOCUSED
    } else {
        TOOL_OUTPUT_LINES
    };
    let (rows, truncated) = tool_output_lines(call, ledger, budget, args.language.as_deref());
    out.extend(rows);
    if truncated {
        out.push(Line::styled(
            "      … more lines".to_string(),
            Style::default().fg(ledger.secondary),
        ));
    }
    out.extend(model_view_lines(call, ledger));
    out
}

pub(crate) fn model_view_lines(call: &ToolCallView, ledger: &Ledger) -> Vec<Line<'static>> {
    let Some(view) = &call.model_view else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    let mut note = |sentence: &'static str, detail: String| {
        lines.push(Line::styled(
            format!("      {sentence}"),
            Style::default().fg(ledger.foreground),
        ));
        lines.push(Line::styled(
            format!("      {detail}"),
            Style::default().fg(ledger.secondary),
        ));
    };
    if !view.fields.is_empty() {
        note(
            "Only these fields of the result reached the model.",
            view.fields.join(", "),
        );
    }
    if let Some(file) = &view.file {
        note(
            "Only a workspace file path and the first lines reached the model.",
            file.clone(),
        );
    }
    if !view.redacted.is_empty() {
        note(
            "These rules removed text before the result reached the model.",
            view.redaction_summary(),
        );
    }
    lines
}

pub(crate) fn brain_lines(
    facts: &[whelk_core::brain::BrainFact],
    entities: &[whelk_core::brain::BrainEntity],
    cited: bool,
    abstained: bool,
    reason: Option<&str>,
    ledger: &Ledger,
) -> Vec<Line<'static>> {
    let badge = if cited {
        "    Cited from the org brain, on your server"
    } else {
        "    Org brain, on your server"
    };
    let mut lines = vec![Line::styled(badge, Style::default().fg(ledger.secondary))];
    if abstained {
        lines.push(Line::styled(
            format!(
                "    {}",
                whelk_core::brain::brain_abstain_line(reason.map(str::to_string))
            ),
            Style::default().fg(ledger.foreground),
        ));
        return lines;
    }
    for entity in entities {
        let text = entity
            .summary
            .as_ref()
            .map_or(entity.name.clone(), |summary| {
                format!("{}: {summary}", entity.name)
            });
        lines.push(Line::styled(
            format!("    {text}"),
            Style::default().fg(ledger.foreground),
        ));
    }
    for fact in facts {
        lines.push(Line::styled(
            format!("    {}", fact.text),
            Style::default().fg(ledger.foreground),
        ));
        let validity =
            whelk_core::brain::fact_validity(fact.valid_at.clone(), fact.invalid_at.clone());
        lines.push(Line::styled(
            format!("      {}", validity.label),
            Style::default().fg(ledger.secondary),
        ));
        for source in &fact.sources {
            lines.push(Line::styled(
                format!(
                    "      {}",
                    whelk_core::brain::brain_source_line(source.clone())
                ),
                Style::default().fg(ledger.secondary),
            ));
        }
    }
    lines
}

pub(crate) fn child_session_lines(
    call: &ToolCallView,
    ledger: &Ledger,
    focused: bool,
) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    for (index, child) in call.children.iter().enumerate() {
        let (glyph, color, word) = if child.status.is_none() && child.waiting {
            ("\u{25cf}", ledger.accent, "waiting for you")
        } else {
            match child.status {
                None => ("\u{23f5}", ledger.secondary, "working"),
                Some(ToolCallStatus::Completed) => ("\u{2713}", ledger.success, "done"),
                Some(ToolCallStatus::Failed) => ("\u{2717}", ledger.failure, "failed"),
                Some(ToolCallStatus::Cancelled) => ("\u{2298}", ledger.secondary, "cancelled"),
                Some(ToolCallStatus::Unknown) => ("\u{2298}", ledger.secondary, "stopped"),
            }
        };
        let prompt = child.prompt.lines().next().unwrap_or_default().trim();
        let prompt: String = prompt.chars().take(72).collect();
        let key = if focused && index < 9 {
            format!("Alt+{} ", index + 1)
        } else {
            String::new()
        };
        out.push(Line::from(vec![
            Span::styled(
                format!("    \u{2502} {key}{glyph} "),
                Style::default().fg(color),
            ),
            Span::styled(prompt, Style::default().fg(ledger.foreground)),
            Span::styled(format!("  {word}"), Style::default().fg(ledger.secondary)),
        ]));
        if let Some(answer) = child.answer.as_deref().filter(|a| !a.trim().is_empty()) {
            let first: String = answer
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(96)
                .collect();
            out.push(Line::styled(
                format!("    \u{2502}   {first}"),
                Style::default().fg(ledger.foreground),
            ));
        }
    }
    if focused && !call.children.is_empty() {
        out.push(Line::styled(
            "    Alt+number opens that child session.".to_string(),
            Style::default().fg(ledger.secondary),
        ));
    }
    out
}

pub(crate) fn cached_tool_call_lines(
    app: &App,
    call: &ToolCallView,
    ledger: &Ledger,
    focused: bool,
    message_id: &whelk_core::event::MessageId,
) -> Vec<Line<'static>> {
    let key = (message_id.clone(), call.id.clone());
    let mut cards = app.tool_cards.borrow_mut();
    if let Some(card) = cards.get(&key) {
        if card.focused == focused && card.ledger == *ledger && card.revision == call.revision {
            return card.lines.clone();
        }
    }
    let lines = tool_call_lines(call, ledger, focused);
    cards.insert(
        key,
        ToolCard {
            revision: call.revision,
            focused,
            ledger: *ledger,
            lines: lines.clone(),
        },
    );
    lines
}

pub(crate) fn text_lines(text: &str, indent: &str, style: Style) -> Vec<Line<'static>> {
    text.split('\n')
        .map(|row| Line::styled(format!("{indent}{row}"), style))
        .collect()
}

pub(crate) fn span_style(
    span: &whelk_core::markdown::MarkdownSpan,
    ledger: &Ledger,
) -> (String, Style) {
    use whelk_core::markdown::MarkdownSpan;
    let plain = Style::default().fg(ledger.foreground);
    match span {
        MarkdownSpan::Text { text } => (text.clone(), plain),
        MarkdownSpan::Bold { text } => (text.clone(), plain.add_modifier(Modifier::BOLD)),
        MarkdownSpan::Italic { text } => (text.clone(), plain.add_modifier(Modifier::ITALIC)),
        MarkdownSpan::Code { text } => (text.clone(), plain.add_modifier(Modifier::BOLD)),
        MarkdownSpan::Link { text, .. } => (text.clone(), plain.add_modifier(Modifier::UNDERLINED)),
    }
}

pub(crate) fn markdown_spans(
    lead: Vec<Span<'static>>,
    spans: &[whelk_core::markdown::MarkdownSpan],
    ledger: &Ledger,
    extra: Modifier,
) -> Line<'static> {
    let mut line = lead;
    for span in spans {
        let (text, style) = span_style(span, ledger);
        line.push(Span::styled(text, style.add_modifier(extra)));
    }
    Line::from(line)
}

pub(crate) fn prose_lines(text: &str, ledger: &Ledger) -> Vec<Line<'static>> {
    blocks_to_lines(whelk_core::markdown::parse_blocks(text.to_string()), ledger)
}

pub(crate) fn blocks_to_lines(
    blocks: Vec<whelk_core::markdown::MarkdownBlock>,
    ledger: &Ledger,
) -> Vec<Line<'static>> {
    use whelk_core::markdown::MarkdownBlock;
    let mut lines = Vec::new();
    let mut listing = false;
    for (index, block) in blocks.into_iter().enumerate() {
        let bullet = matches!(block, MarkdownBlock::Bullet { .. });
        if index > 0 && !(bullet && listing) {
            lines.push(Line::from(""));
        }
        listing = bullet;
        match block {
            MarkdownBlock::Heading { spans, .. } => {
                lines.push(markdown_spans(Vec::new(), &spans, ledger, Modifier::BOLD))
            }
            MarkdownBlock::Paragraph { spans } => lines.push(markdown_spans(
                Vec::new(),
                &spans,
                ledger,
                Modifier::empty(),
            )),
            MarkdownBlock::Bullet { marker, spans } => {
                let marker = if marker.is_empty() {
                    whelk_core::markdown::BULLET_GLYPH.to_string()
                } else {
                    marker
                };
                lines.push(markdown_spans(
                    vec![Span::styled(
                        format!("  {marker} "),
                        Style::default().fg(ledger.secondary),
                    )],
                    &spans,
                    ledger,
                    Modifier::empty(),
                ));
            }
            MarkdownBlock::Quote { spans } => lines.push(markdown_spans(
                vec![Span::styled(
                    "\u{2502} ".to_string(),
                    Style::default().fg(ledger.hairline),
                )],
                &spans,
                ledger,
                Modifier::empty(),
            )),
            MarkdownBlock::Code { language, text } => {
                let lang = Some(language.as_str()).filter(|it| !it.is_empty());
                lines.extend(text.split('\n').map(|row| code_row(row, ledger, lang)));
            }
        }
    }
    lines
}

pub(crate) fn cached_prose_lines(
    app: &App,
    message_id: &whelk_core::event::MessageId,
    segment: usize,
    text: &str,
    ledger: &Ledger,
) -> Vec<Line<'static>> {
    let key = (message_id.clone(), segment);
    let mut streams = app.prose_streams.borrow_mut();
    let entry = streams
        .entry(key)
        .or_insert_with(|| ProseStream::new(*ledger));
    if entry.ledger != *ledger {
        *entry = ProseStream::new(*ledger);
    }
    let chunks = entry.stream.advance(text.to_string());
    if chunks.reset {
        entry.blocks.clear();
    }
    entry
        .blocks
        .extend(whelk_core::markdown::parse_blocks(chunks.closed));
    let mut blocks = entry.blocks.clone();
    blocks.extend(whelk_core::markdown::parse_blocks(chunks.open));
    blocks_to_lines(blocks, ledger)
}

pub(crate) fn message_lines(
    app: &App,
    message: &whelk_core::projection::TranscriptMessage,
    brain_calls: &[whelk_core::brain::BrainCall],
    room: (u16, u16),
    fold: &MessageFold,
) -> (Vec<Line<'static>>, Option<usize>) {
    let ledger = app.ledger;
    let mut lines = match council_section_lines(app, message) {
        Some(section) => section,
        None => vec![Line::styled(
            match message.role {
                Role::User if app.watching.is_some() => "OWNER",
                Role::User => "YOU",
                _ => "WHELK",
            },
            Style::default().fg(ledger.secondary),
        )],
    };
    if let Some(turn) = &fold.turn {
        lines.push(turn_summary_line(app, turn));
    }
    lines.extend(app.document_card_lines(message, fold));
    let mut focus_line = None;
    for (index, segment) in message.segments.iter().enumerate() {
        match segment {
            Segment::Text(text) if message.role == Role::User => {
                lines.extend(text_lines(text, "", Style::default().fg(ledger.foreground)))
            }
            Segment::Text(text) => {
                lines.extend(cached_prose_lines(app, &message.id, index, text, &ledger))
            }
            Segment::Reasoning(text) => lines.extend(text_lines(
                text,
                "  ",
                Style::default().fg(ledger.secondary),
            )),
            Segment::ToolCall(call) => {
                let focused = app.tool_focus.as_ref() == Some(&call.id);
                if focused {
                    focus_line = Some(lines.len());
                }
                lines.extend(cached_tool_call_lines(
                    app,
                    call,
                    &ledger,
                    focused,
                    &message.id,
                ));
            }
        }
    }
    if !brain_calls.is_empty() {
        let text = message
            .segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        let cited = whelk_core::brain::brain_citations(text, brain_calls.to_vec());
        if !cited.is_empty() {
            lines.extend(brain_lines(&cited, &[], true, false, None, &ledger));
        }
    }
    if let Some(error) = &message.error {
        lines.extend(text_lines(
            &error.display_message(),
            "",
            Style::default().fg(ledger.failure),
        ));
    }
    for snapshot in &message.mentions {
        lines.push(Line::styled(
            mention_badge(snapshot),
            Style::default().fg(ledger.secondary),
        ));
    }
    if let Some(footer) = message_footer(message, app.footer_detail) {
        lines.push(Line::styled(footer, Style::default().fg(ledger.secondary)));
    }
    if message.role == Role::Assistant && message.is_streaming() {
        if let Some(label) = whelk_core::work_turn::progress_label(message, now_ms()) {
            lines.push(Line::styled(label, Style::default().fg(ledger.secondary)));
        }
    }
    if app.first_answer.as_deref() == Some(message.id.0.as_str()) {
        lines.push(Line::from(""));
        if crate::tuck::fits(room.0, room.1) {
            lines.extend(crate::tuck::lines(&ledger));
        }
        lines.push(Line::styled(
            crate::tuck::FIRST_ANSWER_SENTENCE,
            Style::default().fg(ledger.foreground),
        ));
    }
    lines.push(Line::from(""));
    (lines, focus_line)
}

/// The council render for the terminal (WHK-608): the stacked, sectioned
/// idiom. A council opinion gets a `COUNCIL` header with its seat and exposure
/// badge; the synthesis gets a `SYNTHESIS` header, preceded by the peer
/// rankings. A cloud seat that left the perimeter wears the Shell color.
fn council_section_lines(
    app: &App,
    message: &whelk_core::projection::TranscriptMessage,
) -> Option<Vec<Line<'static>>> {
    let ledger = app.ledger;
    let council = app.transcript.councils.iter().find(|council| {
        council
            .opinions
            .iter()
            .any(|column| column.message_id == message.id)
            || council.synthesis.as_ref() == Some(&message.id)
    })?;
    let is_synthesis = council.synthesis.as_ref() == Some(&message.id);
    let mut lines: Vec<Line<'static>> = Vec::new();

    if is_synthesis {
        lines.extend(council_ranking_lines(council, &ledger));
        let mut spans = vec![Span::styled(
            "SYNTHESIS",
            Style::default().fg(ledger.secondary),
        )];
        if let Some(chairman) = &council.chairman {
            spans.push(Span::styled(
                format!("  {chairman}"),
                Style::default().fg(ledger.secondary),
            ));
        }
        lines.push(Line::from(spans));
        return Some(lines);
    }

    let server = council
        .opinions
        .iter()
        .find(|column| column.message_id == message.id)
        .map(|column| column.server.clone())
        .unwrap_or_default();
    let seat = council.seats.iter().find(|seat| seat.server == server);
    let exposure = seat.and_then(|seat| seat.exposure.as_deref()).unwrap_or("");
    let is_cloud = exposure.eq_ignore_ascii_case("cloud");
    let mut spans = vec![
        Span::styled("COUNCIL", Style::default().fg(ledger.secondary)),
        Span::styled(
            format!("  {server}"),
            Style::default().fg(ledger.foreground),
        ),
    ];
    if !exposure.is_empty() {
        let color = if is_cloud {
            ledger.work
        } else {
            ledger.secondary
        };
        spans.push(Span::styled(
            format!("  {}", exposure.to_uppercase()),
            Style::default().fg(color),
        ));
    }
    if let Some(model) = seat.map(|seat| seat.model.clone()) {
        spans.push(Span::styled(
            format!("  {model}"),
            Style::default().fg(ledger.secondary),
        ));
    }
    lines.push(Line::from(spans));

    // When there is no chairman, the rankings follow the last opinion.
    if council.synthesis.is_none()
        && council.opinions.last().map(|column| &column.message_id) == Some(&message.id)
    {
        lines.extend(council_ranking_lines(council, &ledger));
    }
    Some(lines)
}

fn council_ranking_lines(
    council: &whelk_core::projection::CouncilView,
    ledger: &crate::theme::Ledger,
) -> Vec<Line<'static>> {
    if council.rankings.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![Line::styled(
        "PEER REVIEW",
        Style::default().fg(ledger.secondary),
    )];
    for ranking in &council.rankings {
        lines.push(Line::styled(
            format!("  {}  {}", ranking.ranker, ranking.ranked.join(" > ")),
            Style::default().fg(ledger.secondary),
        ));
    }
    lines.push(Line::from(""));
    lines
}

pub(crate) fn holding_turn(folds: &[MessageFold], index: usize) -> Option<WorkTurn> {
    folds[index]
        .folded
        .then(|| folds[..=index].iter().rev().find_map(|fold| fold.turn))
        .flatten()
}

pub(crate) fn last_answer(transcript: &whelk_core::projection::TranscriptState) -> Option<String> {
    let index = transcript
        .messages
        .iter()
        .rposition(|message| message.role == Role::Assistant)?;
    let folds = whelk_core::work_turn::work_turns(transcript);
    Some(match holding_turn(&folds, index) {
        Some(turn) => whelk_core::work_turn::answer_text(transcript, &folds, &turn),
        None => transcript.messages[index].text(),
    })
}

pub(crate) fn turn_summary_line(app: &App, turn: &WorkTurn) -> Line<'static> {
    let ledger = app.ledger;
    let status = match turn.phase {
        TurnPhase::Working => "working\u{2026}".to_string(),
        TurnPhase::RunningTool => turn
            .live_tool
            .and_then(|step| {
                match app.transcript.messages[step.message as usize]
                    .segments
                    .get(step.step as usize)
                {
                    Some(Segment::ToolCall(call)) => Some(format!("{} running", call.name)),
                    _ => None,
                }
            })
            .unwrap_or_else(|| "running a tool".to_string()),
        TurnPhase::AwaitingApproval => "waiting for you".to_string(),
        TurnPhase::Done => "done".to_string(),
        TurnPhase::Stopped => "stopped".to_string(),
    };
    let mut spans = vec![
        Span::styled("\u{258c} ", Style::default().fg(ledger.work)),
        Span::styled(status, Style::default().fg(ledger.foreground)),
        Span::styled(
            format!("  TOOLS: {}", turn.tools),
            Style::default().fg(ledger.secondary),
        ),
    ];
    if turn.failed > 0 {
        spans.push(Span::styled(
            format!("  FAILED: {}", turn.failed),
            Style::default().fg(ledger.failure),
        ));
    }
    Line::from(spans)
}

pub(crate) fn transcript_mode(
    transcript: &whelk_core::projection::TranscriptState,
) -> whelk_core::session_mode::SessionMode {
    whelk_core::session_mode::SessionMode::of(
        transcript
            .boundaries
            .last()
            .is_some_and(|boundary| boundary.armed),
    )
}

pub(crate) fn turn_error_lines(app: &App) -> Vec<Line<'static>> {
    let Some(error) = &app.transcript.turn_error else {
        return Vec::new();
    };
    let mut lines = text_lines(
        &error.display_message(),
        "",
        Style::default().fg(app.ledger.failure),
    );
    let off_connector = (error.message_key == Some(whelk_core::event::ErrorReason::ConnectorOff))
        .then(|| {
            error
                .message_args
                .as_ref()
                .and_then(|args| args.get("name"))
        })
        .flatten();
    if let Some(name) = off_connector {
        lines.push(Line::styled(
            format!("^K, then Turn on {name}, turns it on and retries the turn."),
            Style::default().fg(app.ledger.accent),
        ));
    } else {
        lines.push(Line::styled(
            "^K, then Retry the last turn, sends it again.",
            Style::default().fg(app.ledger.accent),
        ));
    }
    lines.extend(app.route_offer_lines());
    lines
}

pub(crate) fn cancelled_turn_lines(app: &App) -> Vec<Line<'static>> {
    let transcript = &app.transcript;
    if !transcript.phase.is_idle() {
        return Vec::new();
    }
    let stopped = transcript
        .messages
        .iter()
        .rev()
        .find(|message| message.role == whelk_core::event::Role::Assistant)
        .is_some_and(|message| {
            message.stop_reason == Some(whelk_core::event::StopReason::Cancelled)
        });
    if !stopped {
        return Vec::new();
    }
    vec![
        Line::styled(
            "You stopped this turn.",
            Style::default().fg(app.ledger.foreground),
        ),
        Line::styled(
            "^K, then Retry the last turn, sends it again.",
            Style::default().fg(app.ledger.secondary),
        ),
    ]
}

pub(crate) fn permission_lines(app: &App) -> Vec<Line<'static>> {
    let ledger = app.ledger;
    let mut lines = Vec::new();
    if app.transcript.messages.is_empty() {
        lines.push(Line::styled(
            "Nothing here yet. ^B starts a chat.",
            Style::default().fg(ledger.secondary),
        ));
    }
    let Some(request) = &app.transcript.pending_permission else {
        return lines;
    };
    let plain = Style::default().fg(ledger.foreground);
    let quiet = Style::default().fg(ledger.secondary);
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "  NEEDS YOU",
        plain.add_modifier(Modifier::BOLD),
    ));
    if let Some(host) = app
        .current()
        .and_then(|conversation| app.armed.get(&conversation.id))
        .map(|session| host_of(&session.base_url))
    {
        lines.push(Line::styled(format!("  the agent on {host} asks"), quiet));
    }
    lines.extend(text_lines(&request.title, "  ", plain));
    if let Some(badge) = request.reversibility.and_then(|class| class.label()) {
        lines.push(Line::styled(format!("  {badge}"), quiet));
    }
    if let Some(anchor) = &request.anchor {
        lines.extend(text_lines(&anchor.summary, "  ", plain));
        for item in &anchor.fields {
            lines.push(Line::styled(
                format!("  {}: {}", item.label, item.value),
                quiet,
            ));
        }
        if let Some(body) = &anchor.body {
            lines.extend(text_lines(body, "  ", quiet));
        }
    }
    if let Some(detail) = &request.detail {
        lines.extend(text_lines(detail, "  ", plain));
    }
    if let Some(directory) = &request.working_directory {
        lines.push(Line::styled(format!("  in {directory}"), quiet));
    }
    if let Some(kind) = &request.kind {
        lines.push(Line::styled(format!("  kind: {kind}"), quiet));
    }
    if let Some(patterns) = request.patterns.as_ref().filter(|it| !it.is_empty()) {
        lines.push(Line::styled(
            format!("  patterns: {}", patterns.join(", ")),
            quiet,
        ));
    }
    if let Some(scope) = request.always_scope.as_ref().filter(|it| !it.is_empty()) {
        lines.push(Line::styled(
            format!("  Allowing for this session covers {}", scope.join(", ")),
            quiet,
        ));
    }
    if let Some(choice) = app
        .responding_option
        .filter(|&index| index < request.options.len())
    {
        let option = &request.options[choice];
        let denied = option.kind == whelk_core::event::PermissionOptionKind::Deny;
        let mark = if denied { "\u{2715}" } else { "\u{2713}" };
        let tint = if denied {
            ledger.failure
        } else {
            ledger.success
        };
        lines.push(Line::from(vec![
            Span::styled(format!("  {mark} "), Style::default().fg(tint)),
            Span::styled(option.label.clone(), plain),
        ]));
        lines.push(Line::styled("  Answering\u{2026}", quiet));
        return lines;
    }
    for (index, option) in request.options.iter().enumerate() {
        lines.push(Line::styled(
            format!("  {}  {}", index + 1, option.label),
            plain,
        ));
    }
    lines.push(if app.approval_focus {
        Line::from(vec![
            Span::styled("\u{258c} ", Style::default().fg(ledger.accent)),
            Span::styled(
                format!(
                    "Press 1 to {} to answer. Esc returns to the message.",
                    request.options.len()
                ),
                quiet,
            ),
        ])
    } else {
        Line::styled("  Press Tab to answer, then a number.", quiet)
    });
    lines
}

pub(crate) fn wrapped_rows(lines: &[Line<'static>], width: u16) -> Vec<usize> {
    lines
        .iter()
        .map(|line| {
            Paragraph::new(line.clone())
                .wrap(Wrap { trim: false })
                .line_count(width.max(1))
        })
        .collect()
}

pub(crate) fn holds_tool(
    message: &whelk_core::projection::TranscriptMessage,
    id: &whelk_core::event::ToolCallId,
) -> bool {
    message
        .segments
        .iter()
        .any(|segment| matches!(segment, Segment::ToolCall(call) if &call.id == id))
}

pub(crate) fn refresh_rows(app: &App, room: (u16, u16)) {
    let ledger = app.ledger;
    let brain_calls = whelk_core::brain::calls_in(&app.transcript.messages);
    let mut rows = app.transcript_rows.borrow_mut();
    if *app.brain_seen.borrow() != brain_calls {
        rows.clear();
        *app.brain_seen.borrow_mut() = brain_calls.clone();
    }
    let tuck = crate::tuck::fits(room.0, room.1);
    let folds = whelk_core::work_turn::work_turns(&app.transcript);
    let mut live_cards = std::collections::HashSet::new();
    rows.truncate(app.transcript.messages.len());
    for (index, message) in app.transcript.messages.iter().enumerate() {
        for segment in &message.segments {
            if let Segment::ToolCall(call) = segment {
                live_cards.insert((message.id.clone(), call.id.clone()));
            }
        }
        let focus = app.tool_focus.clone().filter(|id| holds_tool(message, id));
        let first_answer = app.first_answer.as_deref() == Some(message.id.0.as_str());
        let fold = folds[index].clone();
        let current = rows.get(index).is_some_and(|built| {
            built.key.focus == focus
                && built.key.fold == fold
                && built.key.ledger == ledger
                && built.key.width == room.0
                && built.key.first_answer == first_answer
                && built.key.tuck == tuck
                && built.key.message == *message
        });
        if current {
            continue;
        }
        let (lines, focus_line) = message_lines(app, message, &brain_calls, room, &fold);
        let counts = wrapped_rows(&lines, room.0);
        let built = MessageRows {
            key: MessageKey {
                message: message.clone(),
                fold,
                focus,
                ledger,
                width: room.0,
                first_answer,
                tuck,
            },
            total: counts.iter().sum(),
            rows: counts,
            lines,
            focus_line,
        };
        if index < rows.len() {
            rows[index] = built;
        } else {
            rows.push(built);
        }
    }
    app.tool_cards
        .borrow_mut()
        .retain(|key, _| live_cards.contains(key));
    let live_messages: std::collections::HashSet<_> = app
        .transcript
        .messages
        .iter()
        .map(|message| message.id.clone())
        .collect();
    app.prose_streams
        .borrow_mut()
        .retain(|(id, _), _| live_messages.contains(id));
}

pub(crate) struct Chunk<'a> {
    lines: &'a [Line<'static>],
    rows: &'a [usize],
    total: usize,
    focus_line: Option<usize>,
}

pub(crate) struct Window {
    lines: Vec<Line<'static>>,
    skip: usize,
    bottom: usize,
}

pub(crate) fn transcript_window(app: &App, room: (u16, u16)) -> Window {
    refresh_rows(app, room);
    let built = app.transcript_rows.borrow();
    let mut tail = turn_error_lines(app);
    tail.extend(cancelled_turn_lines(app));
    tail.extend(follow_ups::follow_up_lines(app));
    tail.extend(permission_lines(app));
    let tail_rows = wrapped_rows(&tail, room.0);
    let mut chunks: Vec<Chunk> = built
        .iter()
        .map(|it| Chunk {
            lines: &it.lines,
            rows: &it.rows,
            total: it.total,
            focus_line: it.focus_line,
        })
        .collect();
    chunks.push(Chunk {
        lines: &tail,
        rows: &tail_rows,
        total: tail_rows.iter().sum(),
        focus_line: None,
    });

    let total: usize = chunks.iter().map(|chunk| chunk.total).sum();
    let mut before = 0;
    let mut focus_row = None;
    for chunk in &chunks {
        if let Some(line) = chunk.focus_line {
            focus_row = Some(before + chunk.rows[..line].iter().sum::<usize>());
        }
        before += chunk.total;
    }
    let height = room.1 as usize;
    let bottom = total.saturating_sub(height);
    let offset = app
        .transcript_scroll
        .or(focus_row)
        .map_or(bottom, |at| at.min(bottom));

    let mut lines = Vec::new();
    let mut skip = offset;
    let mut first_skip = 0;
    let mut taken = 0;
    'chunks: for chunk in &chunks {
        if lines.is_empty() && skip >= chunk.total {
            skip -= chunk.total;
            continue;
        }
        for (line, count) in chunk.lines.iter().zip(chunk.rows.iter()) {
            if lines.is_empty() {
                if skip >= *count {
                    skip -= count;
                    continue;
                }
                first_skip = skip;
            }
            lines.push(line.clone());
            taken += count;
            if taken >= first_skip + height {
                break 'chunks;
            }
        }
    }
    Window {
        lines,
        skip: first_skip,
        bottom,
    }
}

pub(crate) fn empty_sentence(app: &App) -> Option<&'static str> {
    if !app.transcript.messages.is_empty() || app.transcript.pending_permission.is_some() {
        return None;
    }
    if app.record.store.servers().is_ok_and(|rows| rows.is_empty()) {
        return Some("Add a server with ^N, and this chat has somewhere to go.");
    }
    app.conversations
        .is_empty()
        .then_some("Start a chat and ask anything. Your record stays on this device.")
}

pub(crate) fn draw_transcript(frame: &mut Frame, area: Rect, app: &App) -> (usize, usize) {
    let ledger = app.ledger;
    let title = app
        .current()
        .map(|it| format!(" {} ", it.title))
        .unwrap_or_else(|| " Whelk ".to_string());
    let block = hairline(ledger, &title);
    let inside = block.inner(area);
    frame.render_widget(block, area);
    let page = (inside.height as usize).saturating_sub(2).max(1);
    if let Some(sentence) = empty_sentence(app) {
        let mut lines = vec![Line::styled(
            format!("  {sentence}"),
            Style::default().fg(ledger.foreground),
        )];
        let has_server = app
            .record
            .store
            .servers()
            .is_ok_and(|rows| !rows.is_empty());
        if has_server && app.conversations.is_empty() {
            lines.push(Line::styled(
                "  Start a chat: press ^B.",
                Style::default().fg(ledger.accent),
            ));
        }
        let rest = crate::tuck::draw_above(frame, inside, &ledger, lines.len() as u16 + 1);
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), rest);
        return (0, page);
    }
    let window = transcript_window(app, (inside.width, inside.height));
    frame.render_widget(
        Paragraph::new(window.lines)
            .wrap(Wrap { trim: false })
            .scroll((window.skip.min(u16::MAX as usize) as u16, 0)),
        inside,
    );
    (window.bottom, page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_inside_the_column_keeps_one_row_and_a_wider_line_wraps() {
        let narrow = Line::from("hello");
        assert_eq!(wrapped_rows(&[narrow], 20), vec![1]);
        let wide = Line::from("one two three four five six seven eight nine ten");
        let rows = wrapped_rows(&[wide], 10);
        assert!(
            rows[0] > 1,
            "a line wider than the column takes more than one row"
        );
    }

    #[test]
    fn a_zero_width_column_is_treated_as_one_column() {
        let rows = wrapped_rows(&[Line::from("abc")], 0);
        assert!(rows[0] >= 1, "a zero width column never divides by zero");
    }

    #[test]
    fn streamed_prose_matches_one_parse_of_the_whole_text() {
        let ledger = crate::theme::LIGHT;
        let full = "# Title\n\nThe first paragraph.\n\n- one\n- two\n\n```rust\nlet x = 1;\n```\n\nThe last paragraph.";
        let once = prose_lines(full, &ledger);

        let stream = whelk_core::markdown::MarkdownStream::new();
        let mut closed = Vec::new();
        let mut streamed = Vec::new();
        let mut end = 1;
        while end <= full.len() {
            while !full.is_char_boundary(end) {
                end += 1;
            }
            let chunks = stream.advance(full[..end].to_string());
            if chunks.reset {
                closed.clear();
            }
            closed.extend(whelk_core::markdown::parse_blocks(chunks.closed));
            let mut blocks = closed.clone();
            blocks.extend(whelk_core::markdown::parse_blocks(chunks.open));
            streamed = blocks_to_lines(blocks, &ledger);
            end += 1;
        }
        assert_eq!(
            streamed, once,
            "growing the text delta by delta matches one parse"
        );
    }
}
