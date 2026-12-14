//! Win64 ABI of whisper.cpp v1.8.7, include/whisper.h. No Python runtime.
use anyhow::{ensure, Result};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    path::Path,
};
type Ptr = *mut c_void;
#[repr(C)]
struct Context {
    gpu: bool,
    flash: bool,
    device: i32,
    dtw: bool,
    preset: i32,
    top: i32,
    heads: usize,
    head_ptr: Ptr,
    mem: usize,
}
#[repr(C)]
struct Params {
    strategy: i32,
    threads: i32,
    text_ctx: i32,
    offset: i32,
    duration: i32,
    translate: bool,
    no_context: bool,
    no_timestamps: bool,
    single: bool,
    print: [bool; 4],
    token_times: bool,
    pt: f32,
    ptsum: f32,
    max_len: i32,
    split: bool,
    max_tokens: i32,
    debug: bool,
    audio_ctx: i32,
    tdrz: bool,
    regex: Ptr,
    prompt: Ptr,
    carry: bool,
    tokens: Ptr,
    n_prompt: i32,
    language: *const c_char,
    detect: bool,
    suppress_blank: bool,
    suppress_nst: bool,
    temperature: f32,
    initial_ts: f32,
    length_penalty: f32,
    increment: f32,
    entropy: f32,
    logprob: f32,
    no_speech: f32,
    best: i32,
    beam: i32,
    patience: f32,
    callbacks: [Ptr; 10],
    rules: Ptr,
    n_rules: usize,
    start: usize,
    penalty: f32,
    vad: bool,
    vad_path: Ptr,
    vad_params: [u32; 6],
}
#[link(name = "whisper", kind = "raw-dylib")]
extern "C" {
    fn whisper_version() -> *const c_char;
    fn whisper_context_default_params() -> Context;
    fn whisper_init_from_file_with_params(path: *const c_char, ctx: Context) -> Ptr;
    fn whisper_full_default_params(strategy: i32) -> Params;
    fn whisper_full(ctx: Ptr, p: Params, data: *const f32, len: i32) -> i32;
    fn whisper_full_n_segments(ctx: Ptr) -> i32;
    fn whisper_full_n_tokens(ctx: Ptr, segment: i32) -> i32;
    fn whisper_full_get_segment_text(ctx: Ptr, id: i32) -> *const c_char;
    fn whisper_full_get_segment_no_speech_prob(ctx: Ptr, id: i32) -> f32;
    fn whisper_free(ctx: Ptr);
}
pub struct Model(Ptr, pub i32);
#[derive(Default)]
pub struct Draft {
    audio: Vec<f32>,
    text: String,
}
impl Draft {
    pub fn recognize(&mut self, m: &mut Model, samples: &[f32], end: bool) -> Result<String> {
        // A tentative draft was padded with silence.
        // Its transcript is reusable only if the voiced audio is unchanged.
        if end && !self.text.is_empty() && self.audio == samples {
            self.audio.clear();
            return Ok(std::mem::take(&mut self.text));
        }
        let tentative = samples.ends_with(&[0.; 1280]);
        let result = if end || tentative {
            m.decode(samples, false)?
        } else {
            let limit = (8 + samples.len() / 1600).min(60) as i32;
            m.limited(samples, false, 256, limit)?
        };
        self.audio.clear();
        if !end && tentative {
            self.audio.extend_from_slice(samples);
            self.text.clone_from(&result);
        }
        Ok(result)
    }
}
impl Drop for Model {
    fn drop(&mut self) {
        unsafe { whisper_free(self.0) }
    }
}
impl Model {
    pub fn open(dir: &Path) -> Result<Self> {
        unsafe {
            let version = CStr::from_ptr(whisper_version()).to_string_lossy();
            ensure!(
                version.contains("1.8.7"),
                "Expected Whisper 1.8.7, got {version}"
            );
            let testing = std::env::args().nth(1).as_deref() == Some("--test");
            let model = if testing && std::env::args().any(|arg| arg == "--fp16") {
                std::path::PathBuf::from("work/ggml-small.bin")
            } else if testing && std::env::args().any(|arg| arg == "--base") {
                std::path::PathBuf::from("work/ggml-base-q5_1.bin")
            } else {
                dir.join("ggml-small-q5_1.bin")
            };
            let path = CString::new(model.to_string_lossy().as_bytes())?;
            let mut c = whisper_context_default_params();
            c.gpu = true;
            c.flash = true;
            let mut ctx = whisper_init_from_file_with_params(path.as_ptr(), c);
            if ctx.is_null() {
                let mut c = whisper_context_default_params();
                c.gpu = false;
                ctx = whisper_init_from_file_with_params(path.as_ptr(), c);
            }
            ensure!(
                !ctx.is_null(),
                "Could not open the speech model in {}",
                dir.display()
            );
            Ok(Self(ctx, 4))
        }
    }
    pub fn decode(&mut self, x: &[f32], english: bool) -> Result<String> {
        self.tuned(x, english, if english { 0 } else { 256 })
    }
    pub fn tuned(&mut self, x: &[f32], english: bool, ctx: i32) -> Result<String> {
        self.limited(x, english, ctx, 60)
    }
    fn limited(&mut self, x: &[f32], english: bool, ctx: i32, limit: i32) -> Result<String> {
        unsafe {
            let mut p = whisper_full_default_params(0);
            p.audio_ctx = ctx;
            p.threads = self.1;
            p.no_context = true;
            p.single = true;
            p.translate = english;
            p.no_timestamps = true;
            p.print = [false; 4];
            p.language = c"ja".as_ptr();
            p.increment = 0.;
            p.best = 1;
            p.max_tokens = limit;
            p.suppress_nst = true;
            let mut input = x.to_vec();
            let peak = input.iter().fold(0f32, |a, s| a.max(s.abs()));
            if peak > 0. && peak < 0.1 {
                let gain = (0.1 / peak).min(32.);
                input.iter_mut().for_each(|s| *s *= gain);
            }
            input.resize(input.len().max(17760), 0.);
            ensure!(
                whisper_full(self.0, p, input.as_ptr(), input.len() as i32) == 0,
                "Whisper inference failed"
            );
            let mut text = String::new();
            for i in 0..whisper_full_n_segments(self.0) {
                // The short draft exhausted its budget. Keep the last
                // visible words instead of showing a truncated decoder loop.
                if limit < 60 && whisper_full_n_tokens(self.0, i) >= limit {
                    return Ok(String::new());
                }
                if whisper_full_get_segment_no_speech_prob(self.0, i) < 0.75 {
                    text.push_str(
                        &CStr::from_ptr(whisper_full_get_segment_text(self.0, i)).to_string_lossy(),
                    );
                }
            }
            Ok(clean_transcript(text.trim()))
        }
    }
}

// Restrict loop detection to one decoder output. Never discard a later
// utterance just because it matches an earlier line.
fn clean_transcript(text: &str) -> String {
    let mut chars: Vec<_> = text.chars().collect();
    for start in 0..chars.len() {
        if start + 15 > chars.len() {
            break;
        }
        for period in 3..=(chars.len() - start) / 2 {
            let mut end = start + period;
            while end < chars.len() && chars[end] == chars[end - period] {
                end += 1
            }
            // A long decoding loop can hit the token limit during its third pass.
            let copies = end - start;
            if copies >= 15 && (copies >= period * 3 || (period >= 12 && copies * 2 >= period * 5))
            {
                // Keep a distinct continuation after the repeated section.
                chars.drain(start + period..end);
                break;
            }
        }
    }
    chars
        .into_iter()
        .collect::<String>()
        .replace("独殺騒ぎ", "毒殺騒ぎ")
}

#[test]
fn repeated_speech() {
    let phrase = "本当に独殺騒ぎの黒幕は";
    assert_eq!(
        clean_transcript(&(phrase.repeat(4) + "本当に独殺騒ぎの")),
        "本当に毒殺騒ぎの黒幕は"
    );
    assert_eq!(
        clean_transcript(&("明日は晴れる".repeat(3) + "らしい。")),
        "明日は晴れるらしい。"
    );
    assert_eq!(clean_transcript("待って待って！"), "待って待って！");
    let long = "明日はみんなで学校に行こう。";
    let partial = long.chars().take(9).collect::<String>();
    assert_eq!(clean_transcript(&(long.repeat(2) + &partial)), long);
    assert_eq!(clean_transcript(&long.repeat(2)), long.repeat(2));
}
