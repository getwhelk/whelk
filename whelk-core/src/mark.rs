#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct MarkPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MarkForm {
    Full,
    Medium,
    Reduced,
}

const FULL_TURNS: [f64; 7] = [0.0, 6.0, -3.6, 11.76, -12.82, 26.5, -36.42];

const STEPS_PER_HALF_TURN: usize = 96;

fn turns_for(form: MarkForm) -> &'static [f64] {
    match form {
        MarkForm::Full => &FULL_TURNS,
        MarkForm::Medium => &FULL_TURNS[2..],
        MarkForm::Reduced => &FULL_TURNS[4..],
    }
}

#[uniffi::export]
pub fn mark_path(form: MarkForm) -> Vec<MarkPoint> {
    let turns = turns_for(form);
    let mut raw: Vec<MarkPoint> = Vec::new();
    for pair in turns.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let center = (from + to) / 2.0;
        let radius = (to - from).abs() / 2.0;
        let start = if from > center {
            0.0
        } else {
            std::f64::consts::PI
        };
        for step in 0..=STEPS_PER_HALF_TURN {
            let theta = start + std::f64::consts::PI * (step as f64) / (STEPS_PER_HALF_TURN as f64);
            let point = MarkPoint {
                x: center + radius * theta.cos(),
                y: radius * theta.sin(),
            };
            if step == 0 && !raw.is_empty() {
                continue;
            }
            raw.push(point);
        }
    }
    normalize(raw)
}

fn normalize(points: Vec<MarkPoint>) -> Vec<MarkPoint> {
    if points.is_empty() {
        return points;
    }
    let (mut min_x, mut max_x) = (f64::MAX, f64::MIN);
    let (mut min_y, mut max_y) = (f64::MAX, f64::MIN);
    for point in &points {
        min_x = min_x.min(point.x);
        max_x = max_x.max(point.x);
        min_y = min_y.min(point.y);
        max_y = max_y.max(point.y);
    }
    let (width, height) = (max_x - min_x, max_y - min_y);
    let extent = width.max(height);
    if extent <= 0.0 {
        return points;
    }
    let inset_x = (extent - width) / 2.0;
    let inset_y = (extent - height) / 2.0;
    points
        .into_iter()
        .map(|point| MarkPoint {
            x: (point.x - min_x + inset_x) / extent,
            y: (point.y - min_y + inset_y) / extent,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_point_is_inside_the_unit_box() {
        for form in [MarkForm::Full, MarkForm::Medium, MarkForm::Reduced] {
            for point in mark_path(form) {
                assert!((0.0..=1.0).contains(&point.x), "{form:?} x={}", point.x);
                assert!((0.0..=1.0).contains(&point.y), "{form:?} y={}", point.y);
            }
        }
    }

    #[test]
    fn the_shorter_axis_does_not_fill_the_box() {
        let points = mark_path(MarkForm::Full);
        let min_y = points.iter().map(|p| p.y).fold(f64::MAX, f64::min);
        let max_y = points.iter().map(|p| p.y).fold(f64::MIN, f64::max);
        let min_x = points.iter().map(|p| p.x).fold(f64::MAX, f64::min);
        let max_x = points.iter().map(|p| p.x).fold(f64::MIN, f64::max);
        assert!((max_x - min_x - 1.0).abs() < 1e-9, "{}", max_x - min_x);
        assert!(max_y - min_y < 1.0, "{}", max_y - min_y);
        assert!((min_y - (1.0 - max_y)).abs() < 1e-9, "{min_y} {max_y}");
    }

    #[test]
    fn a_smaller_form_is_fewer_half_turns() {
        let full = mark_path(MarkForm::Full).len();
        let medium = mark_path(MarkForm::Medium).len();
        let reduced = mark_path(MarkForm::Reduced).len();
        assert!(full > medium, "{full} {medium}");
        assert!(medium > reduced, "{medium} {reduced}");
        assert_eq!(full, 6 * STEPS_PER_HALF_TURN + 1);
    }

    #[test]
    fn the_joins_are_not_doubled() {
        let points = mark_path(MarkForm::Full);
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            assert!(
                (a.x - b.x).abs() > 1e-12 || (a.y - b.y).abs() > 1e-12,
                "a repeated point at {a:?}"
            );
        }
    }

    #[test]
    fn the_spiral_is_the_one_the_icons_are_rendered_from() {
        assert_eq!(FULL_TURNS, [0.0, 6.0, -3.6, 11.76, -12.82, 26.5, -36.42]);
    }
}
