use anyhow::{ensure, Result};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{
    ptr,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HANDLE, WAIT_FAILED},
    Media::Audio::*,
    System::{Com::*, Performance::*, Threading::*},
};

struct Loopback {
    // Release the client before closing its notification handle.
    client: IAudioClient,
    signal: Option<OwnedHandle>,
    rate: u32,
    channels: usize,
    bits: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Mode {
    events: bool,
    pcm_rate: Option<u32>,
}

impl Mode {
    const fn native(events: bool) -> Self {
        Self {
            events,
            pcm_rate: None,
        }
    }
    const fn pcm(rate: u32) -> Self {
        Self {
            events: false,
            pcm_rate: Some(rate),
        }
    }
}
const MODES: [Mode; 5] = [
    Mode::native(true),
    Mode::native(false),
    Mode::pcm(48000),
    Mode::pcm(44100),
    Mode::pcm(16000),
];

fn pcm_format(rate: u32) -> WAVEFORMATEX {
    let channels = if rate == 16000 { 1 } else { 2 };
    WAVEFORMATEX {
        wFormatTag: 1,
        nChannels: channels,
        nSamplesPerSec: rate,
        nAvgBytesPerSec: rate * channels as u32 * 2,
        nBlockAlign: channels * 2,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

unsafe fn loopback(output: &IMMDevice, mode: Mode) -> Result<Loopback> {
    let events = mode.events;
    let signal = if events {
        Some(OwnedHandle::from_raw_handle(
            CreateEventW(None, false, false, None)?.0,
        ))
    } else {
        None
    };
    let client: IAudioClient = output.Activate(CLSCTX_ALL, None)?;
    let converted = mode.pcm_rate.map(pcm_format);
    let fmt: *const WAVEFORMATEX = match &converted {
        Some(format) => format,
        None => client.GetMixFormat()?,
    };
    let rate = (*fmt).nSamplesPerSec;
    let channels = (*fmt).nChannels as usize;
    let bits = (*fmt).wBitsPerSample;
    let mut tag = (*fmt).wFormatTag;
    if tag == 65534 && (*fmt).cbSize >= 22 {
        tag = (*(fmt as *const WAVEFORMATEXTENSIBLE)).SubFormat.data1 as u16
    }
    let result = client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK
            | if converted.is_some() {
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
            } else {
                0
            }
            | if events {
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            } else {
                0
            },
        1_000_000,
        0,
        fmt,
        None,
    );
    if converted.is_none() {
        CoTaskMemFree(Some(fmt.cast()));
    }
    result?;
    ensure!(
        rate > 0 && channels > 0 && ((tag == 3 && bits == 32) || (tag == 1 && bits == 16)),
        "Unsupported output format ({rate} Hz, {channels} channels, {bits} bits)"
    );
    if let Some(s) = &signal {
        client.SetEventHandle(HANDLE(s.as_raw_handle()))?;
    }
    Ok(Loopback {
        client,
        signal,
        rate,
        channels,
        bits,
    })
}

unsafe fn wait_packet(signal: &Option<OwnedHandle>, timeout: u32) -> Result<()> {
    if let Some(s) = signal {
        ensure!(
            WaitForSingleObject(HANDLE(s.as_raw_handle()), timeout) != WAIT_FAILED,
            "Audio event wait failed"
        );
    } else {
        thread::sleep(Duration::from_millis(4));
    }
    Ok(())
}

// Exercise the endpoint with silence. Inspect only packet timestamps, never sample data.
pub fn packet_timing() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let output = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let render: IAudioClient = output.Activate(CLSCTX_ALL, None)?;
        let fmt = render.GetMixFormat()?;
        let result = render.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 1_000_000, 0, fmt, None);
        CoTaskMemFree(Some(fmt.cast()));
        result?;
        let size = render.GetBufferSize()?;
        let writer: IAudioRenderClient = render.GetService()?;
        let refill = || -> Result<()> {
            let n = size - render.GetCurrentPadding()?;
            if n > 0 {
                writer.GetBuffer(n)?;
                writer.ReleaseBuffer(n, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
            }
            Ok(())
        };
        refill()?;
        render.Start()?;
        let mut frequency = 0;
        QueryPerformanceFrequency(&mut frequency)?;
        let mut report = String::new();
        for events in [false, true, true, false] {
            let endpoint = loopback(&output, Mode::native(events))?;
            let client = &endpoint.client;
            let rate = endpoint.rate;
            let stream: IAudioCaptureClient = client.GetService()?;
            let mut ages = Vec::new();
            let mut gaps = 0;
            let mut waits = 0;
            client.Start()?;
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(2200) {
                if stream.GetNextPacketSize()? == 0 {
                    refill()?;
                    waits += 1;
                    wait_packet(&endpoint.signal, 25)?;
                    continue;
                }
                let (mut buf, mut frames, mut flags, mut stamp, mut now) =
                    (ptr::null_mut(), 0, 0, 0, 0);
                stream.GetBuffer(&mut buf, &mut frames, &mut flags, None, Some(&mut stamp))?;
                QueryPerformanceCounter(&mut now)?;
                stream.ReleaseBuffer(frames)?;
                if start.elapsed().as_millis() < 200 || flags & 4 != 0 {
                    continue;
                }
                if flags & 1 != 0 {
                    gaps += 1;
                }
                let us = now as i128 * 1_000_000 / frequency as i128 - stamp as i128 / 10;
                ages.push(us);
            }
            client.Stop()?;
            drop(stream);
            drop(endpoint);
            ages.sort_unstable();
            let n = ages.len();
            ensure!(n > 0, "No timestamped packets");
            report+=&format!("events={events} rate={rate} waits={waits} packets={n} gaps={gaps} first_sample_us median={} p95={} max={}\n",ages[n/2],ages[n*95/100],ages[n-1]);
            std::fs::write("work/packet-timing.txt", &report)?;
        }
        render.Stop()?;
    }
    Ok(())
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn recover(
    mut attempt: impl FnMut(Mode) -> Result<()>,
    mut retry: impl FnMut() -> bool,
) -> Result<()> {
    let mut errors = Vec::new();
    for pass in 0..3 {
        if pass > 0 && !retry() {
            return Ok(());
        }
        errors.clear();
        for mode in MODES {
            match attempt(mode) {
                Ok(()) => return Ok(()),
                Err(e) => errors.push(e.to_string()),
            }
        }
    }
    anyhow::bail!("KotoBar couldn't start audio on the Windows output device. Check that your speakers or headphones are connected, then press Listen again.\n\nDefault format: {}\nPCM conversion: {}",errors[0],errors[2])
}

pub fn capture(id: usize, active: Arc<AtomicUsize>, mut emit: impl FnMut(&[f32])) -> Result<()> {
    recover(
        |mode| capture_once(id, &active, &mut emit, mode),
        || {
            thread::sleep(Duration::from_millis(250));
            active.load(Ordering::Relaxed) == id
        },
    )
}

pub fn check_formats() -> Result<()> {
    let mut log = String::new();
    let mut converted = false;
    for mode in MODES {
        let result = capture_once(1, &AtomicUsize::new(0), &mut |_| {}, mode);
        converted |= mode.pcm_rate.is_some() && result.is_ok();
        log += &format!("{mode:?} {result:?}\n");
    }
    std::fs::write("work/audio-formats.txt", log)?;
    ensure!(converted, "No compatible PCM fallback on this device");
    recover(
        |mode| {
            if mode.pcm_rate.is_none() {
                return Err(
                    windows::core::Error::from_hresult(AUDCLNT_E_UNSUPPORTED_FORMAT).into(),
                );
            }
            capture_once(1, &AtomicUsize::new(0), &mut |_| {}, mode)
        },
        || false,
    )
}

#[test]
fn unsupported_format_falls_back_to_pcm() {
    let mut attempts = vec![];
    recover(
        |mode| {
            attempts.push(mode);
            if mode == Mode::pcm(44100) {
                Ok(())
            } else {
                Err(windows::core::Error::from_hresult(AUDCLNT_E_UNSUPPORTED_FORMAT).into())
            }
        },
        || false,
    )
    .unwrap();
    assert_eq!(attempts, &MODES[..4]);
    for rate in [16000, 44100, 48000] {
        let f = pcm_format(rate);
        let bytes = f.nAvgBytesPerSec;
        assert_eq!(bytes, rate * f.nBlockAlign as u32);
    }
}

/// Zero-allocation audio conditioner + fractional linear resampler to 16 kHz.
/// Applies an 80 Hz high-pass filter (removes DC/BGM rumble) and, when
/// downsampling from >16 kHz, a 2nd-order Butterworth anti-aliasing low-pass
/// filter at 7.2 kHz so high-frequency music/SFX never alias into speech formants.
struct Resampler {
    rate: u32,
    hp_alpha: f32,
    hp_prev_x: f32,
    hp_prev_y: f32,
    lp_active: bool,
    lp_b0: f32,
    lp_b1: f32,
    lp_b2: f32,
    lp_a1: f32,
    lp_a2: f32,
    lp_z1: f32,
    lp_z2: f32,
    prev: f32,
    has_prev: bool,
    step: f64,
    pos: f64,
}
impl Resampler {
    fn new(rate: u32) -> Self {
        let fs = rate.max(16000) as f64;
        // 80 Hz 1st-order high-pass filter.
        let rc = 1.0 / (2.0 * std::f64::consts::PI * 80.0);
        let dt = 1.0 / fs;
        let hp_alpha = (rc / (rc + dt)) as f32;

        // 2nd-order Butterworth low-pass at 7.2 kHz when downsampling.
        let lp_active = rate > 16000;
        let (lp_b0, lp_b1, lp_b2, lp_a1, lp_a2) = if lp_active {
            let fc = 7200.0_f64.min(fs * 0.45);
            let k = (std::f64::consts::PI * fc / fs).tan();
            let k2 = k * k;
            let norm = 1.0 / (1.0 + std::f64::consts::SQRT_2 * k + k2);
            let b0 = (k2 * norm) as f32;
            let b1 = (2.0 * k2 * norm) as f32;
            let b2 = b0;
            let a1 = (2.0 * (k2 - 1.0) * norm) as f32;
            let a2 = ((1.0 - std::f64::consts::SQRT_2 * k + k2) * norm) as f32;
            (b0, b1, b2, a1, a2)
        } else {
            (1., 0., 0., 0., 0.)
        };

        Self {
            rate,
            hp_alpha,
            hp_prev_x: 0.,
            hp_prev_y: 0.,
            lp_active,
            lp_b0,
            lp_b1,
            lp_b2,
            lp_a1,
            lp_a2,
            lp_z1: 0.,
            lp_z2: 0.,
            prev: 0.,
            has_prev: false,
            step: rate as f64 / 16000.0,
            pos: 0.0,
        }
    }
    #[inline]
    fn filter(&mut self, x: f32) -> f32 {
        let hp = self.hp_alpha * (self.hp_prev_y + x - self.hp_prev_x);
        self.hp_prev_x = x;
        self.hp_prev_y = hp;
        if !self.lp_active {
            return hp;
        }
        // Direct Form II Transposed biquad.
        let y = self.lp_b0 * hp + self.lp_z1;
        self.lp_z1 = self.lp_b1 * hp - self.lp_a1 * y + self.lp_z2;
        self.lp_z2 = self.lp_b2 * hp - self.lp_a2 * y;
        y
    }
    #[inline]
    fn push(&mut self, mono: f32, mut emit_sample: impl FnMut(f32)) {
        let curr = self.filter(mono);
        if self.rate == 16000 {
            emit_sample(curr);
            return;
        }
        if !self.has_prev {
            self.prev = curr;
            self.has_prev = true;
            emit_sample(curr);
            self.pos = self.step;
            return;
        }
        while self.pos <= 1.0 {
            let t = self.pos as f32;
            emit_sample(self.prev + (curr - self.prev) * t);
            self.pos += self.step;
        }
        self.pos -= 1.0;
        self.prev = curr;
    }
}

fn capture_once(
    id: usize,
    active: &AtomicUsize,
    emit: &mut impl FnMut(&[f32]),
    mode: Mode,
) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _apartment = Apartment;
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let output = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let endpoint = loopback(&output, mode)?;
        let client = &endpoint.client;
        let (rate, channels, bits) = (endpoint.rate, endpoint.channels, endpoint.bits);
        let stream: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut block = Vec::with_capacity(320);
        let mut resampler = Resampler::new(rate);
        let inv_ch = 1.0 / channels as f32;
        let mut last = Instant::now();
        while active.load(Ordering::Relaxed) == id {
            if stream.GetNextPacketSize()? == 0 {
                if last.elapsed() >= Duration::from_millis(25) {
                    // Finish a partial packet when the audio device goes idle.
                    // Keep a 20 ms cadence without accumulating polling jitter.
                    block.resize(320, 0.);
                    emit(&block);
                    block.clear();
                    last += Duration::from_millis(20);
                }
                let remaining = Duration::from_millis(25).saturating_sub(last.elapsed());
                if !remaining.is_zero() {
                    wait_packet(
                        &endpoint.signal,
                        remaining.as_micros().div_ceil(1000) as u32,
                    )?;
                }
                continue;
            }
            let (mut buf, mut frames, mut flags) = (ptr::null_mut(), 0, 0);
            stream.GetBuffer(&mut buf, &mut frames, &mut flags, None, None)?;
            for i in 0..frames as usize {
                let mut mono = 0f32;
                if flags & 2 == 0 && !buf.is_null() {
                    for c in 0..channels {
                        let j = i * channels + c;
                        mono += if bits == 32 {
                            buf.cast::<f32>().add(j).read_unaligned()
                        } else {
                            buf.cast::<i16>().add(j).read_unaligned() as f32 / 32768.
                        };
                    }
                    mono *= inv_ch;
                }
                resampler.push(mono, |sample| {
                    block.push(sample);
                    if block.len() == 320 {
                        emit(&block);
                        block.clear();
                    }
                });
            }
            stream.ReleaseBuffer(frames)?;
            last = Instant::now();
        }
        client.Stop()?;
    }
    Ok(())
}

#[derive(Default)]
struct Background {
    levels: [f32; 8],
    index: usize,
    gate: f32,
    peak: f32,
}
impl Background {
    // Learn only from a steady, low-level bed. Follow drops immediately
    // so a cut to a quiet scene doesn't mask soft dialogue.
    fn update(&mut self, level: f32, in_speech: bool) -> bool {
        // Follow recent speech level, decaying toward quiet voices after scene cuts.
        self.peak = (self.peak * 0.96).max(level);
        self.levels[self.index] = level;
        self.index = (self.index + 1) % self.levels.len();
        let low = self.levels.iter().copied().fold(f32::INFINITY, f32::min);
        let high = self.levels.iter().copied().fold(0., f32::max);
        // A sustained vowel can be just as steady as room tone. Avoid
        // raising the gate to the speaker's volume inside an utterance.
        let stable = low > 0.
            && high <= 0.018
            && high <= 1.55 * low
            && (!in_speech || high < self.peak * 0.35);
        if stable {
            self.gate = high * 1.16;
        } else if level < self.gate * 0.4 {
            self.gate = 0.;
        }
        stable
    }
}

#[derive(Default)]
pub struct Phrases {
    voice: Option<crate::voice::Voice>,
    voiced: bool,
    check_voice: bool,
    dip: usize,
    uncertain: usize,
    background: Background,
    buf: Vec<f32>,
    quiet: usize,
    speech: usize,
    next: usize,
    onset: usize,
    /// Longest utterance in 20 ms blocks; 0 means the default.
    pub(crate) limit: usize,
    pub(crate) patience: usize,
}
const LIMIT: usize = 225;
impl Phrases {
    pub fn listening() -> Self {
        Self {
            voice: crate::voice::Voice::open(),
            buf: Vec::with_capacity(225 * 320),
            ..Self::default()
        }
    }
    pub fn feed(&mut self, x: &[f32]) -> Option<(Vec<f32>, bool)> {
        if let Some(v) = &mut self.voice {
            if let Some(p) = v.update(x) {
                self.uncertain = if p < 0.10 { self.uncertain + 1 } else { 0 };
                self.voiced |= p >= 0.20;
            } else {
                self.voice = None;
                self.uncertain = 0;
            }
        }
        let level = (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        if self.background.update(level, self.speech >= 8)
            && self.speech > 0
            && self.buf.len() / 320 - self.onset < 8
        {
            self.speech = 0;
            self.quiet = 0;
            self.buf.clear();
        }
        let minimum = (self.background.peak * 0.03).clamp(0.00009, 0.002);
        // Keep this choice stable across dips in the same phrase. For
        // very soft sources the level gate recovers speech Silero misses.
        self.check_voice |= self.background.peak >= 0.006;
        let use_voice = self.voice.is_some() && self.check_voice;
        let loud = level > self.background.gate.max(minimum)
            && (!use_voice || !self.voiced || self.uncertain < 8);
        if !loud && self.speech == 0 {
            self.voiced = false;
            if level < 0.00009 {
                self.check_voice = false;
            }
            if self.buf.len() >= 1600 {
                self.buf.drain(..320);
            }
            self.buf.extend_from_slice(x);
            return None;
        }
        if self.speech == 0 {
            self.onset = self.buf.len() / 320;
        }
        self.buf.extend_from_slice(x);
        if loud {
            self.quiet = 0;
            self.speech += 1
        } else {
            self.quiet += 1
        }
        let n = self.buf.len() / 320;
        // Carry a short lead-in through background noise without submitting
        // it to Whisper. Detection runs concurrently with the first 260 ms.
        if use_voice && !self.voiced && self.next == 0 {
            if n >= 18 {
                self.buf.drain(..320);
                self.onset = 5;
                self.speech = self.speech.min(12);
            }
            if self.quiet >= 6 {
                self.check_voice = false;
                self.buf.clear();
                self.speech = 0;
                self.quiet = 0;
            }
            return None;
        }
        // Background sound or a very quiet recording can hide soft syllables.
        // Delay confirmation only, leaving the tentative draft on screen.
        let pause = if self.background.gate > 0.002 || self.background.peak < 0.008 {
            8
        } else {
            6
        };
        let pause = pause + self.patience;
        let limit = if self.limit == 0 { LIMIT } else { self.limit };
        // Prefer a sustained level dip near the end of the model window
        // over cutting across a loud syllable at the hard deadline.
        self.dip = if n >= limit * 4 / 5 && level < self.background.peak * 0.20 {
            self.dip + 1
        } else {
            0
        };
        let end = self.quiet >= pause || n >= limit || (self.dip >= 6 && self.quiet == 0);
        if end {
            let mut old = std::mem::take(self);
            self.voice = old.voice;
            self.background = old.background;
            self.limit = old.limit;
            self.patience = old.patience;
            self.buf = Vec::with_capacity(limit * 320);
            // Match the tentative input exactly when speech did not resume.
            if old.quiet >= pause {
                old.buf.truncate(old.buf.len() - (old.quiet - 5) * 320);
                let tail = old.buf.len() - 1280;
                old.buf[tail..].fill(0.);
            }
            return (old.speech >= 6).then_some((old.buf, true));
        }
        let elapsed = n - self.onset;
        if self.quiet == 1 && self.speech >= 8 && elapsed >= 15 {
            let mut draft = Vec::with_capacity(self.buf.len() + 1280);
            draft.extend_from_slice(&self.buf);
            draft.resize(draft.len() + 1280, 0.);
            return Some((draft, false));
        }
        // Leave the worker free for the imminent final on long phrases.
        if loud && n < limit - 15 && elapsed >= self.next.max(13) && self.speech >= 9 {
            // Keep short drafts responsive, then leave more time for
            // decoding as the phrase grows.
            self.next = elapsed
                + match elapsed {
                    13..=16 => 4,
                    17..=48 => 6,
                    _ => 10,
                };
            return Some((self.buf.clone(), false));
        }
        None
    }
}

#[cfg(test)]
#[path = "../tests/unit/audio.rs"]
mod audio_tests;
