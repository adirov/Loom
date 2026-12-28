use crate::geometry::{Rect, Size};
use crate::text::has_prefix;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Normal,
    Keyword,
    View,
    String,
    Comment,
}

const MAXIMUM_LINES: usize = 2400;
const ROW_STEP: usize = 3;
const RASTER_SCALE: usize = 2;

/// The width of the minimap when its view has none yet.
pub const DEFAULT_WIDTH: f64 = 68.0;

fn content_height(lines: usize) -> usize {
    (lines * ROW_STEP + 12).max(1)
}

fn row_y(index: usize) -> f64 {
    (6 + index * ROW_STEP) as f64
}

fn is_uppercase(character: &str) -> bool {
    let lower: String = character.chars().flat_map(char::to_lowercase).collect();
    let upper: String = character.chars().flat_map(char::to_uppercase).collect();
    upper == character && lower != character
}

fn role(text: &str) -> Role {
    if has_prefix(text, "//") {
        return Role::Comment;
    }
    if loom_strings::characters(text).next().is_some_and(is_uppercase) {
        return Role::View;
    }
    if ["state ", "component ", "func ", "import ", "on ", "if ", "for "].iter().any(|word| has_prefix(text, word)) {
        return Role::Keyword;
    }
    if loom_strings::characters(text).any(|character| character == "\"") {
        return Role::String;
    }
    Role::Normal
}

/// `drop { $0 == " " || $0 == "\t" }`: whole characters, so a space with a mark after it stays.
fn drop_blanks(line: &str) -> &str {
    let mut at = 0;
    for character in loom_strings::characters(line) {
        if character != " " && character != "\t" {
            break;
        }
        at += character.len();
    }
    &line[at..]
}

/// The picture of a document as lines of bars.
pub struct Raster<'a> {
    text: &'a str,
    width: usize,
    pub line_count: usize,
    pub logical_height: usize,
    pub pixel_width: usize,
    pub pixel_height: usize,
    pub scale_x: f64,
}

impl<'a> Raster<'a> {
    pub fn new(text: &'a str, bounds_width: f64) -> Self {
        let width = 48.max(if bounds_width > 0.0 { bounds_width as usize } else { DEFAULT_WIDTH as usize });
        let mut count = 1;
        for byte in text.bytes() {
            if byte == 10 {
                count += 1;
                if count == MAXIMUM_LINES {
                    break;
                }
            }
        }
        let height = content_height(count);
        Self {
            text,
            width,
            line_count: count,
            logical_height: height,
            pixel_width: width * RASTER_SCALE,
            pixel_height: (height * RASTER_SCALE).min(4800),
            scale_x: RASTER_SCALE as f64,
        }
    }

    pub fn scale_y(&self) -> f64 {
        self.pixel_height as f64 / self.logical_height as f64
    }

    pub fn for_each_row(&self, mut body: impl FnMut(Rect, Role)) {
        let bytes = self.text.as_bytes();
        let max_columns = (self.width - 14) as f64;
        let mut start = 0;
        for row in 0..self.line_count {
            let mut end = start;
            let mut ascii = true;
            while end < bytes.len() {
                let byte = bytes[end];
                if byte == 10 {
                    break;
                }
                ascii = ascii && byte < 128;
                end += 1;
            }
            let has_separator = end < bytes.len();
            let next = if has_separator { end + 1 } else { end };
            let crlf = has_separator && start < end && bytes[end - 1] == 13;
            let line_end = if crlf { end - 1 } else { end };
            if ascii {
                let mut first = start;
                while first < line_end && (bytes[first] == 32 || bytes[first] == 9) {
                    first += 1;
                }
                if first < line_end {
                    let indent = (max_columns - 4.0).min((first - start) as f64 * 0.65);
                    let span = (max_columns - indent).min(3f64.max((line_end - first) as f64 * 0.65));
                    body(Rect::new(7.0 + indent, row_y(row), span, 1.5), role(&self.text[first..line_end]));
                }
                start = next;
                continue;
            }
            let line = &self.text[start..line_end];
            start = next;
            let trimmed = drop_blanks(line);
            if trimmed.is_empty() {
                continue;
            }
            let dropped = line.len() - trimmed.len();
            let indent = (max_columns - 4.0).min(dropped as f64 * 0.65);
            let span = (max_columns - indent).min(3f64.max(loom_strings::characters(trimmed).count() as f64 * 0.65));
            body(Rect::new(7.0 + indent, row_y(row), span, 1.5), role(trimmed));
        }
    }
}

/// Where the diagnostics, the slider and the clicks go in a minimap of a given size.
pub struct Layout {
    bounds: Size,
    pub scale_y: f64,
    pub content_height: f64,
}

impl Layout {
    pub fn new(rendered_lines: usize, bounds: Size) -> Self {
        let total = content_height(rendered_lines) as f64;
        let available = bounds.height.max(1.0);
        Self { bounds, content_height: total.min(available), scale_y: if total <= available { 1.0 } else { available / total } }
    }

    pub fn diagnostic_rect(&self, line: usize) -> Option<Rect> {
        if line == 0 {
            return None;
        }
        let y = (self.bounds.height - 3.0).min(row_y(line - 1) * self.scale_y);
        Some(Rect::new(2.0, y, self.bounds.width - 4.0, 2.0))
    }

    pub fn slider_rect(&self, document_height: f64, visible: Rect) -> Rect {
        let document = document_height.max(1.0);
        let top = (visible.min_y() / document).clamp(0.0, 1.0);
        let fraction = (visible.height / document).min(1.0).max(0.04);
        let y = top * self.content_height;
        let height = 18f64.max((self.content_height - y).min(fraction * self.content_height));
        Rect::new(2.0, y, self.bounds.width - 4.0, height)
    }

    pub fn scroll_offset(&self, point_y: f64, document_height: f64, visible_height: f64) -> f64 {
        let fraction = (point_y / self.content_height.max(1.0)).clamp(0.0, 1.0);
        let maximum = (document_height - visible_height).max(0.0);
        0f64.max(maximum.min(fraction * document_height - visible_height * 0.5))
    }
}
