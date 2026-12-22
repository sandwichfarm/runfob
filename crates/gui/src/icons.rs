//! Paths shared with the approved runfob mark and console icons.
//! Only these compiled-in paths are parsed. Job metadata is always plain text.

use std::sync::LazyLock;
use svgtypes::{SimplePathSegment::*, SimplifyingPathParser};
use tiny_skia::{Path, PathBuilder};

fn parse(svg: &str) -> Path {
    let mut path = PathBuilder::new();
    for segment in SimplifyingPathParser::from(svg) {
        match segment.expect("valid built-in icon") {
            MoveTo { x, y } => path.move_to(x as f32, y as f32),
            LineTo { x, y } => path.line_to(x as f32, y as f32),
            CurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => path.cubic_to(
                x1 as f32, y1 as f32, x2 as f32, y2 as f32, x as f32, y as f32,
            ),
            Quadratic { x1, y1, x, y } => path.quad_to(x1 as f32, y1 as f32, x as f32, y as f32),
            ClosePath => path.close(),
        }
    }
    path.finish().expect("nonempty built-in icon")
}

macro_rules! icons {
    ($($name:ident => $path:literal),+ $(,)?) => {
        #[derive(Clone, Copy, PartialEq)]
        pub(crate) enum Icon { $($name),+ }

        impl Icon {
            pub fn path(self) -> &'static Path {
                match self {
                    $( Self::$name => {
                        static PATH: LazyLock<Path> = LazyLock::new(|| parse($path));
                        &PATH
                    } ),+
                }
            }
        }
    };
}

icons! {
    Mark => "M6 38C2 15 24 1 43 10l70 32q15 7 9 23l-16 41c-4 10-12 13-24 10L32 99c-9-3-15-9-17-19ZM34 47a10 10 0 1 0 0-20 10 10 0 1 0 0 20ZM48 46h24l24 23-26 25H46l26-25Z",
    Folder => "M3 5h7l2 3h9v12H3z M3 11h18",
    History => "M3 11a9 9 0 1 1 2 7M3 4v7h7M12 7v5l4 2",
    Slots => "M3 5h18v5H3z M3 14h18v5H3z M6 7h1m-1 9h1",
    Switch => "M4 8h16l-4-4M20 16H4l4 4",
    Audio => "M3 9h4l5-4v14l-5-4H3z M16 8c2.5 2.5 2.5 5.5 0 8 M19 5c4.5 4 4.5 10 0 14",
    Muted => "M3 9h4l5-4v14l-5-4H3z M16 9l6 6m-6 0 6-6",
    Tune => "M3 7h3m5 0h10M3 17h10m5 0h3M11 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0ZM18 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Z",
    Cpu => "M5 5h14v14H5z M9 9h6v6H9z M9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3",
    Ram => "M3 6h18v10H3z M6 16v2m4-2v2m4-2v2m4-2v2M7 10v2m5-2v2m5-2v2",
    Next => "m9 6 6 6-6 6",
    Left => "M20 12H4m7-7-7 7 7 7",
    Close => "m6 6 12 12M18 6 6 18",
    Pause => "M7 5h3v14H7zM14 5h3v14h-3z",
    Play => "M7 4v16l12-8z",
    Eth => "M3 5h18v14H3zM7 9h10v5h-2v2H9v-2H7z",
    Network => "M13 18H4L8 14M4 18l4 4M11 6h9l-4-4M20 6l-4 4",
    Plug => "M6 9h12v10q0 3-3 3H9q-3 0-3-3ZM8 9V2h8v7m-5-3V5m2 1V5",
    Host => "M3 4h18v13H3zM12 17v3M7 20h10",
    Branch => "M6 6a2 2 0 1 1 0-4 2 2 0 1 1 0 4Zm0 16a2 2 0 1 1 0-4 2 2 0 1 1 0 4Zm12-12a2 2 0 1 1 0-4 2 2 0 1 1 0 4ZM6 6v12m12-8v1q0 4-6 4t-6 3",
    Check => "m4 12 5 5 11-11",
    Down => "M12 3v18l-6-6m6 6 6-6",
    Up => "M12 21V3l-6 6m6-6 6 6",
    Power => "M12 3v9m-5-7a9 9 0 1 0 10 0",
    Clock => "M12 21a9 9 0 1 1 0-18 9 9 0 1 1 0 18ZM12 7v5l3 2",
}
