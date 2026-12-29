//! Streaming Silero probabilities via the bundled whisper.cpp 1.8.7 ABI.
use std::ffi::{c_char, c_void, CString};
use std::ptr::NonNull;

#[repr(C)]
struct Params {
    threads: i32,
    gpu: bool,
    device: i32,
}
#[link(name = "whisper", kind = "raw-dylib")]
extern "C" {
    fn whisper_vad_init_from_file_with_params(path: *const c_char, params: Params) -> *mut c_void;
    fn whisper_vad_detect_speech_no_reset(ctx: *mut c_void, samples: *const f32, n: i32) -> bool;
    fn whisper_vad_n_probs(ctx: *mut c_void) -> i32;
    fn whisper_vad_probs(ctx: *mut c_void) -> *const f32;
    fn whisper_vad_free(ctx: *mut c_void);
    fn whisper_vad_reset_state(ctx: *mut c_void);
}

pub struct Voice {
    ctx: NonNull<c_void>,
    buffer: [f32; 512],
    filled: usize,
    probability: f32,
}
impl Voice {
    pub fn open() -> Option<Self> {
        let path = std::env::current_exe().ok()?.parent()?.join("silero.bin");
        if !path.is_file() {
            return None;
        }
        let path = CString::new(path.to_str()?).ok()?;
        let ctx = NonNull::new(unsafe {
            whisper_vad_init_from_file_with_params(
                path.as_ptr(),
                Params {
                    threads: 1,
                    gpu: false,
                    device: 0,
                },
            )
        })?;
        // Streaming inference skips the normal per-file LSTM reset.
        unsafe { whisper_vad_reset_state(ctx.as_ptr()) };
        Some(Self {
            ctx,
            buffer: [0.; 512],
            filled: 0,
            probability: 0.,
        })
    }
    pub fn update(&mut self, mut samples: &[f32]) -> Option<f32> {
        let ctx = self.ctx.as_ptr();
        while !samples.is_empty() {
            let take = samples.len().min(512 - self.filled);
            self.buffer[self.filled..self.filled + take].copy_from_slice(&samples[..take]);
            self.filled += take;
            samples = &samples[take..];
            if self.filled == 512 {
                unsafe {
                    if !whisper_vad_detect_speech_no_reset(ctx, self.buffer.as_ptr(), 512)
                        || whisper_vad_n_probs(ctx) < 1
                    {
                        return None;
                    }
                    self.probability = *whisper_vad_probs(ctx).as_ref()?;
                }
                self.filled = 0;
            }
        }
        self.probability.is_finite().then_some(self.probability)
    }
}
impl Drop for Voice {
    fn drop(&mut self) {
        unsafe { whisper_vad_free(self.ctx.as_ptr()) }
    }
}
