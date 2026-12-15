use crate::{audio, speech};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::*},
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    thread,
    time::Instant,
};

pub enum Event {
    Ready,
    Error(usize, String),
    Level(usize, f32),
    Caption(usize, String, bool, Option<String>, Timing),
    English(usize, String, String, Instant),
    Preview(usize, String, String, Instant),
    TranslationUnavailable(usize),
}
pub struct Timing {
    pub audio: Vec<f32>,
    pub due: Instant,
    pub queued: Instant,
    pub started: Instant,
    pub decoded: Instant,
}
type Job = (usize, Vec<f32>, bool, Instant, Instant);

fn casual_ending(line: &str) -> bool {
    [
        "だった",
        "だよ",
        "だね",
        "だろう",
        "だろ",
        "だぞ",
        "だな",
        "じゃない",
        "ないよ",
        "ないの",
        "いいよ",
        "しよう",
        "行こう",
        "帰ろう",
        "来て",
        "待って",
        "大丈夫",
        "どうしたの",
        "何があった",
    ]
    .iter()
    .any(|suffix| line.ends_with(suffix))
}

#[test]
fn preview_casual_endings_only_at_the_tail() {
    for line in ["外は静かだった", "もう帰ろう", "ここで待って"] {
        assert!(casual_ending(line));
    }
    for line in ["大丈夫かどうか", "待っている", "だったら", "明日は"] {
        assert!(!casual_ending(line));
    }
}

// A fragment like 今日の often changes its particle on the next decode.
// Keep the kanji and defer just that particle until the next draft.
fn opening_text(mut line: String, samples: usize, end: bool) -> String {
    if !end
        && samples <= 18 * 320
        && line.ends_with(['の', 'に'])
        && matches!(line.chars().rev().nth(1), Some('一'..='鿿'))
    {
        line.pop();
    }
    line
}

#[test]
fn defer_uncertain_particle_only_on_short_drafts() {
    assert_eq!(opening_text("今日の".into(), 5760, false), "今日");
    assert_eq!(opening_text("今日の".into(), 7040, false), "今日の");
    assert_eq!(opening_text("今日の".into(), 5760, true), "今日の");
    assert_eq!(opening_text("ここに".into(), 5760, false), "ここに");
}
pub struct Live {
    active: Arc<AtomicUsize>,
    generation: usize,
    english: Arc<AtomicBool>,
    jobs: Sender<Job>,
    send: Sender<Event>,
    pub events: Receiver<Event>,
}
impl Live {
    pub fn replay_sender(&self, id: usize) -> impl FnOnce(&[f32], Instant) + Send {
        self.active.store(id, Relaxed);
        let jobs = self.jobs.clone();
        move |samples, start| {
            let mut phrases = audio::Phrases::listening();
            for (i, block) in samples
                .chunks_exact(320)
                .chain(std::iter::repeat_n(&[0.; 320][..], 10))
                .enumerate()
            {
                let due = start + std::time::Duration::from_millis((i as u64 + 1) * 20);
                thread::sleep(due.saturating_duration_since(Instant::now()));
                if let Some((input, end)) = phrases.feed(block) {
                    let _ = jobs.send((id, input, end, due, Instant::now()));
                }
            }
        }
    }
    fn channels() -> (Self, Receiver<Job>) {
        let (send, events) = channel();
        let (jobs, rx) = channel::<Job>();
        let active = Arc::new(AtomicUsize::new(0));
        let english = Arc::new(AtomicBool::new(true));
        let state = Self {
            active,
            generation: 0,
            english,
            jobs,
            send,
            events,
        };
        (state, rx)
    }
    // Study-only sessions need neither a speech model nor a translator process.
    pub fn idle() -> Self {
        Self::channels().0
    }
    pub fn new(path: PathBuf, bar: usize) -> Self {
        let (state, rx) = Self::channels();
        let active = state.active.clone();
        let english = state.english.clone();
        let send = state.send.clone();
        thread::spawn(move || {
            let wake = || unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_NULL};
                PostMessageW(bar as _, WM_NULL, 0, 0);
            };
            let (translate, requests) =
                std::sync::mpsc::sync_channel::<(usize, String, bool, Instant)>(6);
            let dir = path.clone();
            let results = send.clone();
            let session = active.clone();
            let enabled = english.clone();
            thread::spawn(move || {
                let mut worker = crate::translate::Translator::open(&dir).ok();
                let mut prepared = VecDeque::<(usize, String, String)>::new();
                for (seq, (id, line, final_line, due)) in requests.into_iter().enumerate() {
                    if !enabled.load(Relaxed) || session.load(Relaxed) != id {
                        continue;
                    }
                    if worker.is_none() {
                        worker = crate::translate::Translator::open(&dir).ok()
                    }
                    if let Some(t) = worker.as_mut() {
                        let cached = prepared.iter().find(|(n, jp, _)| *n == id && jp == &line);
                        let result = match cached {
                            Some((_, _, en)) => Ok(en.clone()),
                            None => t.line(seq, &line),
                        };
                        if let Ok(en) = &result {
                            if cached.is_none() && !en.is_empty() {
                                prepared.push_front((id, line.clone(), en.clone()));
                                prepared.truncate(64);
                            }
                        }
                        match result {
                            Ok(en) if !final_line && !en.is_empty() => {
                                let _ = results.send(Event::Preview(id, line, en, due));
                                if bar != 0 {
                                    unsafe {
                                        windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                                            bar as _, 0, 0, 0,
                                        );
                                    }
                                }
                            }
                            Ok(en) if !en.is_empty() => {
                                let _ = results.send(Event::English(id, line, en, due));
                                unsafe {
                                    windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                                        bar as _, 0, 0, 0,
                                    );
                                }
                            }
                            Err(_) => {
                                worker = None;
                                let _ = results.send(Event::TranslationUnavailable(id));
                            }
                            _ => {}
                        }
                    } else {
                        let _ = results.send(Event::TranslationUnavailable(id));
                    }
                }
            });
            let mut m = match speech::Model::open(&path).and_then(|mut m| {
                m.decode(&[0.; 16000], false)?;
                Ok(m)
            }) {
                Ok(m) => m,
                Err(e) => {
                    let _ = send.send(Event::Error(0, e.to_string()));
                    wake();
                    return;
                }
            };
            let reader = crate::reading::Reader::open(&path).ok();
            let _ = send.send(Event::Ready);
            wake();
            let mut draft = speech::Draft::default();
            let mut pending = VecDeque::<Job>::new();
            loop {
                if pending.is_empty() {
                    let Ok(job) = rx.recv() else { return };
                    pending.push_back(job);
                }
                // Replace superseded drafts and keep finals ahead of translation.
                for job in rx.try_iter() {
                    if pending.back().is_some_and(|j| !j.2) {
                        pending.pop_back();
                    }
                    if pending.len() == 3 {
                        pending.pop_front();
                    }
                    pending.push_back(job);
                }
                let (id, x, end, due, queued) = pending.pop_front().unwrap();
                if active.load(Relaxed) != id {
                    continue;
                }
                let started = Instant::now();
                match draft.recognize(&mut m, &x, end) {
                    Ok(line) => {
                        let mut timing = Timing {
                            audio: Vec::new(),
                            due,
                            queued,
                            started,
                            decoded: Instant::now(),
                        };
                        let line = opening_text(line, x.len(), end);
                        if active.load(Relaxed) != id {
                            continue;
                        }
                        // Preview likely endings while recognition checks for more speech.
                        let likely_end = (x.ends_with(&[0.; 640])
                            && matches!(
                                line.as_str(),
                                "今日は" | "明日は" | "昨日は" | "今夜は" | "今朝は" | "今年は"
                            ))
                            || (x.len() >= 11200
                                && (line.ends_with("です")
                                    || line.ends_with("ます")
                                    || casual_ending(&line)))
                            || [
                                "ですね",
                                "でした",
                                "ません",
                                "ください",
                                "ますか",
                                "ですか",
                                "してるの",
                                "ましょう",
                                "ました",
                                "。",
                                "？",
                                "！",
                                "?",
                                "!",
                            ]
                            .iter()
                            .any(|suffix| line.ends_with(suffix));
                        let english_on = english.load(Relaxed);
                        let immediate =
                            if english_on && (end || likely_end || x.ends_with(&[0.; 640])) {
                                reader
                                    .as_ref()
                                    .and_then(|r| crate::translate::immediate(r, &line))
                            } else {
                                None
                            };
                        let request = (!line.is_empty()
                            && english_on
                            && immediate.is_none()
                            && (end || likely_end))
                            .then(|| line.clone());
                        if end || !line.is_empty() {
                            if end {
                                timing.audio = x;
                            }
                            let _ = send.send(Event::Caption(id, line, end, immediate, timing));
                            wake();
                        }
                        if let Some(text) = request {
                            let _ = translate.try_send((id, text, end, due));
                        }
                    }
                    Err(e) => {
                        let _ = send.send(Event::Error(id, e.to_string()));
                    }
                }
            }
        });
        state
    }
    pub fn id(&self) -> usize {
        self.active.load(Relaxed)
    }
    pub fn translate(&self) -> bool {
        self.english.load(Relaxed)
    }
    pub fn flip(&self) {
        self.english.fetch_xor(true, Relaxed);
    }
    pub fn stop(&self) {
        self.active.store(0, Relaxed);
    }
    pub fn start(&mut self) {
        self.generation += 1;
        let id = self.generation;
        let active = self.active.clone();
        active.store(id, Relaxed);
        let jobs = self.jobs.clone();
        let tx = self.send.clone();
        thread::spawn(move || {
            let mut phrases = audio::Phrases::listening();
            let mut tick = Instant::now();
            let result = audio::capture(id, active, |samples| {
                let due = Instant::now();
                if tick.elapsed().as_millis() > 80 {
                    let peak = samples.iter().fold(0f32, |a, b| a.max(b.abs()));
                    let _ = tx.send(Event::Level(id, (peak * 5.).min(1.)));
                    tick = Instant::now();
                }
                if let Some((x, end)) = phrases.feed(samples) {
                    let _ = jobs.send((id, x, end, due, Instant::now()));
                }
            });
            if let Err(e) = result {
                let _ = tx.send(Event::Error(id, e.to_string()));
            }
        });
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.stop();
    }
}
