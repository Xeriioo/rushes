//! `RUSHES_METER=1`: prints how long frames take on the CPU, from the first element built to the last one painted,
//! and how long the user waits for the few things that have a limit in PLAN.md.

use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{AnyElement, canvas, div};

/// Frames in one line of the report.
const BATCH: usize = 120;

/// When the program started.
pub static START: OnceLock<Instant> = OnceLock::new();

/// Building the elements, laying them out, painting them.
type Parts = [Duration; 3];

static FRAMES: Mutex<Vec<Parts>> = Mutex::new(Vec::new());

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("RUSHES_METER").is_some())
}

/// How long something took, or how long the user waited for it.
pub fn took(what: &str, since: Instant) {
    if on() {
        println!("{what}: {:.1} ms", since.elapsed().as_secs_f32() * 1000.);
    }
}

/// To be painted last. `filled`: the library is on screen.
pub fn probe(started: Instant, filled: bool) -> Option<AnyElement> {
    static FILLED: OnceLock<()> = OnceLock::new();
    on().then(|| {
        if filled && FILLED.set(()).is_ok() {
            took("launch", *START.get_or_init(Instant::now));
        }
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
