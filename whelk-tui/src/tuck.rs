use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use crate::theme::Ledger;

const ART: &str = include_str!("tuck.txt");

pub const FIRST_ANSWER_KEY: &str = "first_answer_message_id";
pub const FIRST_ANSWER_SENTENCE: &str = "First answer, from a model you run.";
const INDENT: u16 = 2;

fn rows() -> Vec<Vec<char>> {
    ART.lines().map(|line| line.chars().collect()).collect()
}

pub fn width() -> u16 {
    rows().first().map_or(0, |row| row.len() as u16) + INDENT
}

pub fn height() -> u16 {
    (rows().len() as u16).div_ceil(2)
}

pub fn fits(room_width: u16, room_height: u16) -> bool {
    room_width >= width() && room_height >= height()
}

fn color(ledger: &Ledger, role: char) -> Color {
    match role {
        'o' => ledger.foreground,
        'c' => ledger.work,
        'b' => ledger.surface,
        's' => ledger.hairline,
        _ => Color::Reset,
    }
}

fn cell(top: Color, bottom: Color) -> Span<'static> {
    match (top, bottom) {
        (Color::Reset, Color::Reset) => Span::raw(" "),
        (top, Color::Reset) => Span::styled("\u{2580}", Style::default().fg(top)),
        (Color::Reset, bottom) => Span::styled("\u{2584}", Style::default().fg(bottom)),
        (top, bottom) => Span::styled("\u{2580}", Style::default().fg(top).bg(bottom)),
    }
}

pub fn lines(ledger: &Ledger) -> Vec<Line<'static>> {
    let rows = rows();
    rows.chunks(2)
        .map(|pair| {
            let blank = Vec::new();
            let bottom = pair.get(1).unwrap_or(&blank);
            let mut spans = vec![Span::raw(" ".repeat(INDENT as usize))];
            spans.extend(pair[0].iter().enumerate().map(|(index, role)| {
                cell(
                    color(ledger, *role),
                    color(ledger, bottom.get(index).copied().unwrap_or('.')),
                )
            }));
            Line::from(spans)
        })
        .collect()
}

pub fn draw_above(frame: &mut Frame, area: Rect, ledger: &Ledger, keep: u16) -> Rect {
    if !fits(area.width, area.height.saturating_sub(keep + 1)) {
        return area;
    }
    let figure = Rect {
        height: height(),
        ..area
    };
    frame.render_widget(Paragraph::new(lines(ledger)), figure);
    Rect {
        y: area.y + height() + 1,
        height: area.height - height() - 1,
        ..area
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT};

    #[test]
    fn each_role_takes_its_token_and_paper_is_the_terminal_ground() {
        for ledger in [LIGHT, DARK] {
            assert_eq!(color(&ledger, 'o'), ledger.foreground);
            assert_eq!(color(&ledger, 'c'), ledger.work);
            assert_eq!(color(&ledger, 'b'), ledger.surface);
            assert_eq!(color(&ledger, 's'), ledger.hairline);
            assert_eq!(color(&ledger, 'p'), Color::Reset);
            assert_eq!(color(&ledger, '.'), Color::Reset);
        }
    }

    #[test]
    fn two_pixel_rows_share_one_half_block_cell() {
        let both = cell(LIGHT.foreground, LIGHT.work);
        assert_eq!(both.content, "\u{2580}");
        assert_eq!(both.style.fg, Some(LIGHT.foreground));
        assert_eq!(both.style.bg, Some(LIGHT.work));
        let below = cell(Color::Reset, LIGHT.work);
        assert_eq!(below.content, "\u{2584}");
        assert_eq!(below.style.fg, Some(LIGHT.work));
        assert_eq!(below.style.bg, None);
        let above = cell(LIGHT.surface, Color::Reset);
        assert_eq!(above.content, "\u{2580}");
        assert_eq!(above.style.bg, None);
        assert_eq!(cell(Color::Reset, Color::Reset).content, " ");
    }

    #[test]
    fn the_figure_is_drawn_from_the_generated_art_and_in_the_work_token() {
        let drawn = lines(&DARK);
        assert_eq!(drawn.len() as u16, height());
        assert!(drawn.iter().all(|line| line.width() as u16 == width()));
        assert!(drawn
            .iter()
            .flat_map(|line| line.spans.iter())
            .any(|span| span.style.fg == Some(DARK.work) || span.style.bg == Some(DARK.work)));
    }

    #[test]
    fn a_pane_too_small_for_the_figure_keeps_only_the_sentence() {
        assert!(fits(width(), height()));
        assert!(!fits(width() - 1, height()));
        assert!(!fits(width(), height() - 1));
        let backend = ratatui::backend::TestBackend::new(width(), height() + 2);
        let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
        let mut rest = Rect::default();
        terminal
            .draw(|frame| rest = draw_above(frame, frame.area(), &LIGHT, 3))
            .expect("drawn");
        assert_eq!(rest, Rect::new(0, 0, width(), height() + 2));
        let backend = ratatui::backend::TestBackend::new(width(), height() + 4);
        let mut terminal = ratatui::Terminal::new(backend).expect("a test terminal");
        terminal
            .draw(|frame| rest = draw_above(frame, frame.area(), &LIGHT, 3))
            .expect("drawn");
        assert_eq!(rest, Rect::new(0, height() + 1, width(), 3));
    }
}
