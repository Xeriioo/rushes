//! `RUSHES_METER=1`: prints how long frames take on the CPU, from the first element built to the last one painted.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, canvas, div};

/// Frames in one line of the report.
const BATCH: usize = 120;

/// Building the elements, laying them out, painting them.
type Parts = [Duration; 3];

static FRAMES: Mutex<Vec<Parts>> = Mutex::new(Vec::new());

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RUSHES_METER").is_some())
}

/// To be painted last.
pub fn probe(started: Instant) -> Option<AnyElement> {
    on().then(|| {
        let built = Instant::now();
        div()
            .absolute()
            .size_0()
            .child(canvas(
                |_, _, _| Instant::now(),
                move |_, placed, _, _| record([built - started, placed - built, placed.elapsed()]),
            ))
            .into_any_element()
    })
}

fn record(parts: Parts) {
    let mut frames = FRAMES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    frames.push(parts);
    if frames.len() == BATCH {
        let ms = |d: Duration| d.as_secs_f32() * 1000.;
        frames.sort_by_key(|parts| parts.iter().sum::<Duration>());
        let line = |name: &str, p: f32| {
            let [build, place, paint] = frames[((BATCH - 1) as f32 * p) as usize].map(ms);
            format!("{name} {:.2} ms ({build:.2} + {place:.2} + {paint:.2})", build + place + paint)
        };
        println!("frames: {}, {}, {}", line("p50", 0.5), line("p99", 0.99), line("max", 1.));
        frames.clear();
    }
}
