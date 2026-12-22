//! A tiny cell grid with clipping at both field and viewport boundaries.
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Style},
};

// The first eight ANSI foreground colors. Bold would select bright variants on
// some Linux consoles, so the cursor and status never rely on font modifiers.
pub(crate) const TEXT: Color = Color::Gray;
pub(crate) const KEY: Color = Color::Yellow;
pub(crate) const LABEL: Color = Color::Cyan;
pub(crate) const GOOD: Color = Color::Green;
pub(crate) const BAD: Color = Color::Red;

pub(crate) struct Console<'a> {
    buf: &'a mut Buffer,
    x: u16,
    y: u16,
    pub w: usize,
    pub h: usize,
    pub top: usize,
    pub end: usize,
    pub compact: bool,
}

impl<'a> Console<'a> {
    pub fn new(buf: &'a mut Buffer, area: Rect, compact: bool) -> Self {
        let w = area.width.min(112);
        let h = area.height.min(40);
        let tight = h < 20;
        Self {
            buf,
            x: area.x + (area.width - w) / 2,
            y: area.y + (area.height - h) / 2,
            w: w.into(),
            h: h.into(),
            top: if tight { 2 } else { 4 },
            end: usize::from(h).saturating_sub(if tight { 2 } else { 3 }),
            compact: compact || tight,
        }
    }

    pub fn put(&mut self, row: usize, col: usize, width: usize, text: &str, fg: Color) {
        let width = width.min(self.w.saturating_sub(col));
        if row >= self.h || width == 0 {
            return;
        }
        let text = ascii(text, width);
        self.buf.set_stringn(
            self.x + col as u16,
            self.y + row as u16,
            text,
            width,
            Style::new().fg(fg).bg(Color::Black),
        );
    }

    pub fn line(&mut self, row: usize, text: &str, fg: Color) {
        self.put(row, 0, self.w, text, fg);
    }

    pub fn pair(&mut self, row: usize, left: &str, right: &str, fg: Color) {
        let right = ascii(right, self.w.saturating_sub(2));
        let col = self.w - right.len();
        self.put(row, 0, col.saturating_sub(1), left, TEXT);
        self.put(row, col, right.len(), &right, fg);
    }

    pub fn field(&mut self, row: usize, label: &str, value: &str) {
        if row < self.end {
            let margin = if self.w < 58 { 11 } else { 15 };
            self.put(row, 0, margin - 1, label, LABEL);
            self.put(row, margin, self.w - margin, value, TEXT);
        }
    }

    pub fn rule(&mut self, row: usize, ch: char) {
        self.line(row, &ch.to_string().repeat(self.w), TEXT);
    }

    pub fn select(&mut self, row: usize) {
        self.put(row, 0, 1, ">", TEXT);
        self.buf.set_style(
            Rect::new(self.x, self.y + row as u16, self.w as u16, 1),
            Style::new().fg(Color::Black).bg(KEY),
        );
    }
}

/// A terminal write never gets C0/C1 controls, bidi controls or wide glyphs.
/// Read at most one character beyond the field rather than copying a payload.
pub(crate) fn ascii(text: &str, width: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars
        .by_ref()
        .take(width)
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '?'
            }
        })
        .collect();
    if width > 0 && chars.next().is_some() {
        out.pop();
        out.push('~');
    }
    out
}

/// Bound external fields *before* adding padding or surrounding labels.
pub(crate) fn name(text: &str, width: usize) -> String {
    if text.is_empty() {
        return "-".into();
    }
    ascii(text, width)
}

pub(crate) fn list(values: &[String], width: usize) -> String {
    let mut out = String::new();
    for item in values {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&name(item, width));
        if out.len() > width {
            break;
        }
    }
    name(&out, width)
}

pub(crate) fn duration(sec: u64) -> String {
    if sec < 3600 {
        format!("{:02}:{:02}", sec / 60, sec % 60)
    } else {
        format!("{}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
    }
}

pub(crate) fn clock(unix: u64) -> String {
    if unix == 0 {
        return "--:--:--".into();
    }
    format!(
        "{:02}:{:02}:{:02}",
        unix / 3600 % 24,
        unix / 60 % 60,
        unix % 60
    )
}

pub(crate) fn bytes(count: Option<u64>) -> String {
    let Some(n) = count else { return "-".into() };
    let (unit, scale) = match n {
        0..=1023 => return format!("{n} B"),
        1024..=1_048_575 => ("KiB", 1024.0),
        1_048_576..=1_073_741_823 => ("MiB", 1_048_576.0),
        _ => ("GiB", 1_073_741_824.0),
    };
    format!("{:.1} {unit}", n as f64 / scale)
}

pub(crate) fn speed(count: Option<u64>) -> String {
    match count {
        Some(n) if n >= 1_000_000 => format!("{:.1} MB/s", n as f64 / 1e6),
        Some(n) if n >= 1000 => format!("{:.1} kB/s", n as f64 / 1e3),
        Some(n) => format!("{n} B/s"),
        None => "-".into(),
    }
}

pub(crate) fn percent(value: Option<f64>) -> String {
    value
        .filter(|v| valid(*v))
        .map_or_else(|| "-".into(), |v| format!("{v:.0}%"))
}

pub(crate) fn valid(n: f64) -> bool {
    n.is_finite() && n >= 0.0
}

pub(crate) fn toggle(enabled: bool) -> &'static str {
    if enabled { "on" } else { "off" }
}

/// A viewport that keeps a selected row visible, including the last partial page.
pub(crate) fn window(len: usize, index: usize, rows: usize) -> std::ops::Range<usize> {
    let count = rows.min(len);
    let start = index.saturating_sub(count / 2).min(len - count);
    start..start + count
}
