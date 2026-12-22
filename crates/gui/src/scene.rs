//! A frame is a stack of non-overlapping, full-width bands. Keep the last
//! display list to skip repainting unchanged bands when a sample arrives.

use super::{icons::Icon, typeface::Type};

pub(crate) type Ink = u32;
pub(crate) type Box2 = [f32; 4];
pub(crate) type Pos = [f32; 2];

pub(crate) const W: f32 = 1190.;
pub(crate) const LEFT: f32 = 36.;
pub(crate) const RIGHT: f32 = W - LEFT;
pub(crate) const BG: Ink = 0x191918;
pub(crate) const SURFACE: Ink = 0x21211f;
pub(crate) const LINE: Ink = 0x393935;
pub(crate) const MUTED: Ink = 0xa9aaa2;
pub(crate) const SUB: Ink = 0xbabab3;
pub(crate) const TEXT: Ink = 0xf5f2ea;
pub(crate) const PAPER: Ink = 0xe2e1da;
pub(crate) const ORANGE: Ink = 0xff7950;
pub(crate) const FOCUS: Ink = 0xff996e;
pub(crate) const MINT: Ink = 0x74d7ae;
pub(crate) const GOLD: Ink = 0xf3be6d;
pub(crate) const BLUE: Ink = 0x99b8ff;
pub(crate) const LILAC: Ink = 0xa7b7f9;
pub(crate) const SALMON: Ink = 0xff9482;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Curve {
    Line,
    Fill(f32),
    Dashed,
}

#[derive(PartialEq)]
pub(crate) enum Draw {
    Fill(Box2, f32, Ink),
    Gradient(Box2, Ink, Ink),
    Icon(Pos, f32, Ink, Icon),
    Text(Pos, Type, Ink, String),
    Plot(Vec<Pos>, Ink, Curve),
}

#[derive(Default, PartialEq)]
pub(crate) struct Scene {
    pub bands: Vec<Vec<Draw>>,
    pub overlay: bool,
    pub height: f32,
    pub text_boost: u8,
}

impl Scene {
    pub fn width(&self, style: Type, s: &str) -> f32 {
        style.enlarged(self.text_boost).width(s)
    }

    pub fn band(&mut self, top: f32, bottom: f32, ink: Ink) {
        self.bands
            .push(vec![Draw::Fill([0., top, W, bottom - top], 0., ink)]);
    }

    fn push(&mut self, cmd: Draw) {
        self.bands.last_mut().expect("draw inside a band").push(cmd);
    }

    pub fn rect(&mut self, area: Box2, ink: Ink) {
        self.push(Draw::Fill(area, 0., ink));
    }

    pub fn round(&mut self, area: Box2, radius: f32, ink: Ink) {
        self.push(Draw::Fill(area, radius, ink));
    }

    pub fn dot(&mut self, [x, y]: Pos, radius: f32, ink: Ink) {
        self.round(
            [x - radius, y - radius, radius * 2., radius * 2.],
            radius,
            ink,
        );
    }

    pub fn frame(&mut self, [x, y, w, h]: Box2, radius: f32, edge: Ink, fill: Ink) {
        // The inset must survive rounding to whole pixels on compact screens.
        let d = if self.text_boost >= 2 { 2. } else { 1. };
        self.round([x, y, w, h], radius, edge);
        self.round([x + d, y + d, w - 2. * d, h - 2. * d], radius - d, fill);
    }

    pub fn icon(&mut self, icon: Icon, center: Pos, size: f32, ink: Ink) {
        self.push(Draw::Icon(center, size, ink, icon));
    }

    pub fn plot(&mut self, points: Vec<Pos>, ink: Ink, mode: Curve) {
        if points.len() == 1 {
            self.dot(points[0], 2.5, ink);
        } else if !points.is_empty() {
            self.push(Draw::Plot(points, ink, mode));
        }
    }

    pub fn text(&mut self, pos: Pos, style: Type, ink: Ink, text: impl AsRef<str>) -> f32 {
        self.fit(pos, W - pos[0], style, ink, text)
    }

    pub fn fit(&mut self, pos: Pos, max: f32, style: Type, ink: Ink, text: impl AsRef<str>) -> f32 {
        let style = style.enlarged(self.text_boost);
        let (s, width) = style.fit(text.as_ref(), max);
        self.push(Draw::Text(pos, style, ink, s));
        width
    }

    pub fn right(&mut self, [x, y]: Pos, max: f32, style: Type, ink: Ink, text: impl AsRef<str>) {
        let style = style.enlarged(self.text_boost);
        let (s, width) = style.fit(text.as_ref(), max);
        self.push(Draw::Text([x - width, y], style, ink, s));
    }

    pub fn center(&mut self, [x, y]: Pos, max: f32, style: Type, ink: Ink, text: impl AsRef<str>) {
        let style = style.enlarged(self.text_boost);
        let (s, width) = style.fit(text.as_ref(), max);
        self.push(Draw::Text([x - width / 2., y], style, ink, s));
    }

    pub fn selected(&mut self, y: f32, h: f32) {
        self.push(Draw::Gradient([0., y, W, h], 0x36271f, 0x2b221e));
        self.rect([0., y, 4., h], 0xf35e31);
        for edge in [
            [0., y, W, 2.],
            [0., y + h - 2., W, 2.],
            [0., y, 2., h],
            [W - 2., y, 2., h],
        ] {
            self.rect(edge, FOCUS);
        }
    }
}
