//! Layout in logical coordinates, rasterization at the physical display size.

use std::collections::HashMap;
use std::sync::LazyLock;

use fontdue::{Font, FontSettings, Metrics};
use tiny_skia::Pixmap;

use super::scene::Ink;

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
enum Face {
    Regular,
    Medium,
    Mono,
    Display,
    Bold,
}

static FONTS: LazyLock<[Font; 5]> = LazyLock::new(|| {
    let files: [&[u8]; 5] = [
        include_bytes!("../fonts/IBMPlexSans-Regular.ttf"),
        include_bytes!("../fonts/IBMPlexSans-Medium.ttf"),
        include_bytes!("../fonts/IBMPlexMono-Medium.ttf"),
        include_bytes!("../fonts/SpaceGrotesk-Medium.ttf"),
        include_bytes!("../fonts/SpaceGrotesk-Bold.ttf"),
    ];
    files.map(|bytes| {
        Font::from_bytes(
            bytes,
            FontSettings {
                scale: 80.0,
                load_substitutions: false,
                ..Default::default()
            },
        )
        .expect("bundled font is valid")
    })
});

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub(crate) struct Type(Face, u8);
pub(crate) fn body(size: u8) -> Type {
    Type(Face::Regular, size)
}
pub(crate) fn label(size: u8) -> Type {
    Type(Face::Medium, size)
}
pub(crate) fn mono(size: u8) -> Type {
    Type(Face::Mono, size)
}
pub(crate) fn display(size: u8) -> Type {
    Type(Face::Display, size)
}
pub(crate) fn title(size: u8) -> Type {
    Type(Face::Bold, size)
}

impl Type {
    pub fn enlarged(self, extra: u8) -> Self {
        match self.0 {
            Face::Bold | Face::Display => self,
            _ => Self(self.0, self.1 + extra),
        }
    }

    fn font(self) -> &'static Font {
        &FONTS[self.0 as usize]
    }

    fn size(self) -> f32 {
        f32::from(self.1)
    }

    fn advance(self, c: char) -> f32 {
        let tracking = match self.0 {
            Face::Bold if self.1 == 29 => -0.052,
            Face::Bold | Face::Display => -0.032,
            Face::Mono if self.1 == 12 => 0.035,
            _ => 0.0,
        };
        self.font().metrics(c, self.size()).advance_width + tracking * self.size()
    }

    pub fn width(self, s: &str) -> f32 {
        s.chars().take(512).map(|c| self.advance(c)).sum()
    }

    /// Prefer a word boundary. Split an unusually long token only on a
    /// character boundary, using the same advances as the text painter.
    pub fn first_line(self, text: &str, max: f32) -> usize {
        let mut width = 0.;
        let mut boundary = 0;
        for (i, c) in text.char_indices().take(512) {
            if c.is_whitespace() {
                boundary = i;
            }
            width += self.advance(c);
            if width > max {
                return if boundary > 0 { boundary } else { i };
            }
        }
        text.len()
    }

    /// Keep a single readable line even for hostile runner and workflow names.
    pub fn fit(self, raw: &str, max: f32) -> (String, f32) {
        let mut text = String::new();
        let mut width = 0.0;
        for c in raw.chars().take(512) {
            let c = match c {
                '\u{061c}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' => {
                    continue;
                }
                c if c.is_control() => ' ',
                c if self.font().lookup_glyph_index(c) == 0 => '?',
                c => c,
            };
            let next = self.advance(c);
            if width + next > max {
                let dots = self.advance('…');
                while width + dots > max {
                    let Some(last) = text.pop() else {
                        return (String::new(), 0.0);
                    };
                    width -= self.advance(last);
                }
                text.push('…');
                width += dots;
                break;
            }
            width += next;
            text.push(c);
        }
        (text, width)
    }
}

/// A renderer has one fixed pixel scale. A job name cannot grow the cache
/// without bound even when every history row contains different characters.
#[derive(Default)]
pub(crate) struct Glyphs {
    glyphs: HashMap<(Type, char), (Metrics, Vec<u8>)>,
}

impl Glyphs {
    pub fn draw(
        &mut self,
        frame: &mut Pixmap,
        [x, y]: [f32; 2],
        scale: f32,
        style: Type,
        ink: Ink,
        text: &str,
    ) {
        let mut pen = x;
        let baseline = (y + style.size() * scale * 0.34).round() as i32;
        for c in text.chars() {
            if self.glyphs.len() >= 2048 {
                self.glyphs.clear();
            }
            let (metrics, mask) = self
                .glyphs
                .entry((style, c))
                .or_insert_with(|| style.font().rasterize(c, style.size() * scale));
            let left = pen.round() as i32 + metrics.xmin;
            let top = baseline - metrics.ymin - metrics.height as i32;
            pen += style.advance(c) * scale;
            if metrics.width == 0 {
                continue;
            }
            let stride = frame.width() as usize;
            let start = left.max(0) as usize;
            let end = (left + metrics.width as i32).clamp(0, stride as i32) as usize;
            let [_, r, g, b] = ink.to_be_bytes();
            for (row, alpha) in mask.chunks_exact(metrics.width).enumerate() {
                let line = top + row as i32;
                if line < 0 || line >= frame.height() as i32 || end <= start {
                    continue;
                }
                let base = line as usize * stride;
                let dst = &mut frame.data_mut()[(base + start) * 4..(base + end) * 4];
                let src = &alpha[(start as i32 - left) as usize..];
                for (p, &a) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src) {
                    let a = u32::from(a);
                    for (dst, src) in p.iter_mut().zip([r, g, b]) {
                        *dst =
                            ((u32::from(src) * a + u32::from(*dst) * (255 - a) + 127) / 255) as u8;
                    }
                }
            }
        }
    }
}
