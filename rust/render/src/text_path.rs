use crate::page_text::TextBody;
pub use loom_runtime::display::TextPath;

pub struct Letter {
    pub line: usize,
    pub start: usize,
    pub left: f64,
    pub right: f64,
    pub origin: [f64; 2],
    pub is_drawn: bool,
}

pub fn layouts(path: &TextPath, body: &TextBody, starts: &[f64], letters: &[Letter]) -> Vec<(usize, usize, [f64; 2], f64)> {
    if path.copies == 0 || letters.is_empty() {
        return Vec::new();
    }
    let line_start = |line: usize| starts.get(line).copied().unwrap_or(0.);
    let place = |letter: &Letter| line_start(letter.line) + letter.left + 0.0;
    let cmp = |a: &Letter, b: &Letter| {
        place(a)
            .total_cmp(&place(b))
            .then(a.start.cmp(&b.start))
    };
    let already_sorted = letters
        .windows(2)
        .all(|pair| cmp(&pair[0], &pair[1]) != std::cmp::Ordering::Greater);
    let ranks = if already_sorted {
        None
    } else {
        let mut order: Vec<usize> = (0..letters.len()).collect();
        order.sort_by(|&a, &b| cmp(&letters[a], &letters[b]));
        let mut ranks = vec![0usize; letters.len()];
        for (rank, index) in order.into_iter().enumerate() {
            ranks[index] = rank;
        }
        Some(ranks)
    };
    let line_height = if starts.is_empty() {
        0.0
    } else {
        body.height / starts.len() as f64
    };
    let mut result = Vec::with_capacity(letters.len() * path.copies);
    for (glyph, letter) in letters.iter().enumerate() {
        if !letter.is_drawn {
            continue;
        }
        let rank = ranks.as_ref().map_or(glyph, |ranks| ranks[glyph]);
        let advance = letter.right - letter.left;
        let y = if path.is_centered {
            body.top + letter.line as f64 * line_height + line_height / 2.0
        } else {
            letter.origin[1]
        };
        let center = [letter.origin[0] + letter.left + advance / 2.0, y];
        let distance = line_start(letter.line) + letter.left + advance / 2.0 + path.tracking * (rank as f64 + 0.5);
        result.push((glyph, 0, center, distance));
    }
    let count = result.len();
    for copy in 1..path.copies {
        result.extend_from_within(..count);
        for item in &mut result[copy * count..] {
            item.1 = copy;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_keep_their_pens_and_empty_ones_only_take_space() {
        let letter = |line, start, left, is_drawn| Letter { line, start, left, right: left + 10., origin: [5., 20. + 30. * line as f64], is_drawn };
        let letters = [letter(0, 0, 0., true), letter(0, 1, 10., false), letter(1, 2, 0., true)];
        let mut path = TextPath { rect: None, radius: 0., offset: 0., speed: 0., inset: 0., is_centered: false, copies: 2, tracking: 4. };
        let body = TextBody { top: 3., height: 60., rows: Vec::new() };
        let found = layouts(&path, &body, &[0., 20.], &letters);
        assert_eq!(found, [(0, 0, [10., 20.], 7.), (2, 0, [10., 50.], 35.), (0, 1, [10., 20.], 7.), (2, 1, [10., 50.], 35.)]);
        path.is_centered = true;
        let centers: Vec<_> = layouts(&path, &body, &[0., 20.], &letters).iter().map(|found| found.2[1]).collect();
        assert_eq!(centers, [18., 48., 18., 48.]);
    }
}
