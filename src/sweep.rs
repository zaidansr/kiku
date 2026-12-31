//! Developer-only accuracy and latency sweep.
//! `kotobar --sweep <list> <out.jsonl> <config>...`, where each list line is a
//! 16 kHz mono .wav/.npy/.f32 path and a config is `name:key=value,...`.
use crate::{audio, speech};
use anyhow::{Context, Result};
use std::{io::Write, path::Path, time::Instant};

fn load(path: &str) -> Result<Vec<f32>> {
    let raw = std::fs::read(path).with_context(|| path.to_owned())?;
    if path.ends_with(".wav") {
        let mut at = 12;
        let (mut tag, mut bits) = (0, 0);
        while at + 8 <= raw.len() {
            let size = u32::from_le_bytes(raw[at + 4..at + 8].try_into()?) as usize;
            let body = &raw[at + 8..(at + 8 + size).min(raw.len())];
            if &raw[at..at + 4] == b"fmt " {
                tag = u16::from_le_bytes(body[..2].try_into()?);
                bits = u16::from_le_bytes(body[14..16].try_into()?);
                let rate = u32::from_le_bytes(body[4..8].try_into()?);
                anyhow::ensure!(rate == 16000 && body[2] == 1, "Expected 16 kHz mono");
            } else if &raw[at..at + 4] == b"data" {
                return Ok(if tag == 1 && bits == 16 {
                    body.chunks_exact(2)
                        .map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.)
                        .collect()
                } else {
                    anyhow::ensure!(bits == 32, "Unsupported wav format {tag}/{bits}");
                    body.chunks_exact(4)
                        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                        .collect()
                });
            }
            at += 8 + size + size % 2;
        }
        anyhow::bail!("No audio in {path}");
    }
    let body = if path.ends_with(".npy") { &raw[128..] } else { &raw[..] };
    Ok(body
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect())
}

type Clip = (Vec<f32>, bool, usize);

/// How to turn a recording into phrases. Decoder settings don't affect this.
#[derive(Clone, Copy, Default, PartialEq)]
struct Source {
    limit: usize,
    /// Replay through 48 kHz: 0 no, 1 box average (Beta 9), 2 current filter.
    resample: i32,
    /// Speech-to-hiss ratio in dB, for hiss between 9 and 15 kHz. That is above
    /// what 16 kHz audio can hold, so only a poor filter lets it through.
    hiss: Option<i32>,
}

fn replay(x: Vec<f32>, source: Source) -> Vec<f32> {
    if source.resample == 0 {
        return x;
    }
    use std::f32::consts::PI;
    let level = (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt();
    let gain = source.hiss.map_or(0., |db| level * 10f32.powf(-db as f32 / 20.));
    // Windowed sinc, 16 to 48 kHz.
    let taps: Vec<f32> = (-48..=48)
        .map(|n| {
            let t = n as f32 / 3.;
            let sinc = if n == 0 { 1. } else { (PI * t).sin() / (PI * t) };
            sinc * (0.5 + 0.5 * (PI * n as f32 / 49.).cos())
        })
        .collect();
    let (mut seed, mut smooth) = (0x2545_f491u32, [0f32; 2]);
    let wide = (0..x.len() * 3).map(|i| {
        let mut v = 0.;
        for (k, tap) in taps.iter().enumerate() {
            let at = i as isize + 48 - k as isize;
            if at >= 0 && at % 3 == 0 {
                v += x.get(at as usize / 3).copied().unwrap_or(0.) * tap;
            }
        }
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let white = seed as f32 / u32::MAX as f32 - 0.5;
        // Low-pass at about 3 kHz, then shift up to 12 kHz.
        smooth[0] += 0.33 * (white - smooth[0]);
        smooth[1] += 0.33 * (smooth[0] - smooth[1]);
        v + smooth[1] * 2. * (PI * i as f32 / 2.).cos() * gain * 8.
    });
    let mut out = Vec::with_capacity(x.len());
    if source.resample == 1 {
        let wide: Vec<f32> = wide.collect();
        out.extend(wide.chunks_exact(3).map(|c| (c[0] + c[1] + c[2]) / 3.));
    } else {
        let mut filter = audio::Resampler::new(48000);
        for v in wide {
            filter.push(v, |s| out.push(s));
        }
    }
    out
}

// A few threads keep the PC usable meanwhile.
fn segment(files: &[&str], source: Source) -> Result<Vec<Vec<Clip>>> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(vec![Vec::new(); files.len()]);
    std::thread::scope(|scope| -> Result<()> {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| -> Result<()> {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(path) = files.get(i) else {
                            return Ok(());
                        };
                        let samples = replay(load(path)?, source);
                        let mut phrases = audio::Phrases::listening();
                        phrases.limit = source.limit;
                        let mut clips = Vec::new();
                        for (b, block) in samples
                            .chunks_exact(320)
                            .chain(std::iter::repeat_n(&[0.; 320][..], 20))
                            .enumerate()
                        {
                            if let Some((clip, end)) = phrases.feed(block) {
                                clips.push((clip, end, (b + 1) * 20));
                            }
                        }
                        done.lock().unwrap()[i] = clips;
                    }
                })
            })
            .collect();
        for w in workers {
            w.join().unwrap()?;
        }
        Ok(())
    })?;
    Ok(done.into_inner().unwrap())
}

pub fn run(dir: &Path) -> Result<()> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let list = std::fs::read_to_string(&args[0])?;
    let files: Vec<&str> = list.lines().filter(|l| !l.is_empty()).collect();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&args[1])?);
    let mut cached: Option<(Source, Vec<Vec<Clip>>)> = None;
    let mut model = speech::Model::open(dir)?;
    for config in &args[2..] {
        let (name, keys) = config.split_once(':').unwrap_or((config, ""));
        let mut source = Source::default();
        let mut drafts = false;
        (model.window, model.spare) = (None, 84);
        for (k, v) in keys.split(',').filter_map(|kv| kv.split_once('=')) {
            let n: i32 = v.parse()?;
            match k {
                "spare" => model.spare = n as usize,
                "window" => model.window = Some(n),
                "limit" => source.limit = n as usize,
                "resample" => source.resample = n,
                "hiss" => source.hiss = Some(n),
                "drafts" => drafts = n != 0,
                _ => anyhow::bail!("Unknown sweep key {k}"),
            }
        }
        if cached.as_ref().is_none_or(|(key, _)| *key != source) {
            cached = Some((source, segment(&files, source)?));
        }
        for (path, clips) in files.iter().zip(&cached.as_ref().unwrap().1) {
            for (clip, end, at) in clips.iter().filter(|c| c.1 || drafts) {
                let budget = speech::draft_budget(clip, *end);
                let t = Instant::now();
                let text = model.decode_pass(clip, budget, None)?.unwrap_or_default();
                let us = t.elapsed().as_micros() as u64;
                let row = serde_json::json!({
                    "config": name, "file": path, "end": end, "at": at,
                    "audio_ms": clip.len() / 16, "us": us, "text": text,
                });
                writeln!(out, "{row}")?;
            }
        }
        out.flush()?;
    }
    Ok(())
}

/// Time each stage on real recordings, as milliseconds per second of audio.
/// `kotobar --profile <list>`
pub fn profile(dir: &Path) -> Result<()> {
    let list = std::fs::read_to_string(std::env::args().nth(2).context("Missing list")?)?;
    let audio: Vec<Vec<f32>> = list
        .lines()
        .filter(|l| !l.is_empty())
        .take(24)
        .map(load)
        .collect::<Result<_>>()?;
    let seconds = audio.iter().map(Vec::len).sum::<usize>() as f64 / 16000.;
    let report = |name: &str, n: usize, t: std::time::Duration| {
        let ms = t.as_secs_f64() * 1000.;
        println!(
            "PROFILE {name:26} n {n:6}  each {:9.4} ms  per audio second {:8.3} ms",
            ms / n.max(1) as f64,
            ms / seconds
        );
    };
    for quiet in [false, true] {
        if quiet {
            speech::silence_logs();
        }
        let t = Instant::now();
        let mut voice = crate::voice::Voice::open().context("No voice model")?;
        let mut n = 0;
        for block in audio.iter().flat_map(|a| a.chunks_exact(320)) {
            voice.update(block);
            n += 1;
        }
        report(if quiet { "voice, logs off" } else { "voice, logs on" }, n, t.elapsed());
    }
    let t = Instant::now();
    let mut filter = audio::Resampler::new(48000);
    let (mut n, mut sum) = (0, 0.);
    for v in audio.iter().flatten() {
        for _ in 0..3 {
            filter.push(*v, |s| sum += s);
            n += 1;
        }
    }
    std::hint::black_box(sum);
    report("resample 48 kHz", n, t.elapsed());
    let t = Instant::now();
    let mut clips = Vec::new();
    let mut n = 0;
    for a in &audio {
        let mut phrases = audio::Phrases::listening();
        for block in a.chunks_exact(320).chain(std::iter::repeat_n(&[0.; 320][..], 20)) {
            n += 1;
            clips.extend(phrases.feed(block));
        }
    }
    report("phrases incl. voice", n, t.elapsed());
    let mut model = speech::Model::open(dir)?;
    let mut lines = Vec::new();
    for kind in ["draft", "final"] {
        let mut took = std::time::Duration::ZERO;
        let mut n = 0;
        for (clip, _) in clips.iter().filter(|c| c.1 == (kind == "final")) {
            let budget = speech::draft_budget(clip, kind == "final");
            let t = Instant::now();
            lines.extend(model.decode_pass(clip, budget, None)?);
            took += t.elapsed();
            n += 1;
        }
        report(kind, n, took);
    }
    lines.retain(|l| !l.is_empty());
    lines.sort();
    lines.dedup();
    let reader = crate::reading::Reader::open(dir)?;
    for name in ["words, dictionary cold", "words, warm", "words, cached"] {
        // The cache holds 256 lines, so a longer list in order never hits it.
        let some = if name.ends_with("cached") { &lines[..lines.len().min(50)] } else { &lines[..] };
        if name.ends_with("cached") {
            some.iter().for_each(|l| drop(reader.words(l)));
        }
        let t = Instant::now();
        some.iter().for_each(|l| drop(std::hint::black_box(reader.words(l))));
        report(name, some.len(), t.elapsed());
    }
    let cues: Vec<_> = (0..1500)
        .map(|i| crate::cues::Cue {
            start: i * 3000,
            end: i * 3000 + 2000,
            text: lines[i as usize % lines.len()].clone(),
        })
        .collect();
    let mut look = crate::cues::Lookahead::new(cues);
    let t = Instant::now();
    for l in &lines {
        look.reset();
        std::hint::black_box(look.confirm(l, 0));
    }
    report("subtitle search", lines.len(), t.elapsed());
    unsafe {
        crate::paint::init();
        let mut cap = crate::paint::LiveCaption::default();
        let t = Instant::now();
        for l in &lines {
            cap.render(&reader, l, "This is an example of a translation.", 624, 23.);
        }
        report("draw caption", lines.len(), t.elapsed());
    }
    Ok(())
}

/// Cost of one model at several windows, on one machine and the same clips.
/// `kotobar --cost <list>`, with KOTOBAR_SWEEP_MODEL choosing the model.
pub fn cost(dir: &Path) -> Result<()> {
    let list = std::fs::read_to_string(std::env::args().nth(2).context("Missing list")?)?;
    let files: Vec<&str> = list.lines().filter(|l| !l.is_empty()).take(4).collect();
    let clips: Vec<Clip> = segment(&files, Source::default())?.into_iter().flatten().collect();
    let mut model = speech::Model::open(dir)?;
    for window in [256, 384, 512, 256] {
        model.window = Some(window);
        let mut times = Vec::new();
        for (clip, end, _) in clips.iter().filter(|c| c.0.len() < 225 * 320).take(16) {
            let t = Instant::now();
            model.decode_pass(clip, speech::draft_budget(clip, *end), None)?;
            times.push(t.elapsed().as_millis());
        }
        times.sort_unstable();
        println!("COST window {window} median {} ms of {}", times[times.len() / 2], times.len());
    }
    Ok(())
}

/// Save the phrases KotoBar would cut, so other models hear the same audio.
/// `kotobar --clips <list> <out dir> <limit>`
pub fn clips(_: &Path) -> Result<()> {
    let args: Vec<String> = std::env::args().skip(2).collect();
    anyhow::ensure!(args.len() == 3, "Expected a list, a folder and a limit");
    let list = std::fs::read_to_string(&args[0])?;
    let files: Vec<&str> = list.lines().filter(|l| !l.is_empty()).collect();
    let source = Source { limit: args[2].parse()?, ..Source::default() };
    let out = Path::new(&args[1]);
    std::fs::create_dir_all(out)?;
    let mut index = std::io::BufWriter::new(std::fs::File::create(out.join("index.jsonl"))?);
    let mut n = 0;
    for (path, clips) in files.iter().zip(segment(&files, source)?) {
        for (clip, end, at) in clips {
            let name = format!("{n}.f32");
            let raw: Vec<u8> = clip.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(out.join(&name), raw)?;
            writeln!(index, "{}", serde_json::json!({"clip": name, "file": path, "end": end, "at": at}))?;
            n += 1;
        }
    }
    Ok(index.flush()?)
}
