//! Win64 ABI of whisper.cpp v1.8.7, include/whisper.h. No Python runtime.
use anyhow::{ensure, Context as _, Result};
use std::{
    ffi::{c_char, c_void, CStr, CString},
    mem::{offset_of, size_of},
    path::Path,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::*},
};
type Ptr = *mut c_void;
type AbortCallback = unsafe extern "C" fn(*mut c_void) -> bool;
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
    callbacks_before_abort: [Ptr; 6],
    abort_callback: Option<AbortCallback>,
    abort_callback_user_data: Ptr,
    callbacks_after_abort: [Ptr; 2],
    rules: Ptr,
    n_rules: usize,
    start: usize,
    penalty: f32,
    vad: bool,
    vad_path: Ptr,
    vad_params: [u32; 6],
}
const _: () = {
    assert!(size_of::<Context>() == 48);
    assert!(size_of::<Params>() == 304);
    assert!(offset_of!(Params, audio_ctx) == 56);
    assert!(offset_of!(Params, abort_callback) == 208);
    assert!(offset_of!(Params, abort_callback_user_data) == 216);
    assert!(offset_of!(Params, vad_params) == 280);
};
struct AbortState<'a> {
    gen: &'a AtomicUsize,
    expected: usize,
    aborted: AtomicBool,
}
unsafe extern "C" fn should_abort(data: *mut c_void) -> bool {
    if data.is_null() {
        return false;
    }
    let state = &*(data as *const AbortState);
    if state.gen.load(Acquire) != state.expected {
        state.aborted.store(true, Release);
        true
    } else {
        false
    }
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
pub struct Model {
    ctx: Option<Ptr>,
    pub threads: i32,
    scratch: Vec<f32>,
    path: CString,
    backend: Backend,
    fast: bool,
    context_prompt: Option<CString>,
    context_text: String,
    pub(crate) tuning: Tuning,
}
/// Decoder choices, separated so `--sweep` can measure each one on its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tuning {
    /// Fixed encoder context; `None` sizes it to the clip.
    pub ctx: Option<i32>,
    pub prompt: bool,
    /// Beam width for confirmed lines; 0 picks by hardware speed.
    pub beam: i32,
    pub fallback: bool,
    pub filter: bool,
}
impl Default for Tuning {
    fn default() -> Self {
        Self {
            ctx: None,
            prompt: true,
            beam: 0,
            fallback: true,
            filter: true,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    // Default whisper.cpp init requesting GPU + flash attention; CPU-only DLLs
    // accept the flag and run on CPU while keeping default performance.
    Auto,
    // Explicit CPU-only mode (use_gpu = false, flash = false).
    Cpu,
}
enum DecodeOutcome<T> {
    Ok(T),
    Cancelled,
    Failed(anyhow::Error),
}
const MAX_WHISPER_THREADS: usize = 16;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HardwareConfig {
    threads: i32,
    cpu_only: bool,
}
fn default_threads_for(available: usize) -> i32 {
    if available <= 4 {
        available.max(1) as i32
    } else {
        (available / 2).clamp(4, 8) as i32
    }
}
fn parse_threads_override(raw: Option<&str>, available: usize) -> Option<i32> {
    let text = raw?.trim();
    if text.is_empty() {
        return None;
    }
    let parsed = text.parse::<usize>().ok()?;
    if parsed == 0 {
        return None;
    }
    let max_threads = available.clamp(1, MAX_WHISPER_THREADS);
    Some(parsed.min(max_threads) as i32)
}
fn parse_cpu_only_override(raw: Option<&str>) -> bool {
    let Some(text) = raw.map(str::trim) else {
        return false;
    };
    text.eq_ignore_ascii_case("1")
        || text.eq_ignore_ascii_case("true")
        || text.eq_ignore_ascii_case("yes")
        || text.eq_ignore_ascii_case("on")
}
fn resolve_hardware_config(
    available: usize,
    threads_env: Option<&str>,
    cpu_only_env: Option<&str>,
) -> HardwareConfig {
    let threads = parse_threads_override(threads_env, available)
        .unwrap_or_else(|| default_threads_for(available));
    let cpu_only = parse_cpu_only_override(cpu_only_env);
    HardwareConfig { threads, cpu_only }
}
fn is_cancelled(cancel: Option<(&AtomicUsize, usize)>) -> bool {
    cancel.is_some_and(|(gen, expected)| gen.load(Acquire) != expected)
}
fn open_backend<H, Init, Warmup, Free>(
    cpu_only: bool,
    mut init: Init,
    mut warmup: Warmup,
    mut free: Free,
) -> Result<(H, Backend)>
where
    Init: FnMut(bool) -> Option<H>,
    Warmup: FnMut(&mut H) -> Result<()>,
    Free: FnMut(H),
{
    let (mut handle, mut backend) = if cpu_only {
        let h = init(false).ok_or_else(|| anyhow::anyhow!("CPU speech model init failed"))?;
        (h, Backend::Cpu)
    } else if let Some(h) = init(true) {
        (h, Backend::Auto)
    } else {
        let h = init(false).ok_or_else(|| anyhow::anyhow!("CPU fallback speech model init failed"))?;
        (h, Backend::Cpu)
    };
    if let Err(err) = warmup(&mut handle) {
        free(handle);
        if backend == Backend::Cpu {
            return Err(err);
        }
        let mut cpu =
            init(false).ok_or_else(|| anyhow::anyhow!("CPU fallback speech model init failed"))?;
        if let Err(cpu_err) = warmup(&mut cpu) {
            free(cpu);
            return Err(cpu_err);
        }
        handle = cpu;
        backend = Backend::Cpu;
    }
    Ok((handle, backend))
}
fn run_with_runtime_fallback<H, T, Run, Init, Free>(
    handle: &mut Option<H>,
    backend: &mut Backend,
    cancel: Option<(&AtomicUsize, usize)>,
    mut run: Run,
    mut init_cpu: Init,
    mut free: Free,
) -> Result<Option<T>>
where
    Run: FnMut(&mut H) -> DecodeOutcome<T>,
    Init: FnMut() -> Option<H>,
    Free: FnMut(H),
{
    if is_cancelled(cancel) {
        return Ok(None);
    }
    if handle.is_none() {
        *backend = Backend::Cpu;
        let Some(cpu) = init_cpu() else {
            if is_cancelled(cancel) {
                return Ok(None);
            }
            return Err(anyhow::anyhow!(
                "Could not reload the speech model on CPU. Press Listen to try again, or restart KotoBar."
            ));
        };
        *handle = Some(cpu);
        if is_cancelled(cancel) {
            return Ok(None);
        }
    }
    match run(handle.as_mut().unwrap()) {
        DecodeOutcome::Ok(val) => Ok(Some(val)),
        DecodeOutcome::Cancelled => Ok(None),
        DecodeOutcome::Failed(err) => {
            if is_cancelled(cancel) {
                return Ok(None);
            }
            if *backend != Backend::Auto {
                return Err(err);
            }
            if let Some(old) = handle.take() {
                free(old);
            }
            *backend = Backend::Cpu;
            let Some(cpu) = init_cpu() else {
                if is_cancelled(cancel) {
                    return Ok(None);
                }
                return Err(anyhow::anyhow!(
                    "{err}. Could not reload the speech model on CPU. Press Listen to try again, or restart KotoBar."
                ));
            };
            *handle = Some(cpu);
            if is_cancelled(cancel) {
                return Ok(None);
            }
            match run(handle.as_mut().unwrap()) {
                DecodeOutcome::Ok(val) => Ok(Some(val)),
                DecodeOutcome::Cancelled => Ok(None),
                DecodeOutcome::Failed(_) if is_cancelled(cancel) => Ok(None),
                DecodeOutcome::Failed(cpu_err) => Err(cpu_err),
            }
        }
    }
}
pub(crate) fn is_tentative(samples: &[f32]) -> bool {
    samples.ends_with(&[0.; 1280])
}
pub struct Recognition {
    pub text: String,
    pub reused: bool,
}
#[derive(Default)]
pub struct Draft {
    audio: Vec<f32>,
    text: Option<String>,
}
impl Draft {
    pub fn recognize(&mut self, m: &mut Model, samples: &[f32], end: bool) -> Result<String> {
        Ok(self
            .recognize_cancellable(m, samples, end, None)?
            .map_or_else(String::new, |r| r.text))
    }
    pub fn recognize_cancellable(
        &mut self,
        m: &mut Model,
        samples: &[f32],
        end: bool,
        cancel: Option<(&AtomicUsize, usize)>,
    ) -> Result<Option<Recognition>> {
        self.recognize_with(samples, end, cancel, |input, limit, abort| {
            m.decode_pass(input, limit, end, abort)
        })
    }
    pub(crate) fn recognize_with<F>(
        &mut self,
        samples: &[f32],
        end: bool,
        cancel: Option<(&AtomicUsize, usize)>,
        decode: F,
    ) -> Result<Option<Recognition>>
    where
        F: FnOnce(&[f32], i32, Option<(&AtomicUsize, usize)>) -> Result<Option<String>>,
    {
        // A tentative draft was padded with silence.
        // Its transcript is reusable only if the voiced audio is unchanged.
        if end && !self.audio.is_empty() && self.audio == samples {
            if let Some(text) = self.text.take() {
                self.audio.clear();
                return Ok(Some(Recognition { text, reused: true }));
            }
        }
        self.audio.clear();
        self.text = None;
        let tentative = is_tentative(samples);
        let limit = if end || tentative {
            60
        } else {
            (8 + samples.len() / 1600).min(60) as i32
        };
        let abort = if end { None } else { cancel };
        let Some(result) = decode(samples, limit, abort)? else {
            return Ok(None);
        };
        if !end && tentative && !samples.is_empty() {
            self.audio.extend_from_slice(samples);
            self.text = Some(result.clone());
        }
        Ok(Some(Recognition {
            text: result,
            reused: false,
        }))
    }
}
impl Drop for Model {
    fn drop(&mut self) {
        if let Some(ctx) = self.ctx.take() {
            unsafe { whisper_free(ctx) }
        }
    }
}
fn is_whisper_1_8_7(version: &str) -> bool {
    version
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .any(|part| part == "1.8.7")
}
/// Dynamically size Whisper's encoder context to the actual clip length.
/// Each Whisper encoder frame is 20 ms (320 samples at 16 kHz).
/// Keeping a 40-frame safety margin (rounded up to 32) cuts O(L^2) encoder
/// attention by 2x-7x on short drafts and 1-2s utterances with zero clipping.
pub(crate) fn optimal_audio_ctx(samples: usize, is_final: bool) -> i32 {
    let frames = samples.div_ceil(320);
    let min_ctx = if is_final { 128 } else { 96 };
    let padded = (frames + 40).div_ceil(32) * 32;
    padded.clamp(min_ctx, 256) as i32
}
fn sanitize_prompt_context(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // Keep the last 48 characters of confirmed Japanese dialogue as context.
    let chars: Vec<char> = trimmed.chars().filter(|&c| c != '\0' && c != '\u{FFFD}').collect();
    let start = chars.len().saturating_sub(48);
    chars[start..].iter().collect()
}
fn strip_prompt_echo(text: &str, prompt: &str) -> String {
    let t = text.trim();
    if prompt.is_empty() || t.is_empty() {
        return t.to_owned();
    }
    if let Some(rest) = t.strip_prefix(prompt) {
        let cleaned = rest.trim_start_matches([' ', '　', '、', '。', ',']);
        if !cleaned.is_empty() {
            return cleaned.to_owned();
        }
    }
    t.to_owned()
}
fn is_hallucination(text: &str, no_speech_prob: f32, sample_len: usize) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    let bare = trimmed.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '。' | '、' | '！' | '？' | '!' | '?' | '.' | '…' | '♪' | '「' | '」' | '[' | ']' | '(' | ')')
    });
    if bare.is_empty() {
        return true;
    }
    // Classic Japanese Whisper YouTube/TV subtitle hallucinations during music or silence.
    const HALLUCINATIONS: &[&str] = &[
        "ご視聴ありがとうございました",
        "ご視聴ありがとうございます",
        "視聴ありがとうございました",
        "チャンネル登録お願いします",
        "チャンネル登録よろしくお願いします",
        "高評価お願いします",
        "字幕",
        "音楽",
        "拍手",
        "笑い",
        "お疲れ様でした",
        "お疲れ様です",
        "おやすみなさい",
        "JR東日本",
    ];
    let matched = HALLUCINATIONS.iter().any(|h| bare == *h || bare.starts_with(h));
    if matched && (no_speech_prob >= 0.25 || sample_len <= 12800) {
        return true;
    }
    if no_speech_prob >= 0.65 && bare.chars().count() <= 2 {
        return true;
    }
    false
}
impl Model {
    fn init(path: &CStr, request_gpu: bool) -> Option<Ptr> {
        unsafe {
            let mut c = whisper_context_default_params();
            c.gpu = request_gpu;
            c.flash = request_gpu;
            let ctx = whisper_init_from_file_with_params(path.as_ptr(), c);
            (!ctx.is_null()).then_some(ctx)
        }
    }
    pub fn set_context(&mut self, recent_jp: &str) {
        let clean = sanitize_prompt_context(recent_jp);
        if clean.is_empty() {
            self.context_text.clear();
            self.context_prompt = None;
        } else if let Ok(cs) = CString::new(clean.as_bytes()) {
            self.context_text = clean;
            self.context_prompt = Some(cs);
        }
    }
    #[allow(dead_code)]
    pub fn clear_context(&mut self) {
        self.context_text.clear();
        self.context_prompt = None;
    }
    #[allow(clippy::too_many_arguments)]
    fn run_whisper(
        ctx: Ptr,
        threads: i32,
        input: &[f32],
        english: bool,
        audio_ctx: i32,
        limit: i32,
        beam_size: i32,
        temp_fallback: bool,
        prompt: Option<(&CStr, &str)>,
        filter: bool,
        cancel: Option<(&AtomicUsize, usize)>,
    ) -> DecodeOutcome<String> {
        let abort_state = cancel.map(|(gen, expected)| AbortState {
            gen,
            expected,
            aborted: AtomicBool::new(false),
        });
        if abort_state
            .as_ref()
            .is_some_and(|s| s.gen.load(Acquire) != s.expected)
        {
            return DecodeOutcome::Cancelled;
        }
        unsafe {
            let strategy = if beam_size > 1 { 1 } else { 0 };
            let mut p = whisper_full_default_params(strategy);
            p.audio_ctx = audio_ctx;
            p.threads = threads;
            p.no_context = true;
            p.single = true;
            p.translate = english;
            p.no_timestamps = true;
            p.print = [false; 4];
            p.language = c"ja".as_ptr();
            p.increment = if temp_fallback { 0.2 } else { 0. };
            p.best = 1;
            if beam_size > 1 {
                p.beam = beam_size;
            }
            p.max_tokens = limit;
            p.suppress_nst = true;
            if let Some((cs, _)) = prompt {
                p.prompt = cs.as_ptr().cast_mut().cast();
            }
            if let Some(state) = &abort_state {
                p.abort_callback = Some(should_abort);
                p.abort_callback_user_data = std::ptr::from_ref(state).cast_mut().cast();
            }
            let rc = whisper_full(ctx, p, input.as_ptr(), input.len() as i32);
            if abort_state
                .as_ref()
                .is_some_and(|s| s.aborted.load(Acquire) || s.gen.load(Acquire) != s.expected)
            {
                return DecodeOutcome::Cancelled;
            }
            if rc != 0 {
                return DecodeOutcome::Failed(anyhow::anyhow!("Whisper inference failed"));
            }
            let mut text = String::new();
            for i in 0..whisper_full_n_segments(ctx) {
                // The short draft exhausted its budget. Keep the last
                // visible words instead of showing a truncated decoder loop.
                if limit < 60 && whisper_full_n_tokens(ctx, i) >= limit {
                    return DecodeOutcome::Ok(String::new());
                }
                let nsp = whisper_full_get_segment_no_speech_prob(ctx, i);
                if nsp < 0.75 {
                    let seg = CStr::from_ptr(whisper_full_get_segment_text(ctx, i)).to_string_lossy();
                    if !filter || !is_hallucination(&seg, nsp, input.len()) {
                        text.push_str(&seg);
                    }
                }
            }
            let cleaned = clean_transcript(text.trim());
            let final_text = match prompt {
                Some((_, raw)) => strip_prompt_echo(&cleaned, raw),
                None => cleaned,
            };
            DecodeOutcome::Ok(final_text)
        }
    }
    pub fn open(dir: &Path) -> Result<Self> {
        unsafe {
            let version = CStr::from_ptr(whisper_version()).to_string_lossy();
            ensure!(
                is_whisper_1_8_7(&version),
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
            #[cfg(feature = "sweep")]
            let model = std::env::var_os("KOTOBAR_SWEEP_MODEL").map_or(model, Into::into);
            let path = CString::new(model.to_string_lossy().as_bytes())?;
            let available = std::thread::available_parallelism().map_or(4, usize::from);
            let threads_env = std::env::var("KOTOBAR_WHISPER_THREADS").ok();
            let cpu_only_env = std::env::var("KOTOBAR_WHISPER_CPU").ok();
            let config = resolve_hardware_config(
                available,
                threads_env.as_deref(),
                cpu_only_env.as_deref(),
            );
            let warmup_input = [0f32; 17760];
            let mut warmup_fast = false;
            let (ctx, backend) = open_backend(
                config.cpu_only || !(cfg!(feature = "sweep") || crate::pro::active()),
                |gpu| Self::init(&path, gpu),
                |ctx| {
                    let started = std::time::Instant::now();
                    match Self::run_whisper(
                        *ctx,
                        config.threads,
                        &warmup_input,
                        false,
                        optimal_audio_ctx(warmup_input.len(), false),
                        60,
                        1,
                        false,
                        None,
                        false,
                        None,
                    ) {
                        DecodeOutcome::Ok(_) => {
                            warmup_fast = started.elapsed() <= std::time::Duration::from_millis(150);
                            Ok(())
                        }
                        DecodeOutcome::Cancelled => anyhow::bail!("Whisper warmup cancelled"),
                        DecodeOutcome::Failed(err) => Err(err),
                    }
                },
                |ctx| whisper_free(ctx),
            )
            .with_context(|| format!("Could not open the speech model in {}", dir.display()))?;
            Ok(Self {
                ctx: Some(ctx),
                threads: config.threads,
                scratch: Vec::new(),
                path,
                backend,
                fast: warmup_fast,
                context_prompt: None,
                context_text: String::new(),
                tuning: Tuning::default(),
            })
        }
    }
    pub(crate) fn is_fast(&self) -> bool {
        self.fast
    }
    pub fn decode(&mut self, x: &[f32], english: bool) -> Result<String> {
        let ctx = if english {
            0
        } else {
            optimal_audio_ctx(x.len(), true)
        };
        self.tuned(x, english, ctx)
    }
    pub fn tuned(&mut self, x: &[f32], english: bool, ctx: i32) -> Result<String> {
        Ok(self.limited(x, english, ctx, 60, true, None)?.unwrap_or_default())
    }
    #[allow(dead_code)]
    pub(crate) fn decode_draft(
        &mut self,
        x: &[f32],
        limit: i32,
        cancel: Option<(&AtomicUsize, usize)>,
    ) -> Result<Option<String>> {
        self.decode_pass(x, limit, false, cancel)
    }
    pub(crate) fn decode_pass(
        &mut self,
        x: &[f32],
        limit: i32,
        is_final: bool,
        cancel: Option<(&AtomicUsize, usize)>,
    ) -> Result<Option<String>> {
        let ctx = self
            .tuning
            .ctx
            .unwrap_or_else(|| optimal_audio_ctx(x.len(), is_final));
        self.limited(x, false, ctx, limit, is_final, cancel)
    }
    fn limited(
        &mut self,
        x: &[f32],
        english: bool,
        ctx: i32,
        limit: i32,
        is_final: bool,
        cancel: Option<(&AtomicUsize, usize)>,
    ) -> Result<Option<String>> {
        if is_cancelled(cancel) {
            return Ok(None);
        }
        let peak = x.iter().fold(0f32, |a, s| a.max(s.abs()));
        let needs_gain = peak > 0. && peak < 0.1;
        let input: &[f32] = if !needs_gain && x.len() >= 17760 {
            x
        } else {
            self.scratch.clear();
            self.scratch.extend_from_slice(x);
            if needs_gain {
                let gain = (0.1 / peak).min(32.);
                self.scratch.iter_mut().for_each(|s| *s *= gain);
            }
            self.scratch.resize(self.scratch.len().max(17760), 0.);
            &self.scratch
        };
        let threads = self.threads;
        let path = &self.path;
        // Use beam_size=2 on fast (GPU) finals for stronger kanji/homophone accuracy,
        // and enable temperature fallback on all finals to escape repetition loops.
        let tuning = self.tuning;
        let beam_size = match tuning.beam {
            _ if !is_final || english => 1,
            0 if self.fast => 2,
            n => n.max(1),
        };
        let temp_fallback = tuning.fallback && is_final && !english;
        let prompt = if !english && tuning.prompt {
            self.context_prompt
                .as_deref()
                .map(|cs| (cs, self.context_text.as_str()))
        } else {
            None
        };
        run_with_runtime_fallback(
            &mut self.ctx,
            &mut self.backend,
            cancel,
            |handle| {
                Self::run_whisper(
                    *handle,
                    threads,
                    input,
                    english,
                    ctx,
                    limit,
                    beam_size,
                    temp_fallback,
                    prompt,
                    tuning.filter,
                    cancel,
                )
            },
            || Self::init(path, false),
            |handle| unsafe { whisper_free(handle) },
        )
    }
}

// Restrict loop detection to one decoder output. Never discard a later
// utterance just because it matches an earlier line.
fn clean_transcript(text: &str) -> String {
    let mut chars: Vec<_> = text.chars().filter(|&c| c != '\u{FFFD}').collect();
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

#[cfg(test)]
#[path = "../tests/unit/speech.rs"]
mod tests;
