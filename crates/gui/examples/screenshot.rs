//! Render a fictional dashboard with the same model and renderer as the live OS.
//!
//! cargo run -p runfob-gui --example screenshot -- target/dashboard.png workers 2380 1370

mod support;
use anyhow::{Context, Result, bail};
use runfob_gui::Renderer;
use runfob_ui::{Action::*, Ui};

fn view(name: &str) -> Result<Ui> {
    let mut ui = support::sample();
    let actions: &[_] = match name {
        "workers" => &[],
        "ram" => {
            let s = &mut ui.snapshot;
            s.mode = runfob_ui::BootMode::Ram;
            s.detached = true;
            s.workers.truncate(2);
            s.auto_capacity = 2;
            s.capacity = 2;
            s.system.available_bytes = 4_939_212_390;
            &[]
        }
        "worker" => &[Down, Enter],
        "settings" => &[Settings],
        "runs" => &[Runs],
        "saved" => &[Runs, Period],
        "report" => &[Runs, Down, Enter],
        "compare" => &[Runs, Down, Enter, Up, Right, Chart],
        "host" => &[Host],
        "save" => &[Settings, Down, Down, Down, Down, Down, Down, Enter],
        "shutdown" => &[Shutdown],
        _ => bail!(
            "expected workers, ram, worker, settings, runs, saved, report, compare, host, save or shutdown"
        ),
    };
    for &action in actions {
        ui.handle(action);
    }
    Ok(ui)
}

fn png(args: &[String]) -> Result<Vec<u8>> {
    let (screen, w, h) = match args {
        [] => ("workers", 2380, 1370),
        [name] => (name.as_str(), 2380, 1370),
        [name, width, height] => (name.as_str(), width.parse()?, height.parse()?),
        _ => bail!("expected [VIEW [WIDTH HEIGHT]]"),
    };
    let ui = view(screen)?;
    let mut renderer = Renderer::new(w, h)?;
    let pixels = renderer.render(&ui);
    Ok(tiny_skia::PixmapRef::from_bytes(pixels, w, h)
        .context("invalid RGBA image")?
        .encode_png()?)
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .context("supply OUTPUT.png [VIEW [WIDTH HEIGHT]]")?;
    std::fs::write(path, png(&args.collect::<Vec<_>>())?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use runfob_ui::{Metric, Panel, Screen};

    #[test]
    fn named_routes_use_real_navigation() {
        for (name, screen, panel) in [
            ("workers", Screen::Workers, Panel::None),
            ("ram", Screen::Workers, Panel::None),
            ("worker", Screen::Workers, Panel::Worker),
            ("settings", Screen::Workers, Panel::Settings),
            ("runs", Screen::Runs, Panel::None),
            ("saved", Screen::Runs, Panel::None),
            ("report", Screen::Report, Panel::None),
            ("compare", Screen::Report, Panel::None),
            ("host", Screen::Workers, Panel::Host),
            ("save", Screen::Workers, Panel::Save),
            ("shutdown", Screen::Workers, Panel::Shutdown),
        ] {
            let ui = view(name).unwrap();
            assert_eq!((ui.screen, ui.panel), (screen, panel));
        }
        let report = view("compare").unwrap();
        assert!(report.compare);
        assert_eq!(report.metric, Metric::Memory);
        assert_eq!(report.current_run().unwrap().id, 1846);
        assert_eq!(report.previous().unwrap().id, 1843);
        assert_eq!(report.step, Some(3));
        assert!(view("unknown").is_err());
    }

    #[test]
    fn png_round_trips_the_renderer_pixel_for_pixel() {
        let bytes = png(&["workers".into(), "800".into(), "600".into()]).unwrap();
        let decoded = tiny_skia::Pixmap::decode_png(&bytes).unwrap();
        let mut renderer = Renderer::new(800, 600).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (800, 600));
        assert!(decoded.data() == renderer.render(&support::sample()));
        assert!(png(&["workers".into(), "1280".into()]).is_err());
        assert!(png(&["workers".into(), "abc".into(), "480".into()]).is_err());
    }
}
