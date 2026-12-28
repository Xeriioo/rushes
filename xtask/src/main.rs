//! `cargo xtask <task>`. Only `shot` for now: run a program in a headless Wayland session on the real GPU, drive it
//! with a keyboard and a pointer, and capture what it shows.

mod pointer;
mod shot;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("shot") => shot::run(&args[1..]),
        _ => {
            eprintln!("usage: cargo xtask shot [options] <script> [-- program arguments]\n\n{}", shot::HELP);
            std::process::exit(2);
        }
    }
}
