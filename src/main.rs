#![windows_subsystem = "windows"]
mod archive;
mod audio;
mod check;
mod cues;
#[path = "../browser/src/dialogue.rs"]
mod dialogue;
mod live;
mod mel;
mod menu;
mod paint;
mod parakeet;
mod predict;
mod pro;
mod reading;
mod schedule;
mod speech;
mod study;
#[cfg(feature = "sweep")]
mod sweep;
mod transcripts;
mod translate;
mod ui;
mod voice;
fn prepare_cuda_cache(
    dir: &std::path::Path,
    cuda_cache_path: Option<&std::ffi::OsStr>,
    cuda_cache_disable: Option<&std::ffi::OsStr>,
    local_app_data: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    if cuda_cache_path.is_some()
        || cuda_cache_disable.is_some_and(|v| v == "1")
        || !dir.join("ggml-cuda.dll").is_file()
    {
        return None;
    }
    let root = std::path::Path::new(local_app_data?);
    if !root.is_absolute() {
        return None;
    }
    let cache = root.join("KotoBar").join("kernel-cache");
    std::fs::create_dir_all(&cache).ok()?;
    Some(cache)
}
fn run() -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().unwrap();
    // Keep CUDA's per-device JIT cache between starts when optional CUDA is
    // bundled, stored outside the package folder. Respect explicit config.
    if let Some(cache) = prepare_cuda_cache(
        dir,
        std::env::var_os("CUDA_CACHE_PATH").as_deref(),
        std::env::var_os("CUDA_CACHE_DISABLE").as_deref(),
        std::env::var_os("LOCALAPPDATA").as_deref(),
    ) {
        std::env::set_var("CUDA_CACHE_PATH", cache);
    }
    match std::env::args().nth(1).as_deref() {
        Some("--test") => check::bench(dir),
        #[cfg(feature = "sweep")]
        Some("--sweep") => sweep::run(dir),
        #[cfg(feature = "sweep")]
        Some("--profile") => sweep::profile(dir),
        #[cfg(feature = "sweep")]
        Some("--cost") => sweep::cost(dir),
        #[cfg(feature = "sweep")]
        Some("--clips") => sweep::clips(dir),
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
#[cfg(test)]
#[path = "../tests/unit/cuda_cache.rs"]
mod tests;
