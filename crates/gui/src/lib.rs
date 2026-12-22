//! The runfob dashboard, rendered on the CPU without a window system.
//!
//! The caller owns display I/O and input. Keep one renderer per display size
//! to reuse the pixel surface, unchanged sections and rasterized glyphs.
//!
//! The screenshot example uses fictional jobs and the live renderer.
//!
//! ```sh
//! cargo run -p runfob-gui --example screenshot -- target/dashboard.png
//! cargo run -p runfob-gui --example screenshot -- target/compare.png compare 1280 720
//! ```
#![forbid(unsafe_code)]

mod chart;
mod drawers;
mod icons;
mod raster;
mod report;
mod runs;
mod scene;
#[cfg(test)]
mod tests;
mod typeface;
mod widgets;
mod workers;

use anyhow::Result;
use runfob_ui::{Screen, Ui};

/// A single fixed-size dashboard surface, including its rendering caches.
pub struct Renderer {
    raster: raster::Raster,
}

impl Renderer {
    /// Accept at least 640 × 480 and at most ten million pixels.
    /// The caller can fall back to a text console on unsupported displays.
    pub fn new(width: u32, height: u32) -> Result<Self> {
        Ok(Self {
            raster: raster::Raster::new(width, height)?,
        })
    }

    /// Return opaque RGBA8 rows with a stride of exactly `width * 4` bytes.
    pub fn render(&mut self, ui: &Ui) -> &[u8] {
        let scene = self.layout(ui);
        self.raster.paint(scene)
    }

    fn layout(&self, ui: &Ui) -> scene::Scene {
        let mut scene = self.raster.scene();
        scene.top(ui);
        match ui.screen {
            Screen::Workers => scene.workers(ui),
            Screen::Runs => scene.runs(ui),
            Screen::Report => scene.report(ui),
        }
        scene.bottom(ui);
        scene.drawer(ui);
        scene
    }
}
