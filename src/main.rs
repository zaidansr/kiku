#![windows_subsystem = "windows"]
mod archive;
mod audio;
mod check;
#[path = "../browser/src/dialogue.rs"]
mod dialogue;
mod live;
mod menu;
mod paint;
mod reading;
mod schedule;
mod speech;
mod study;
mod transcripts;
mod translate;
mod ui;
mod voice;
fn run() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap();
    // Keep CUDA's per-device JIT cache between starts, even when the default
    // profile cache is unavailable. Respect any explicit driver configuration.
    if std::env::var_os("CUDA_CACHE_PATH").is_none() {
        let cache = dir.join("kernel-cache");
        if std::fs::create_dir_all(&cache).is_ok() {
            std::env::set_var("CUDA_CACHE_PATH", cache);
        }
    }
    match std::env::args().nth(1).as_deref() {
        Some("--test") => check::bench(dir),
        Some("--demo-frames") => check::demo_frames(dir),
        Some("--packet-timing") => audio::packet_timing(),
        Some("--check-formats") => audio::check_formats(),
        Some("--device-test") => audio::capture(1, std::sync::Arc::new(0.into()), |_| {}),
        _ => unsafe { ui::run(dir.to_owned()) },
    }
}
fn main() {
    if let Err(e) = run() {
        if std::env::args().len() > 1 {
            let _ = std::fs::write("work/failed.txt", e.to_string());
        } else {
            unsafe { ui::error(&e.to_string()) }
        }
        std::process::exit(1);
    }
}
