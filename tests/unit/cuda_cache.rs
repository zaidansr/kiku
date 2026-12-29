use super::prepare_cuda_cache;
use std::{
    ffi::OsStr,
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir();
        let pid = std::process::id();
        for _ in 0..10_000 {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("kotobar-cuda-cache-{label}-{pid}-{id}"));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("failed to create temp dir {}: {err}", path.display()),
            }
        }
        panic!("failed to allocate unique temp dir for {label}");
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cuda_cache_skipped_on_cpu_install() {
    let root = TempDir::new("cpu");
    let app = root.path().join("app");
    let local = root.path().join("local");
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(&local).unwrap();

    assert_eq!(
        prepare_cuda_cache(&app, None, None, Some(local.as_os_str())),
        None
    );
    assert!(!app.join("kernel-cache").exists());
    assert!(!local.join("KotoBar").exists());

    // A directory named ggml-cuda.dll is not a DLL file.
    fs::create_dir_all(app.join("ggml-cuda.dll")).unwrap();
    assert_eq!(
        prepare_cuda_cache(&app, None, None, Some(local.as_os_str())),
        None
    );
    assert!(!app.join("kernel-cache").exists());
    assert!(!local.join("KotoBar").exists());
}

#[test]
fn cuda_cache_uses_localappdata_and_preserves_existing_data() {
    let root = TempDir::new("gpu");
    let app = root.path().join("app");
    let local = root.path().join("local");
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(&local).unwrap();
    fs::write(app.join("ggml-cuda.dll"), b"").unwrap();

    let expected = local.join("KotoBar").join("kernel-cache");
    assert_eq!(
        prepare_cuda_cache(&app, None, None, Some(local.as_os_str())),
        Some(expected.clone())
    );
    assert!(expected.is_dir());
    assert!(!app.join("kernel-cache").exists());

    // Existing cache contents and any pre-existing folder in app are preserved.
    let cached = expected.join("ptx.bin");
    fs::write(&cached, b"cached").unwrap();
    let legacy_dir = app.join("kernel-cache");
    fs::create_dir_all(&legacy_dir).unwrap();
    let legacy_file = legacy_dir.join("legacy.bin");
    fs::write(&legacy_file, b"keep").unwrap();

    assert_eq!(
        prepare_cuda_cache(&app, None, None, Some(local.as_os_str())),
        Some(expected)
    );
    assert_eq!(fs::read(&cached).unwrap(), b"cached");
    assert_eq!(fs::read(&legacy_file).unwrap(), b"keep");
}

#[test]
fn cuda_cache_respects_explicit_config() {
    let root = TempDir::new("explicit");
    let app = root.path().join("app");
    let local = root.path().join("local");
    let custom = root.path().join("custom-cache");
    fs::create_dir_all(&app).unwrap();
    fs::create_dir_all(&local).unwrap();
    fs::write(app.join("ggml-cuda.dll"), b"").unwrap();

    assert_eq!(
        prepare_cuda_cache(&app, Some(custom.as_os_str()), None, Some(local.as_os_str())),
        None
    );
    assert!(!custom.exists());
    assert!(!app.join("kernel-cache").exists());
    assert!(!local.join("KotoBar").exists());

    assert_eq!(
        prepare_cuda_cache(&app, None, Some(OsStr::new("1")), Some(local.as_os_str())),
        None
    );
    assert!(!app.join("kernel-cache").exists());
    assert!(!local.join("KotoBar").exists());

    assert_eq!(
        prepare_cuda_cache(&app, None, Some(OsStr::new("0")), Some(local.as_os_str())),
        Some(local.join("KotoBar").join("kernel-cache"))
    );
    assert!(local.join("KotoBar").join("kernel-cache").is_dir());
    assert!(!app.join("kernel-cache").exists());
}

#[test]
fn cuda_cache_falls_back_when_localappdata_unavailable() {
    let root = TempDir::new("fallback");
    let app = root.path().join("app");
    fs::create_dir_all(&app).unwrap();
    fs::write(app.join("ggml-cuda.dll"), b"").unwrap();

    assert_eq!(prepare_cuda_cache(&app, None, None, None), None);
    assert_eq!(
        prepare_cuda_cache(&app, None, None, Some(OsStr::new(""))),
        None
    );
    assert_eq!(
        prepare_cuda_cache(&app, None, None, Some(OsStr::new("relative-local"))),
        None
    );
    assert!(!app.join("kernel-cache").exists());

    let blocking_local = root.path().join("local-file");
    fs::write(&blocking_local, b"not-a-dir").unwrap();
    assert_eq!(
        prepare_cuda_cache(&app, None, None, Some(blocking_local.as_os_str())),
        None
    );
    assert_eq!(fs::read(&blocking_local).unwrap(), b"not-a-dir");

    let local_with_file = root.path().join("local-blocked");
    fs::create_dir_all(&local_with_file).unwrap();
    let blocking_kotobar = local_with_file.join("KotoBar");
    fs::write(&blocking_kotobar, b"keep-file").unwrap();
    assert_eq!(
        prepare_cuda_cache(&app, None, None, Some(local_with_file.as_os_str())),
        None
    );
    assert_eq!(fs::read(&blocking_kotobar).unwrap(), b"keep-file");
    assert!(!app.join("kernel-cache").exists());
}
