//! Timed samples share an x axis within each selected range. A missing value
//! or a gap longer than the local sampling cadence splits the line.

use super::scene::*;

pub(crate) type Trace = Vec<(u32, Option<f64>)>;

pub(crate) fn peak(trace: &Trace) -> Option<f64> {
    trace
        .iter()
        .filter_map(|s| s.1)
        .filter(|v| v.is_finite() && *v >= 0.)
        .reduce(f64::max)
}

fn gap(trace: &Trace, i: usize) -> bool {
    if i == 0 {
        return false;
    }
    let spacing = |a: usize| trace[a].0.saturating_sub(trace[a - 1].0);
    let elapsed = spacing(i);
    // Compaction keeps every other historical point. Estimate cadence on
    // both sides so that an older, coarser series still plots continuously.
    let before = if i > 1 { spacing(i - 1) } else { 0 };
    let after = if i + 1 < trace.len() {
        spacing(i + 1)
    } else {
        0
    };
    let cadence = before.max(after);
    let cadence = if cadence == 0 { 2 } else { cadence };
    elapsed == 0 || elapsed > cadence.saturating_mul(3) / 2
}

impl Scene {
    pub fn trace(
        &mut self,
        [x, y, w, h]: Box2,
        trace: &Trace,
        window: (u32, u32),
        max: f64,
        ink: Ink,
        mode: Curve,
    ) {
        let span = window.1.saturating_sub(window.0).max(1) as f32;
        let mut points = Vec::new();
        for (i, &(when, value)) in trace.iter().enumerate() {
            let value = value.filter(|v| v.is_finite() && *v >= 0.);
            if value.is_none() || gap(trace, i) {
                self.plot(std::mem::take(&mut points), ink, mode);
            }
            if let Some(value) = value {
                let t = (when.saturating_sub(window.0) as f32 / span).min(1.);
                let frac = (value / max.max(1.)).min(1.) as f32;
                points.push([x + w * t, y + h * (1. - frac)]);
            }
        }
        self.plot(points, ink, mode);
    }
}
