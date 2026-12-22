//! Paint logical dashboard coordinates directly into an opaque RGBA surface.

use anyhow::{Context, Result};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap,
    Point, Rect, SpreadMode, Stroke, StrokeDash, Transform,
};

use super::{icons::Icon, scene::*, typeface::Glyphs};

pub(crate) struct Raster {
    frame: Pixmap,
    glyphs: Glyphs,
    transform: Transform,
    height: f32,
    previous: Scene,
}

fn color(ink: Ink) -> Color {
    let [a, r, g, b] = ink.to_be_bytes();
    Color::from_rgba8(r, g, b, if a == 0 { 255 } else { a })
}

fn paint(ink: Ink) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(color(ink));
    p
}

fn gradient(from: Pos, to: Pos, start: Color, end: Color) -> Paint<'static> {
    Paint {
        shader: LinearGradient::new(
            Point::from_xy(from[0], from[1]),
            Point::from_xy(to[0], to[1]),
            vec![GradientStop::new(0., start), GradientStop::new(1., end)],
            SpreadMode::Pad,
            Transform::identity(),
        )
        .expect("nonempty gradient"),
        ..Default::default()
    }
}

fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }
}

impl Raster {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        let supported =
            width >= 640 && height >= 480 && u64::from(width) * u64::from(height) <= 10_000_000;
        let mut frame = supported
            .then(|| Pixmap::new(width, height))
            .flatten()
            .context("unsupported display dimensions")?;
        frame.fill(color(BG));
        let (w, h) = (width as f32, height as f32);
        let scale = (w / W).min(h / 650.);
        let height = (h / scale).min(902.);
        let transform = Transform::from_row(
            scale,
            0.,
            0.,
            scale,
            (w - W * scale) * 0.5,
            (h - height * scale) * 0.5,
        );
        Ok(Self {
            frame,
            glyphs: Glyphs::default(),
            transform,
            height,
            previous: Scene::default(),
        })
    }

    pub fn paint(&mut self, scene: Scene) -> &[u8] {
        let repaint = self.previous.overlay || scene.overlay;
        if scene != self.previous {
            for (i, band) in scene.bands.iter().enumerate() {
                if repaint || self.previous.bands.get(i) != Some(band) {
                    for cmd in band {
                        self.draw(cmd);
                    }
                }
            }
            self.previous = scene;
        }
        self.frame.data()
    }

    pub fn scene(&self) -> Scene {
        let s = self.transform.sx;
        // Prefer larger labels on older 4:3 screens. Keep the mark and large
        // display figures at their designed scale so units stay on one line.
        let text_boost = if s < 0.62 {
            3
        } else if s < 0.82 {
            2
        } else if s < 0.96 {
            1
        } else {
            0
        };
        Scene {
            height: self.height,
            text_boost,
            ..Default::default()
        }
    }

    fn draw(&mut self, cmd: &Draw) {
        let t = self.transform;
        let s = t.sx;
        match *cmd {
            Draw::Fill(bounds, radius, ink) => self.fill(bounds, radius, paint(ink)),
            Draw::Gradient([x, y, w, h], start, end) => self.fill(
                [x, y, w, h],
                0.,
                gradient(
                    [t.tx + x * s, 0.],
                    [t.tx + (x + w) * s, 0.],
                    color(start),
                    color(end),
                ),
            ),
            Draw::Icon([x, y], size, ink, icon) => {
                let mark = icon == Icon::Mark;
                let scale = s * size / if mark { 128. } else { 24. };
                let tx = t.tx + s * (x - size / 2.);
                let ty = t.ty + s * (y - size / 2.);
                let m = Transform::from_row(scale, 0., 0., scale, tx, ty);
                if mark {
                    self.frame
                        .fill_path(icon.path(), &paint(ink), FillRule::EvenOdd, m, None);
                } else {
                    self.frame
                        .stroke_path(icon.path(), &paint(ink), &stroke(1.75), m, None);
                }
            }
            Draw::Text([x, y], style, ink, ref text) => {
                self.glyphs.draw(
                    &mut self.frame,
                    [t.tx + s * x, t.ty + s * y],
                    s,
                    style,
                    ink,
                    text,
                );
            }
            Draw::Plot(ref points, ink, mode) => self.curve(points, ink, mode),
        }
    }

    fn fill(&mut self, [x, y, w, h]: Box2, radius: f32, mut p: Paint) {
        if w <= 0. || h <= 0. {
            return;
        }
        let t = self.transform;
        let l = (t.tx + x * t.sx).round();
        let top = (t.ty + y * t.sy).round();
        let right = (t.tx + (x + w) * t.sx).round().max(l + 1.);
        let b = (t.ty + (y + h) * t.sy).round().max(top + 1.);
        let r = (radius * t.sx).min((right - l) * 0.5).min((b - top) * 0.5);
        if r < 0.5 {
            p.anti_alias = false;
            let rect = Rect::from_ltrb(l, top, right, b).expect("positive snapped area");
            self.frame.fill_rect(rect, &p, Transform::identity(), None);
        } else {
            let mut path = PathBuilder::new();
            path.move_to(l + r, top);
            path.line_to(right - r, top);
            path.quad_to(right, top, right, top + r);
            path.line_to(right, b - r);
            path.quad_to(right, b, right - r, b);
            path.line_to(l + r, b);
            path.quad_to(l, b, l, b - r);
            path.line_to(l, top + r);
            path.quad_to(l, top, l + r, top);
            path.close();
            let path = path.finish().expect("rounded rectangle");
            self.frame
                .fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
    }

    fn curve(&mut self, points: &[Pos], ink: Ink, mode: Curve) {
        let mut path = PathBuilder::new();
        let [first, mut top] = points[0];
        path.move_to(first, top);
        for &[x, y] in &points[1..] {
            path.line_to(x, y);
            top = top.min(y);
        }
        if let Curve::Fill(base) = mode {
            let mut area = path.clone();
            area.line_to(points[points.len() - 1][0], base);
            area.line_to(first, base);
            area.close();
            let p = gradient(
                [0., top - 2.],
                [0., base],
                color(ink | 0x66000000),
                color(ink | 0x05000000),
            );
            self.frame.fill_path(
                &area.finish().expect("closed chart"),
                &p,
                FillRule::Winding,
                self.transform,
                None,
            );
        }
        let mut style = stroke(2.);
        if mode == Curve::Dashed {
            style.dash = StrokeDash::new(vec![4., 4.], 0.);
        }
        self.frame.stroke_path(
            &path.finish().expect("two or more samples"),
            &paint(ink),
            &style,
            self.transform,
            None,
        );
    }
}
