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
// Phrase detection doesn't depend on decoder settings, so run it once per
// detector setting. A few threads keep the PC usable meanwhile.
fn segment(files: &[&str], limit: usize, patience: usize) -> Result<Vec<Vec<Clip>>> {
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
                        let samples = load(path)?;
                        let mut phrases = audio::Phrases::listening();
                        phrases.limit = limit;
                        phrases.patience = patience;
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
    let mut out = std::io::BufWriter::new(std::fs::File::create(&args[1])?);
    let files: Vec<&str> = list.lines().filter(|l| !l.is_empty()).collect();
    let mut cached: Option<((usize, usize), Vec<Vec<Clip>>)> = None;
    let mut model = speech::Model::open(dir)?;
    for config in &args[2..] {
        let (name, keys) = config.split_once(':').unwrap_or((config, ""));
        let mut tuning = speech::Tuning::default();
        let (mut limit, mut patience, mut drafts, mut whole) = (0, 0, false, false);
        for (k, v) in keys.split(',').filter_map(|kv| kv.split_once('=')) {
            let n: i32 = v.parse()?;
            match k {
                "ctx" => tuning.ctx = (n >= 0).then_some(n),
                "prompt" => tuning.prompt = n != 0,
                "beam" => tuning.beam = n,
                "fallback" => tuning.fallback = n != 0,
                "filter" => tuning.filter = n != 0,
                "limit" => limit = n as usize,
                "patience" => patience = n as usize,
                "drafts" => drafts = n != 0,
                // Decode the file in one pass, ignoring phrase detection.
                "whole" => whole = n != 0,
                _ => anyhow::bail!("Unknown sweep key {k}"),
            }
        }
        model.tuning = tuning;
        if !whole && cached.as_ref().is_none_or(|(key, _)| *key != (limit, patience)) {
            cached = Some(((limit, patience), segment(&files, limit, patience)?));
        }
        for (i, path) in files.iter().enumerate() {
            model.clear_context();
            let decoded;
            let clips: &[Clip] = if whole {
                decoded = vec![(load(path)?, true, 0)];
                &decoded
            } else {
                &cached.as_ref().unwrap().1[i]
            };
            for (clip, end, at) in clips.iter().filter(|c| c.1 || drafts) {
                let (end, at) = (*end, *at);
                let budget = if end || speech::is_tentative(clip) {
                    60
                } else {
                    (8 + clip.len() / 1600).min(60) as i32
                };
                let t = Instant::now();
                let text = model
                    .decode_pass(clip, budget, end, None)?
                    .unwrap_or_default();
                let us = t.elapsed().as_micros() as u64;
                if end && !text.is_empty() {
                    model.set_context(&text);
                }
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
