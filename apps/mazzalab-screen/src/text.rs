//! Text cues drawn into pictures, laid out the way the browser stage lays
//! them out: as wide as the longest line (or the width the cue asks for),
//! wrapped at the stage's edge, aligned inside that box, with an optional
//! box of colour behind. Fonts are the ones installed on the machine.

use cosmic_text::{
    Align, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight,
};
use mazzalab_core::{TextAlign, TextStyle};
use mazzalab_render::Picture;

/// Space round the text when it has a box behind it, in ems: down and up,
/// then left and right (as the browser stage's padding).
const PAD_Y: f32 = 0.2;
const PAD_X: f32 = 0.45;

/// Draws texts. Opening it reads the machine's fonts, which takes a moment.
pub struct TextPainter {
    fonts: FontSystem,
    cache: SwashCache,
}

impl std::fmt::Debug for TextPainter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextPainter")
            .field("fonts", &self.fonts.db().len())
            .finish_non_exhaustive()
    }
}

impl Default for TextPainter {
    fn default() -> Self {
        Self::new()
    }
}

impl TextPainter {
    pub fn new() -> Self {
        Self {
            fonts: FontSystem::new(),
            cache: SwashCache::new(),
        }
    }

    /// Whether the machine has any font to draw with.
    pub fn has_fonts(&self) -> bool {
        !self.fonts.db().is_empty()
    }

    /// The text as a picture, for a stage `stage_width` pixels wide.
    pub fn paint(&mut self, text: &str, style: &TextStyle, stage_width: f32) -> Option<Picture> {
        if text.trim().is_empty() {
            return None;
        }
        let size = style.size.max(1.0) as f32;
        let line = size * style.line_height.max(0.1) as f32;
        let (pad_x, pad_y) = if style.background.is_some() {
            (PAD_X * size, PAD_Y * size)
        } else {
            (0.0, 0.0)
        };
        let color = parse_color(&style.color).unwrap_or([255, 255, 255, 255]);
        let background = style.background.as_deref().and_then(parse_color);

        let family = family(&style.font);
        let attrs = Attrs::new()
            .family(family.as_family())
            .weight(if style.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            })
            .style(if style.italic {
                Style::Italic
            } else {
                Style::Normal
            });
        let align = match style.align {
            TextAlign::Left => Align::Left,
            TextAlign::Center => Align::Center,
            TextAlign::Right => Align::Right,
        };

        // Wrapped at the width asked for, or the stage's.
        let limit = style
            .width
            .map_or(stage_width, |width| width as f32)
            .max(1.0);
        let mut buffer = Buffer::new(&mut self.fonts, Metrics::new(size, line));
        buffer.set_size(&mut self.fonts, Some(limit), None);
        buffer.set_text(
            &mut self.fonts,
            text,
            &attrs,
            Shaping::Advanced,
            Some(align),
        );
        buffer.shape_until_scroll(&mut self.fonts, false);

        let (mut widest, mut height) = (0.0_f32, 0.0_f32);
        for run in buffer.layout_runs() {
            widest = widest.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
        }
        if height <= 0.0 {
            return None;
        }
        // Without a width of its own the box is as wide as its longest
        // line, and the lines are aligned inside that.
        let inner = match style.width {
            Some(width) => width as f32,
            None => widest.ceil() + 1.0,
        };
        if style.width.is_none() {
            buffer.set_size(&mut self.fonts, Some(inner), None);
            buffer.shape_until_scroll(&mut self.fonts, false);
        }
        let width = (inner + 2.0 * pad_x).ceil().max(1.0) as u32;
        let rows = (height + 2.0 * pad_y).ceil().max(1.0) as u32;
        if width.saturating_mul(rows) > 64_000_000 {
            return None;
        }

        // Straight alpha; where nothing is drawn the colour is the text's,
        // so that the edges of the letters do not darken when scaled.
        let clear = background.unwrap_or([color[0], color[1], color[2], 0]);
        let mut rgba = clear.repeat(width as usize * rows as usize);
        let (offset_x, offset_y) = (pad_x.round() as i32, pad_y.round() as i32);
        buffer.draw(
            &mut self.fonts,
            &mut self.cache,
            Color::rgba(color[0], color[1], color[2], color[3]),
            |x, y, w, h, drawn| {
                let coverage = drawn.a();
                if coverage == 0 {
                    return;
                }
                for row in y..y + h as i32 {
                    for column in x..x + w as i32 {
                        let (column, row) = (column + offset_x, row + offset_y);
                        if column < 0 || row < 0 || column >= width as i32 || row >= rows as i32 {
                            continue;
                        }
                        let at = (row as usize * width as usize + column as usize) * 4;
                        blend(
                            &mut rgba[at..at + 4],
                            [drawn.r(), drawn.g(), drawn.b(), coverage],
                        );
                    }
                }
            },
        );
        Picture::new(width, rows, rgba).ok()
    }
}

/// `source` over `target`, both straight alpha.
fn blend(target: &mut [u8], source: [u8; 4]) {
    let a = f32::from(source[3]) / 255.0;
    let b = f32::from(target[3]) / 255.0;
    let out = a + b * (1.0 - a);
    if out <= 0.0 {
        return;
    }
    for channel in 0..3 {
        let value =
            (f32::from(source[channel]) * a + f32::from(target[channel]) * b * (1.0 - a)) / out;
        target[channel] = value.round().clamp(0.0, 255.0) as u8;
    }
    target[3] = (out * 255.0).round().clamp(0.0, 255.0) as u8;
}

/// `#rrggbb` or `#rrggbbaa`.
fn parse_color(text: &str) -> Option<[u8; 4]> {
    let hex = text.trim().strip_prefix('#')?;
    let byte = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    match hex.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

/// A font family as the style writes it (a CSS-like list, of which the
/// first is used).
struct Named(String);

impl Named {
    fn as_family(&self) -> Family<'_> {
        match self.0.to_lowercase().as_str() {
            "serif" => Family::Serif,
            "sans-serif" | "system-ui" => Family::SansSerif,
            "monospace" => Family::Monospace,
            "cursive" => Family::Cursive,
            "fantasy" => Family::Fantasy,
            _ => Family::Name(&self.0),
        }
    }
}

fn family(font: &str) -> Named {
    let first = font.split(',').next().unwrap_or("sans-serif");
    let name = first.trim().trim_matches(['"', '\'']).trim();
    Named(if name.is_empty() { "sans-serif" } else { name }.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_families_are_read_as_written() {
        assert_eq!(parse_color("#ff8000"), Some([255, 128, 0, 255]));
        assert_eq!(parse_color("#00000080"), Some([0, 0, 0, 128]));
        assert_eq!(parse_color("red"), None);
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(family("\"Open Sans\", Arial, sans-serif").0, "Open Sans");
        assert_eq!(family("").0, "sans-serif");
        assert!(matches!(family("Serif").as_family(), Family::Serif));
    }

    #[test]
    fn blending_keeps_the_colour_of_the_letter() {
        let mut pixel = [10, 20, 30, 0];
        blend(&mut pixel, [200, 100, 50, 128]);
        assert_eq!(pixel, [200, 100, 50, 128]);
        let mut solid = [0, 0, 0, 255];
        blend(&mut solid, [255, 255, 255, 128]);
        assert_eq!(solid, [128, 128, 128, 255]);
    }

    #[test]
    fn a_text_becomes_a_picture_of_its_size() {
        let mut painter = TextPainter::new();
        if !painter.has_fonts() {
            eprintln!("skipped: no fonts on this machine");
            return;
        }
        let style = TextStyle {
            size: 40.0,
            color: "#ff0000".into(),
            ..TextStyle::default()
        };
        let one = painter.paint("Hello", &style, 1920.0).unwrap();
        // Tall enough for a line, and some of it is red.
        assert!(one.height >= 40 && one.height <= 60, "{}", one.height);
        assert!(one.width > 40 && one.width < 400, "{}", one.width);
        assert!(
            one.rgba
                .chunks(4)
                .any(|p| p[3] > 200 && p[0] > 200 && p[1] < 60)
        );

        // Two lines are twice as tall; a box behind adds room and colour.
        let two = painter.paint("Hello\nHello", &style, 1920.0).unwrap();
        assert!(
            two.height >= 2 * one.height - 4,
            "{} {}",
            two.height,
            one.height
        );
        let boxed = TextStyle {
            background: Some("#0000ff".into()),
            ..style.clone()
        };
        let behind = painter.paint("Hello", &boxed, 1920.0).unwrap();
        assert!(behind.width > one.width && behind.height > one.height);
        assert_eq!(&behind.rgba[..4], [0, 0, 255, 255]);

        // A width of its own is kept, and long text wraps inside it.
        let narrow = TextStyle {
            width: Some(200.0),
            ..style
        };
        let wrapped = painter
            .paint("a long line of text that has to wrap", &narrow, 1920.0)
            .unwrap();
        assert_eq!(wrapped.width, 200);
        assert!(wrapped.height > one.height);
        assert!(painter.paint("", &narrow, 1920.0).is_none());
    }
}
