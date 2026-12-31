use anyhow::{ensure, Result};
use ort::{
    session::{run_options::{HasSelectedOutputs, OutputSelector, RunOptions}, Session, SessionInputValue},
    value::{DynValue, Tensor},
};
use sentencepiece_rs::SentencePieceProcessor;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Read, Write},
    time::Instant,
};

mod head;
struct Translator {
    head: head::Head,
    encoder: Session,
    first: Session,
    decoder: Session,
    first_names: Vec<String>,
    decoder_names: Vec<String>,
    // Without word alignment, skip the cross-attention outputs.
    first_text: RunOptions<HasSelectedOutputs>,
    decoder_text: RunOptions<HasSelectedOutputs>,
    sp: SentencePieceProcessor,
    ids: HashMap<String, i64>,
    pieces: Vec<String>,
}
impl Translator {
    fn new() -> Result<Self> {
        let dir = std::env::current_exe()?.parent().unwrap().to_owned();
        let timer = Instant::now();
        let available = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = std::env::var("KOTOBAR_THREADS")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or_else(|| (available / 2).clamp(2, 4))
            .clamp(1, available.min(8));
        ort::init_from(dir.join("onnxruntime-1.20.1.dll").to_string_lossy())
            .with_global_thread_pool(
                ort::environment::GlobalThreadPoolOptions::default()
                    .with_intra_threads(threads)?
                    .with_inter_threads(1)?,
            )
            .with_telemetry(false)
            .commit()?;
        if std::env::args().nth(1).as_deref() == Some("--test") {
            eprintln!("runtime {:?}", timer.elapsed())
        }
        let model = dir.join("model");
        let t = Instant::now();
        let session = |name: &str| {
            // Every request has one sentence. The decoder emits one token per call.
            // Keep source length and the growing decoder cache dynamic.
            let session = Session::builder()?
                .with_dimension_override("batch_size", 1)?
                .with_dimension_override("decoder_sequence_length", 1)?
                .with_optimization_level(ort::session::builder::GraphOptimizationLevel::Level3)?
                .commit_from_file(model.join(name));
            if std::env::args().nth(1).as_deref() == Some("--test") {
                eprintln!("{} {:?}", name, t.elapsed())
            }
            session
        };
        std::thread::scope(|scope| {
            let sp = scope.spawn(|| SentencePieceProcessor::open(model.join("source.spm")));
            let encoder = scope.spawn(|| session("encoder_model_quantized.onnx"));
            let first = scope.spawn(|| session("start.onnx"));
            let decoder = scope.spawn(|| session("step.onnx"));
            let ids: HashMap<String, i64> =
                serde_json::from_slice(&std::fs::read(model.join("vocab.json"))?)?;
            let mut pieces = vec![String::new(); 60716];
            for (k, i) in &ids {
                pieces[*i as usize] = k.clone()
            }
            let first = first.join().unwrap()?;
            let decoder = decoder.join().unwrap()?;
            let names = |s: &Session| s.outputs.iter().map(|o| o.name.clone()).collect::<Vec<_>>();
            let first_names = names(&first);
            let decoder_names = names(&decoder);
            let text_only = |names: &[String]| {
                let outputs = names
                    .iter()
                    .fold(OutputSelector::no_default(), |s, name| s.with(name));
                Ok::<_, ort::Error>(RunOptions::new()?.with_outputs(outputs))
            };
            Ok(Self {
                head: head::Head::load(model.join("head.bin"), &pieces)?,
                encoder: encoder.join().unwrap()?,
                first_text: text_only(&first_names[..25])?,
                decoder_text: text_only(&decoder_names[..13])?,
                first,
                decoder,
                first_names,
                decoder_names,
                sp: sp.join().unwrap()?,
                ids,
                pieces,
            })
        })
    }
    fn translate(&mut self, words: &[String]) -> Result<Vec<(String, usize)>> {
        let text = words.concat();
        ensure!(!text.is_empty() && text.len() <= 1400);
        let align = words.len() > 1;
        let mut tokens = vec![];
        let mut colors = vec![];
        let mut idx = 0;
        let mut offset = 0;
        for s in self.sp.encode(&text)? {
            if align {
                while idx + 1 < words.len() && offset >= words[idx].chars().count() {
                    offset -= words[idx].chars().count();
                    idx += 1
                }
                colors.push(idx);
                offset += s.trim_start_matches('▁').chars().count();
            }
            tokens.push(*self.ids.get(&s).unwrap_or(&1));
        }
        tokens.push(0);
        let n = tokens.len();
        ensure!(n <= 400);
        let mask = Tensor::from_array(([1, n], vec![1i64; n]))?;
        let token_tensor = Tensor::from_array(([1, n], tokens))?;
        let encoded = self.encoder.run(
            [
                SessionInputValue::from(token_tensor.view()),
                mask.view().into(),
            ]
            .as_slice(),
        )?;
        let hidden = &encoded[0];
        let mut cache: Vec<DynValue> = Vec::with_capacity(24);
        let mut id = 60715i64;
        let mut parts: Vec<(String, Vec<f32>)> = vec![];
        let mut last = -1;
        let mut repeats = 0;
        for step in 0..(n * 3 + 8).min(96) {
            let mut input: Vec<SessionInputValue> = Vec::with_capacity(if step == 0 { 3 } else { 26 });
            input.push(mask.view().into());
            input.push(Tensor::from_array(([1, 1], vec![id]))?.into());
            if step == 0 {
                input.push(hidden.view().into())
            } else {
                input.extend(cache.iter().map(|v| SessionInputValue::from(v.view())));
            }

            let mut out = match (step == 0, align) {
                (true, true) => self.first.run(input.as_slice())?,
                (false, true) => self.decoder.run(input.as_slice())?,
                (true, false) => self
                    .first
                    .run_with_options(input.as_slice(), &self.first_text)?,
                (false, false) => self
                    .decoder
                    .run_with_options(input.as_slice(), &self.decoder_text)?,
            };
            let (_, scores) = out[0].try_extract_raw_tensor::<f32>()?;
            id = self.head.best(scores);
            if id == 0 {
                break;
            }
            if id == last {
                repeats += 1
            } else {
                repeats = 0
            }
            last = id;
            if repeats > 2 {
                break;
            }
            let s = &self.pieces[id as usize];
            if parts.is_empty() || s.starts_with('▁') {
                parts.push((String::new(), if align { vec![0.; words.len()] } else { Vec::new() }))
            }
            let part = parts.last_mut().unwrap();
            part.0.push_str(s.trim_start_matches('▁'));
            if align && s.chars().any(char::is_alphabetic) {
                let start = if step == 0 { 25 } else { 13 };
                for layer in start..start + 4 {
                    let (_, v) = out[layer].try_extract_raw_tensor::<f32>()?;
                    for head in v.chunks_exact(n) {
                        for (k, &c) in colors.iter().enumerate() {
                            part.1[c] += head[k] * head[k]
                        }
                    }
                }
            }
            if step == 0 {
                for name in &self.first_names[1..25] {
                    cache.push(out.remove(name).unwrap());
                }
            } else {
                for (j, item) in cache.iter_mut().enumerate() {
                    if j % 4 >= 2 {
                        continue;
                    }
                    *item = out.remove(&self.decoder_names[j / 4 * 2 + j % 4 + 1]).unwrap();
                }
            }
        }
        Ok(parts
            .into_iter()
            .filter(|p| !p.0.is_empty())
            .map(|(s, v)| {
                let best = if align {
                    v.iter()
                        .enumerate()
                        .max_by(|a, b| a.1.total_cmp(b.1))
                        .unwrap()
                        .0
                } else {
                    0
                };
                (s, best)
            })
            .collect())
    }
}
fn main() -> Result<()> {
    let init = Instant::now();
    let mut t = Translator::new()?;
    if std::env::args().nth(1).as_deref() == Some("--test") {
        println!("init {:?}", init.elapsed());
        for line in [
            "あんた たち 何 し てる の？",
            "明日 は 学校 へ 行き ます 。",
            "私 は 日本 語 を 勉強 し て い ます 。",
            "普通 の 青年 の よう だ",
            "今日 は とても いい 天気 です ね 。",
        ] {
            let start = Instant::now();
            let parts = t.translate(
                &line
                    .split_whitespace()
                    .map(String::from)
                    .collect::<Vec<_>>(),
            )?;
            println!("{:?} {:?}", parts, start.elapsed());
        }
        return Ok(());
    }
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    loop {
        let mut len = [0u8; 4];
        if input.read_exact(&mut len).is_err() {
            break;
        }
        let size = u32::from_le_bytes(len) as usize;
        ensure!(size <= 16384);
        let mut bytes = vec![0; size];
        input.read_exact(&mut bytes)?;
        let msg: Value = serde_json::from_slice(&bytes)?;
        let words: Vec<String> = serde_json::from_value(msg["words"].clone())?;
        let start = Instant::now();
        let parts = t.translate(&words).unwrap_or_default();
        let response = serde_json::to_vec(
            &json!({"id":msg["id"],"parts":parts,"ms":start.elapsed().as_millis()}),
        )?;
        output.write_all(&(response.len() as u32).to_le_bytes())?;
        output.write_all(&response)?;
        output.flush()?;
    }
    Ok(())
}
