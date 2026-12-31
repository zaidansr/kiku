#[path = "../../src/reading.rs"]
mod reading;
// Shared caption prediction must keep building on every platform.
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../src/cues.rs"]
mod cues;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../src/mel.rs"]
mod mel;
#[cfg(test)]
#[allow(dead_code)]
#[path = "../../src/predict.rs"]
mod predict;
use flate2::read::GzDecoder;
use std::{
    ffi::{c_char, CStr, CString},
    io::Read,
    sync::OnceLock,
};

fn unpack(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    GzDecoder::new(data).read_to_end(&mut out).ok()?;
    Some(out)
}
fn convert(input: &str) -> String {
    static MODEL: OnceLock<Option<reading::Reader>> = OnceLock::new();
    let model = MODEL.get_or_init(|| {
        let dic = unpack(include_bytes!("../../docs/app/dictionary/readings.bin.gz"))?;
        let matrix = unpack(include_bytes!("../../docs/app/dictionary/matrix.bin.gz"))?;
        reading::Reader::from_parts(dic, matrix).ok()
    });
    let Some(reader) = model else {
        return String::new();
    };
    let mut result = String::new();
    for part in input.split_inclusive(['。', '！', '？', '\n']) {
        let mut chars = part.chars();
        loop {
            let phrase = chars.by_ref().take(512).collect::<String>();
            if phrase.is_empty() {
                break;
            }
            for word in reader.words(&phrase) {
                result.push_str(&word.join("\t"));
                result.push('\n');
            }
        }
    }
    result
}

/// # Safety
/// The input must be a valid, nul-terminated UTF-8 C string for the duration of this call.
#[no_mangle]
pub unsafe extern "C" fn kotobar_read(text: *const c_char) -> *mut c_char {
    if text.is_null() {
        return std::ptr::null_mut();
    }
    std::panic::catch_unwind(|| {
        let input = CStr::from_ptr(text).to_str().ok()?;
        Some(CString::new(convert(input)).ok()?.into_raw())
    })
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}
/// # Safety
/// Pass a pointer returned by kotobar_read only once.
#[no_mangle]
pub unsafe extern "C" fn kotobar_free(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr))
    }
}
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_app_kotobar_Reader_read(
    mut env: jni::JNIEnv,
    _: jni::objects::JClass,
    source: jni::objects::JString,
) -> jni::sys::jstring {
    let Ok(input) = env.get_string(&source).map(String::from) else {
        return std::ptr::null_mut();
    };
    let out = std::panic::catch_unwind(|| convert(&input)).unwrap_or_default();
    env.new_string(out)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[test]
fn apple_bridge() {
    for _ in 0..3 {
        let input = CString::new("日本語を勉強しています").unwrap();
        unsafe {
            let p = kotobar_read(input.as_ptr());
            assert!(!p.is_null());
            assert!(CStr::from_ptr(p)
                .to_str()
                .unwrap()
                .contains("日本語\tにほんご\tnihongo\tJapanese"));
            kotobar_free(p)
        }
    }
}
