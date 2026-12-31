use anyhow::{ensure, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use std::{fs, path::PathBuf, sync::OnceLock};

fn valid(token: &str) -> bool {
    let Some((msg, sig)) = token.rsplit_once('.') else {
        return false;
    };
    if msg.len() != 68
        || !msg.starts_with("KB1.")
        || !msg[4..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        return false;
    }
    let Ok(sig) = Signature::from_slice(&B64.decode(sig).unwrap_or_default()) else {
        return false;
    };
    let Ok(bytes) = B64.decode(
        include_str!("../docs/app/pro.js")
            .split("const foundingKey = '")
            .nth(1)
            .unwrap_or("")
            .split('\'')
            .next()
            .unwrap_or(""),
    ) else {
        return false;
    };
    let Ok(key) = VerifyingKey::try_from(bytes.as_slice()) else {
        return false;
    };
    key.verify_strict(msg.as_bytes(), &sig).is_ok()
}
fn file() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| anyhow::anyhow!("Local storage unavailable"))?,
    )
    .join("KotoBar")
    .join("license.txt"))
}
static ACTIVE: OnceLock<std::sync::atomic::AtomicBool> = OnceLock::new();
pub fn active() -> bool {
    ACTIVE
        .get_or_init(|| {
            std::sync::atomic::AtomicBool::new(
                file()
                    .ok()
                    .and_then(|p| fs::read_to_string(p).ok())
                    .is_some_and(|s| valid(s.trim())),
            )
        })
        .load(std::sync::atomic::Ordering::Acquire)
}
#[allow(dead_code)]
pub fn activate(token: &str) -> Result<()> {
    ensure!(
        valid(token),
        "Copy the entire KB1 key from your purchase email, then choose Activate Pro again."
    );
    let path = file()?;
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(path, token)?;
    active();
    ACTIVE
        .get()
        .unwrap()
        .store(true, std::sync::atomic::Ordering::Release);
    Ok(())
}

#[test]
fn verify_license() {
    assert!(!valid("KB1.invalid"));
    if let Ok(token) = std::env::var("KOTOBAR_TEST_LICENSE") {
        assert!(valid(&token));
        assert!(!valid(&token.replacen("KB1.", "KB1.1", 1)));
    }
}
