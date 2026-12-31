use crate::{audio, speech};
use std::{
    collections::VecDeque,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering::*},
        mpsc::{channel, Receiver, Sender},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub enum Event {
    Ready,
    Error(usize, String),
    Level(usize, f32),
    Caption(usize, String, bool, Option<String>, Timing),
    English(usize, String, String, Instant),
    Preview(usize, String, String, Instant),
    TranslationUnavailable(usize),
    TranslationDropped(usize, Instant),
    Skipped(usize, usize),
}
pub struct Timing {
    pub audio: Vec<f32>,
    pub due: Instant,
    pub queued: Instant,
    pub started: Instant,
    pub decoded: Instant,
    /// Predicted rest of a draft, drawn dimmed until it is heard.
    pub ghost: String,
}
/// A subtitle file shared by the recognizer and the overlay.
pub struct Subtitles {
    clock: Instant,
    lines: Mutex<Option<crate::cues::Lookahead>>,
}
impl Default for Subtitles {
    fn default() -> Self {
        Self {
            clock: Instant::now(),
            lines: Mutex::default(),
        }
    }
}
impl Subtitles {
    fn ms(&self, at: Instant) -> i64 {
        at.saturating_duration_since(self.clock).as_millis() as i64
    }
    fn with<T>(&self, f: impl FnOnce(&mut crate::cues::Lookahead) -> Option<T>) -> Option<T> {
        self.lines.lock().unwrap().as_mut().and_then(f)
    }
}
// Continuous digital silence this long means the player is probably paused.
const PAUSED_BLOCKS: usize = 40;
struct Job {
    id: usize,
    epoch: usize,
    audio: Vec<f32>,
    end: bool,
    due: Instant,
    queued: Instant,
    cancel_gen: usize,
}

// A trailing draft can be replaced. It must never take a confirmed
// utterance's slot, even on a slow CPU. Limit queued confirmations to
// about 3.5 MB of 4.5-second audio and report sustained overload.
const MAX_FINALS: usize = 12;
#[derive(Default)]
struct Pending {
    jobs: VecDeque<Job>,
    session: (usize, usize),
    skipped: usize,
}
impl Pending {
    fn push(&mut self, active: usize, epoch: usize, confirmed_only: bool, job: Job) {
        if (active, epoch) != self.session {
            self.jobs.clear();
            self.skipped = 0;
            self.session = (active, epoch);
        }
        if active == 0 || job.id != active || job.epoch != epoch {
            return;
        }
        if confirmed_only && !job.end {
            if self.jobs.back().is_some_and(|j| !j.end) {
                self.jobs.pop_back();
            }
            return;
        }
        if self.jobs.back().is_some_and(|j| !j.end) {
            self.jobs.pop_back();
        }
        if job.end && self.jobs.len() == MAX_FINALS {
            self.jobs.pop_front();
            self.skipped += 1;
        }
        self.jobs.push_back(job);
    }
    fn has_final(&self) -> bool {
        self.jobs.iter().any(|j| j.end)
    }
}

#[derive(Default)]
struct DraftPacer {
    ewma_ms: f64,
    last_draft: Option<Instant>,
}
impl DraftPacer {
    fn record(&mut self, elapsed: Duration) {
        let ms = elapsed.as_secs_f64() * 1000.;
        self.ewma_ms = if self.ewma_ms == 0. {
            ms
        } else {
            self.ewma_ms * 0.65 + ms * 0.35
        };
    }
    fn note_draft_done(&mut self, done: Instant) {
        self.last_draft = Some(done);
    }
    fn allow_ordinary(&mut self, samples: usize, now: Instant) -> bool {
        if self.ewma_ms > 400. {
            if samples >= 180 * 320 {
                return false;
            }
            if let Some(prev) = self.last_draft {
                let min_gap = Duration::from_secs_f64((self.ewma_ms * 1.25) / 1000.);
                if now.saturating_duration_since(prev) < min_gap {
                    return false;
                }
            }
        }
        self.last_draft = Some(now);
        true
    }
}

pub(crate) const MAX_TRANSLATE_FINALS: usize = 24;
struct TranslationJob {
    id: usize,
    epoch: usize,
    line: String,
    end: bool,
    speculative: bool,
    due: Instant,
}
#[derive(Default)]
struct TranslateState {
    session: (usize, usize),
    finals: VecDeque<(usize, usize, String, Instant)>,
    preview: Option<(usize, usize, String, bool, Instant)>,
    closed: bool,
}
#[derive(Default)]
struct TranslateQueue {
    state: Mutex<TranslateState>,
    wake: Condvar,
}
impl TranslateQueue {
    fn push(&self, job: TranslationJob, confirmed_only: bool) -> Option<(usize, Instant)> {
        let mut q = self.state.lock().unwrap();
        if q.closed {
            return job.end.then_some((job.id, job.due));
        }
        let key = (job.id, job.epoch);
        if q.session != key {
            q.finals.clear();
            q.preview = None;
            q.session = key;
        }
        let mut dropped = None;
        if job.end {
            q.preview = None;
            if q.finals.len() >= MAX_TRANSLATE_FINALS {
                if let Some((id, _, _, due)) = q.finals.pop_front() {
                    dropped = Some((id, due));
                }
            }
            q.finals.push_back((job.id, job.epoch, job.line, job.due));
        } else if !confirmed_only && q.finals.is_empty() {
            q.preview = Some((job.id, job.epoch, job.line, job.speculative, job.due));
        }
        self.wake.notify_one();
        dropped
    }
    fn clear(&self) {
        let mut q = self.state.lock().unwrap();
        q.session = (0, 0);
        q.finals.clear();
        q.preview = None;
    }
    fn clear_preview(&self) {
        self.state.lock().unwrap().preview = None;
    }
    fn pop(&self) -> Option<TranslationJob> {
        let mut q = self.state.lock().unwrap();
        loop {
            if let Some((id, epoch, line, due)) = q.finals.pop_front() {
                return Some(TranslationJob {
                    id,
                    epoch,
                    line,
                    end: true,
                    speculative: false,
                    due,
                });
            }
            if let Some((id, epoch, line, speculative, due)) = q.preview.take() {
                return Some(TranslationJob {
                    id,
                    epoch,
                    line,
                    end: false,
                    speculative,
                    due,
                });
            }
            if q.closed {
                return None;
            }
            q = self.wake.wait(q).unwrap();
        }
    }
    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.wake.notify_all();
    }
}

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

// Early ordinary drafts can fire while most of the buffer is quiet lead-in noise,
// leaving only 40-60 ms of real speech where Whisper emits isolated kana or bursts.
const MIN_ORDINARY_VOICED_MS: usize = 120;
const SHORT_KANA_VOICED_MS: usize = 240;
const SHORT_BURST_VOICED_MS: usize = 360;
const MIN_MS_PER_CHAR_EARLY: usize = 35;

fn voiced_duration_ms(samples: &[f32]) -> usize {
    let mut energies = [0f32; 256];
    let mut count = 0usize;
    let mut max_sq = 0f32;
    for block in samples.chunks_exact(320) {
        let mean_sq = block.iter().map(|v| v * v).sum::<f32>() * (1.0 / 320.0);
        if mean_sq > max_sq {
            max_sq = mean_sq;
        }
        if count < energies.len() {
            energies[count] = mean_sq;
            count += 1;
        }
    }
    if max_sq == 0. {
        return 0;
    }
    let threshold_sq = (max_sq * 0.01).min(0.0025);
    let voiced_blocks = if count <= energies.len() && samples.len() / 320 == count {
        energies[..count]
            .iter()
            .filter(|&&e| e >= threshold_sq)
            .count()
    } else {
        samples
            .chunks_exact(320)
            .filter(|b| b.iter().map(|v| v * v).sum::<f32>() * (1.0 / 320.0) >= threshold_sq)
            .count()
    };
    voiced_blocks * 20
}

fn is_isolated_kana(line: &str) -> bool {
    let mut chars = line.chars().filter(|c| !c.is_whitespace());
    match (chars.next(), chars.next()) {
        (Some(c), None) => matches!(c, '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}'),
        _ => false,
    }
}

fn is_ascii_only(line: &str) -> bool {
    let mut has_non_ws = false;
    for c in line.chars().filter(|c| !c.is_whitespace()) {
        has_non_ws = true;
        if !c.is_ascii() {
            return false;
        }
    }
    has_non_ws
}

#[derive(Default)]
struct EarlyDraftGuard {
    held: Option<String>,
}
impl EarlyDraftGuard {
    fn reset(&mut self) {
        self.held = None;
    }
    fn is_high_risk(line: &str, voiced_ms: usize) -> bool {
        if voiced_ms <= SHORT_KANA_VOICED_MS && (is_isolated_kana(line) || is_ascii_only(line)) {
            return true;
        }
        if voiced_ms <= SHORT_BURST_VOICED_MS {
            let chars = line.chars().filter(|c| !c.is_whitespace()).count();
            if chars >= 4 && chars * MIN_MS_PER_CHAR_EARLY > voiced_ms {
                return true;
            }
        }
        false
    }
    fn accept(&mut self, line: &str, voiced_ms: usize, end: bool, tentative: bool) -> bool {
        if end || tentative {
            self.held = None;
            return true;
        }
        if line.is_empty() {
            return false;
        }
        if !Self::is_high_risk(line, voiced_ms) {
            self.held = None;
            return true;
        }
        if self
            .held
            .as_deref()
            .is_some_and(|prev| line == prev || line.starts_with(prev))
        {
            self.held = None;
            return true;
        }
        self.held = Some(line.to_owned());
        false
    }
}
// All workers publish through the same auto-reset event. Signal *after*
// enqueueing: the UI can drain the whole batch even if signals coalesce.
#[derive(Clone)]
struct EventSender {
    tx: Sender<Event>,
    ready: Option<Arc<OwnedHandle>>,
}
impl EventSender {
    fn send(&self, event: Event) -> Result<(), std::sync::mpsc::SendError<Event>> {
        self.tx.send(event)?;
        if let Some(handle) = &self.ready {
            unsafe {
                let _ = windows::Win32::System::Threading::SetEvent(
                    windows::Win32::Foundation::HANDLE(handle.as_raw_handle()),
                );
            }
        }
        Ok(())
    }
}
const FAST_DECODE_MS: f64 = 150.;

struct FeedTracker {
    id: usize,
    epoch: usize,
    active: Arc<AtomicUsize>,
    session_epoch: Arc<AtomicUsize>,
    jobs: Sender<Job>,
    cancel_draft: Arc<AtomicUsize>,
    cancel_tentative: Arc<AtomicUsize>,
    fast_decode: Arc<AtomicBool>,
    last_tentative: Option<Vec<f32>>,
    had_tentative: bool,
}
impl FeedTracker {
    fn is_active(&self) -> bool {
        self.active.load(Acquire) == self.id && self.session_epoch.load(Acquire) == self.epoch
    }
    fn submit(&mut self, audio: Vec<f32>, end: bool, due: Instant) -> bool {
        if !self.is_active() {
            return false;
        }
        let tentative = !end && speech::is_tentative(&audio);
        let fast = self.fast_decode.load(Acquire);
        let cancel_tent = if end {
            let matched = self.last_tentative.take().is_some_and(|t| t == audio);
            self.had_tentative = false;
            !matched
        } else if tentative {
            let superseded = fast && self.had_tentative;
            self.had_tentative = true;
            self.last_tentative = Some(audio.clone());
            superseded
        } else {
            self.last_tentative = None;
            false
        };
        let cancel_gen = if end {
            self.cancel_draft.fetch_add(1, AcqRel);
            if cancel_tent {
                self.cancel_tentative.fetch_add(1, AcqRel);
            }
            0
        } else if tentative {
            if fast {
                self.cancel_draft.fetch_add(1, AcqRel);
            }
            if cancel_tent {
                self.cancel_tentative.fetch_add(1, AcqRel).wrapping_add(1)
            } else {
                self.cancel_tentative.load(Acquire)
            }
        } else {
            self.cancel_draft.load(Acquire)
        };
        self.jobs
            .send(Job {
                id: self.id,
                epoch: self.epoch,
                audio,
                end,
                due,
                queued: Instant::now(),
                cancel_gen,
            })
            .is_ok()
    }
}

fn run_translator<F>(
    requests: Arc<TranslateQueue>,
    results: EventSender,
    session: Arc<AtomicUsize>,
    session_epoch: Arc<AtomicUsize>,
    enabled: Arc<AtomicBool>,
    confirmed_only: Arc<AtomicBool>,
    mut translate_line: F,
) where
    F: FnMut(usize, &str) -> Option<anyhow::Result<String>>,
{
    let mut prepared = std::collections::HashMap::<String, String>::with_capacity(256);
    let mut prepared_order = VecDeque::<String>::with_capacity(256);
    let mut prepared_epoch = 0usize;
    let mut seq = 0usize;
    while let Some(job) = requests.pop() {
        let TranslationJob {
            id,
            epoch,
            line,
            end: final_line,
            speculative,
            due,
        } = job;
        if !enabled.load(Acquire)
            || session.load(Acquire) != id
            || session_epoch.load(Acquire) != epoch
            || (!final_line && confirmed_only.load(Acquire))
        {
            if final_line && session.load(Acquire) == id && session_epoch.load(Acquire) == epoch {
                let _ = results.send(Event::TranslationDropped(id, due));
            }
            continue;
        }
        if prepared_epoch != epoch {
            prepared.clear();
            prepared_order.clear();
            prepared_epoch = epoch;
        }
        let cached = prepared.get(&line).cloned();
        let result = match &cached {
            Some(en) => Some(Ok(en.clone())),
            None => {
                let out = translate_line(seq, &line);
                if out.is_some() {
                    seq = seq.wrapping_add(1);
                }
                out
            }
        };
        if let Some(Ok(en)) = &result {
            if cached.is_none() && !en.is_empty() {
                if prepared.len() >= 256 {
                    if let Some(old) = prepared_order.pop_front() {
                        prepared.remove(&old);
                    }
                }
                prepared_order.push_back(line.clone());
                prepared.insert(line.clone(), en.clone());
            }
        }
        if speculative {
            // Speculative jobs warm the translation cache before the speaker finishes.
            continue;
        }
        if !enabled.load(Acquire)
            || session.load(Acquire) != id
            || session_epoch.load(Acquire) != epoch
            || (!final_line && confirmed_only.load(Acquire))
        {
            if final_line && session.load(Acquire) == id && session_epoch.load(Acquire) == epoch {
                let _ = results.send(Event::TranslationDropped(id, due));
            }
            continue;
        }
        match result {
            Some(Ok(en)) if !final_line && !en.is_empty() => {
                let _ = results.send(Event::Preview(id, line, en, due));
            }
            Some(Ok(en)) if !en.is_empty() => {
                let _ = results.send(Event::English(id, line, en, due));
            }
            Some(Ok(_)) if final_line => {
                let _ = results.send(Event::TranslationDropped(id, due));
            }
            Some(Err(_)) | None => {
                let _ = results.send(Event::TranslationUnavailable(id));
            }
            _ => {}
        }
    }
}

fn drain_pending<I: IntoIterator<Item = Job>>(
    jobs: I,
    pending: &mut Pending,
    active: &AtomicUsize,
    session_epoch: &AtomicUsize,
    confirmed_only: &AtomicBool,
) {
    for job in jobs {
        pending.push(
            active.load(Acquire),
            session_epoch.load(Acquire),
            confirmed_only.load(Acquire),
            job,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn run_recognizer<F>(
    rx: Receiver<Job>,
    translate: Arc<TranslateQueue>,
    send: EventSender,
    active: Arc<AtomicUsize>,
    session_epoch: Arc<AtomicUsize>,
    english: Arc<AtomicBool>,
    confirmed_only: Arc<AtomicBool>,
    cancel_draft: Arc<AtomicUsize>,
    cancel_tentative: Arc<AtomicUsize>,
    fast_decode: Arc<AtomicBool>,
    reader: Option<crate::reading::Reader>,
    subtitles: Arc<Subtitles>,
    mut decode: F,
) where
    F: FnMut(&[f32], i32, Option<(&AtomicUsize, usize)>) -> anyhow::Result<Option<String>>,
{
    let mut draft = speech::Draft::default();
    let mut draft_epoch = 0;
    let mut pending = Pending::default();
    let mut pacer = DraftPacer::default();
    let mut guard = EarlyDraftGuard::default();
    let mut predictor = crate::predict::Predictor::default();
    loop {
        if pending.jobs.is_empty() {
            let Ok(job) = rx.recv() else {
                translate.close();
                return;
            };
            pending.push(
                active.load(Acquire),
                session_epoch.load(Acquire),
                confirmed_only.load(Acquire),
                job,
            );
        }
        drain_pending(
            rx.try_iter(),
            &mut pending,
            &active,
            &session_epoch,
            &confirmed_only,
        );
        let Some(Job {
            id,
            epoch,
            audio: x,
            end,
            due,
            queued,
            cancel_gen,
        }) = pending.jobs.pop_front()
        else {
            continue;
        };
        if active.load(Acquire) != id || session_epoch.load(Acquire) != epoch {
            pending = Pending::default();
            continue;
        }
        if pending.skipped != 0 {
            let _ = send.send(Event::Skipped(id, std::mem::take(&mut pending.skipped)));
        }
        if draft_epoch != epoch {
            draft = speech::Draft::default();
            draft_epoch = epoch;
            pacer.last_draft = None;
            guard.reset();
            predictor.clear();
        }
        let tentative = !end && speech::is_tentative(&x);
        let voiced_ms = if !end && !tentative {
            voiced_duration_ms(&x)
        } else {
            0
        };
        let cancel = if end {
            None
        } else if tentative {
            Some((cancel_tentative.as_ref(), cancel_gen))
        } else {
            Some((cancel_draft.as_ref(), cancel_gen))
        };
        if !end {
            if confirmed_only.load(Acquire)
                || pending.has_final()
                || cancel.is_some_and(|(gen, expected)| gen.load(Acquire) != expected)
            {
                continue;
            }
            if !tentative
                && (voiced_ms < MIN_ORDINARY_VOICED_MS
                    || !pacer.allow_ordinary(x.len(), Instant::now()))
            {
                continue;
            }
        }
        let started = Instant::now();
        match draft.recognize_with(&x, end, cancel, &mut decode) {
            Ok(None) => continue,
            Ok(Some(rec)) => {
                let decoded = Instant::now();
                if !rec.reused {
                    pacer.record(decoded.saturating_duration_since(started));
                    fast_decode.store(pacer.ewma_ms <= FAST_DECODE_MS, Release);
                    if !end {
                        pacer.note_draft_done(decoded);
                    }
                }
                let mut timing = Timing {
                    audio: Vec::new(),
                    due,
                    queued,
                    started,
                    decoded,
                    ghost: String::new(),
                };
                let mut line = opening_text(rec.text, x.len(), end);
                if active.load(Acquire) != id
                    || session_epoch.load(Acquire) != epoch
                    || (!end && confirmed_only.load(Acquire))
                {
                    continue;
                }
                if !guard.accept(&line, voiced_ms, end, tentative) {
                    continue;
                }
                let start = subtitles.ms(due) - (x.len() / 16) as i64 + LEAD_IN_MS;
                let mut predicted = None;
                if line.is_empty() {
                } else if end {
                    if let Some(text) = subtitles.with(|s| s.confirm(&line, start)) {
                        line = text;
                    }
                    predictor.observe(&line);
                } else if let Some((said, rest)) = subtitles.with(|s| s.complete(&line, start)) {
                    predicted = Some(format!("{said}{rest}"));
                    line = said;
                    timing.ghost = rest;
                } else if let Some(full) = predictor.predict_completion(&line) {
                    timing.ghost = full[line.len()..].to_owned();
                    predicted = Some(full);
                }
                // Preview likely endings while recognition checks for more speech.
                let likely_end = (x.len() >= 11200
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
                let english_on = english.load(Acquire);
                let immediate = if english_on && (end || likely_end) {
                    reader
                        .as_ref()
                        .and_then(|r| crate::translate::immediate(r, &line))
                } else {
                    None
                };
                let request = if !line.is_empty()
                    && english_on
                    && immediate.is_none()
                    && (end || (likely_end && !pending.has_final()))
                {
                    Some((line.clone(), false))
                } else {
                    predicted
                        .filter(|_| english_on && !likely_end && !pending.has_final())
                        .map(|p| (p, true))
                };
                if end || !line.is_empty() {
                    if end {
                        timing.audio = x;
                    }
                    let _ = send.send(Event::Caption(id, line, end, immediate, timing));
                }
                if let Some((text, speculative)) = request {
                    if let Some((dropped_id, dropped_due)) = translate.push(
                        TranslationJob {
                            id,
                            epoch,
                            line: text,
                            end,
                            speculative,
                            due,
                        },
                        confirmed_only.load(Acquire),
                    ) {
                        let _ = send.send(Event::TranslationDropped(dropped_id, dropped_due));
                    }
                }
            }
            Err(e) => {
                if active.load(Acquire) == id && session_epoch.load(Acquire) == epoch {
                    let _ = send.send(Event::Error(id, e.to_string()));
                }
            }
        }
    }
}

// Each phrase keeps about 100 ms of sound from before the first word.
const LEAD_IN_MS: i64 = 100;

fn monotonic_due(last: &mut Option<Instant>, now: Instant) -> Instant {
    let due = match *last {
        Some(prev) if now <= prev => prev + Duration::from_micros(1),
        _ => now,
    };
    *last = Some(due);
    due
}

pub struct Live {
    active: Arc<AtomicUsize>,
    session_epoch: Arc<AtomicUsize>,
    generation: usize,
    english: Arc<AtomicBool>,
    confirmed_only: Arc<AtomicBool>,
    cancel_draft: Arc<AtomicUsize>,
    cancel_tentative: Arc<AtomicUsize>,
    fast_decode: Arc<AtomicBool>,
    translate: Arc<TranslateQueue>,
    jobs: Sender<Job>,
    send: EventSender,
    subtitles: Arc<Subtitles>,
    pub events: Receiver<Event>,
}
impl Live {
    fn activate(&self, id: usize) -> usize {
        let epoch = self.session_epoch.fetch_add(1, AcqRel) + 1;
        self.active.store(id, Release);
        self.translate.clear();
        self.cancel_draft.fetch_add(1, Release);
        self.cancel_tentative.fetch_add(1, Release);
        self.subtitles.with(|s| {
            s.reset();
            None::<()>
        });
        epoch
    }
    fn tracker(&self, id: usize, epoch: usize) -> FeedTracker {
        FeedTracker {
            id,
            epoch,
            active: self.active.clone(),
            session_epoch: self.session_epoch.clone(),
            jobs: self.jobs.clone(),
            cancel_draft: self.cancel_draft.clone(),
            cancel_tentative: self.cancel_tentative.clone(),
            fast_decode: self.fast_decode.clone(),
            last_tentative: None,
            had_tentative: false,
        }
    }
    pub fn replay_sender(&self, id: usize) -> impl FnOnce(&[f32], Instant) + Send {
        let epoch = self.activate(id);
        let mut tracker = self.tracker(id, epoch);
        move |samples, start| {
            let mut phrases = audio::Phrases::listening();
            for (i, block) in samples
                .chunks_exact(320)
                .chain(std::iter::repeat_n(&[0.; 320][..], 10))
                .enumerate()
            {
                if !tracker.is_active() {
                    break;
                }
                let due = start + std::time::Duration::from_millis((i as u64 + 1) * 20);
                thread::sleep(due.saturating_duration_since(Instant::now()));
                if let Some((input, end)) = phrases.feed(block) {
                    if !tracker.submit(input, end, due) {
                        break;
                    }
                }
            }
        }
    }
    fn channels() -> (Self, Receiver<Job>) {
        let (tx, events) = channel();
        let ready = unsafe {
            windows::Win32::System::Threading::CreateEventW(None, false, false, None)
                .ok()
                .map(|h| Arc::new(OwnedHandle::from_raw_handle(h.0)))
        };
        let send = EventSender { tx, ready };
        let (jobs, rx) = channel::<Job>();
        let state = Self {
            active: Arc::new(AtomicUsize::new(0)),
            session_epoch: Arc::new(AtomicUsize::new(0)),
            generation: 0,
            english: Arc::new(AtomicBool::new(true)),
            confirmed_only: Arc::new(AtomicBool::new(false)),
            cancel_draft: Arc::new(AtomicUsize::new(0)),
            cancel_tentative: Arc::new(AtomicUsize::new(0)),
            fast_decode: Arc::new(AtomicBool::new(true)),
            translate: Arc::new(TranslateQueue::default()),
            jobs,
            send,
            subtitles: Arc::default(),
            events,
        };
        (state, rx)
    }
    // Study-only sessions need neither a speech model nor a translator process.
    pub fn idle() -> Self {
        Self::channels().0
    }
    pub fn new(path: PathBuf) -> Self {
        let (state, rx) = Self::channels();
        let active = state.active.clone();
        let session_epoch = state.session_epoch.clone();
        let english = state.english.clone();
        let confirmed_only = state.confirmed_only.clone();
        let cancel_draft = state.cancel_draft.clone();
        let cancel_tentative = state.cancel_tentative.clone();
        let fast_decode = state.fast_decode.clone();
        let translate = state.translate.clone();
        let subtitles = state.subtitles.clone();
        let send = state.send.clone();
        thread::spawn(move || {
            let requests = translate.clone();
            let dir = path.clone();
            let results = send.clone();
            let session = active.clone();
            let t_epoch = session_epoch.clone();
            let enabled = english.clone();
            let t_confirmed = confirmed_only.clone();
            thread::spawn(move || {
                let mut worker = crate::translate::Translator::open(&dir).ok();
                run_translator(
                    requests,
                    results,
                    session,
                    t_epoch,
                    enabled,
                    t_confirmed,
                    move |seq, line| {
                        if worker.is_none() {
                            worker = crate::translate::Translator::open(&dir).ok();
                        }
                        let res = worker.as_mut()?.line(seq, line);
                        if res.is_err() {
                            worker = None;
                        }
                        Some(res)
                    },
                );
            });
            let mut m = match speech::Model::open(&path) {
                Ok(m) => m,
                Err(e) => {
                    translate.close();
                    let _ = send.send(Event::Error(0, e.to_string()));
                    return;
                }
            };
            fast_decode.store(m.is_fast(), Release);
            let reader = crate::reading::Reader::open(&path).ok();
            let _ = send.send(Event::Ready);
            run_recognizer(
                rx,
                translate,
                send,
                active,
                session_epoch,
                english,
                confirmed_only,
                cancel_draft,
                cancel_tentative,
                fast_decode,
                reader,
                subtitles,
                |samples, limit, cancel| {
                    let is_final = cancel.is_none();
                    let res = m.decode_pass(samples, limit, is_final, cancel);
                    if is_final {
                        if let Ok(Some(ref text)) = res {
                            if !text.is_empty() {
                                m.set_context(text);
                            }
                        }
                    }
                    res
                },
            );
        });
        state
    }
    #[cfg(test)]
    fn simulated<D, T>(decode: D, translate_line: T) -> Self
    where
        D: FnMut(&[f32], i32, Option<(&AtomicUsize, usize)>) -> anyhow::Result<Option<String>>
            + Send
            + 'static,
        T: FnMut(usize, &str) -> Option<anyhow::Result<String>> + Send + 'static,
    {
        let (state, rx) = Self::channels();
        let active = state.active.clone();
        let session_epoch = state.session_epoch.clone();
        let english = state.english.clone();
        let confirmed_only = state.confirmed_only.clone();
        let cancel_draft = state.cancel_draft.clone();
        let cancel_tentative = state.cancel_tentative.clone();
        let fast_decode = state.fast_decode.clone();
        let translate = state.translate.clone();
        let subtitles = state.subtitles.clone();
        let send = state.send.clone();
        {
            let requests = translate.clone();
            let results = send.clone();
            let session = active.clone();
            let t_epoch = session_epoch.clone();
            let enabled = english.clone();
            let t_confirmed = confirmed_only.clone();
            thread::spawn(move || {
                run_translator(
                    requests,
                    results,
                    session,
                    t_epoch,
                    enabled,
                    t_confirmed,
                    translate_line,
                );
            });
        }
        thread::spawn(move || {
            let _ = send.send(Event::Ready);
            run_recognizer(
                rx,
                translate,
                send,
                active,
                session_epoch,
                english,
                confirmed_only,
                cancel_draft,
                cancel_tentative,
                fast_decode,
                None,
                subtitles,
                decode,
            );
        });
        state
    }
    pub fn set_subtitles(&self, lines: Option<crate::cues::Lookahead>) {
        *self.subtitles.lines.lock().unwrap() = lines;
    }
    pub fn take_subtitles(&self) -> Option<crate::cues::Lookahead> {
        self.subtitles.lines.lock().unwrap().take()
    }
    pub fn synced(&self) -> bool {
        self.subtitles.with(|s| Some(s.synced())).unwrap_or(false)
    }
    /// The line about to be spoken, when a subtitle file is in step.
    pub fn upcoming(&self) -> Option<String> {
        let now = self.subtitles.ms(Instant::now());
        self.subtitles.with(|s| s.upcoming(now).map(str::to_owned))
    }
    pub fn id(&self) -> usize {
        self.active.load(Acquire)
    }
    pub fn translate(&self) -> bool {
        self.english.load(Acquire)
    }
    pub fn flip(&self) {
        self.english.fetch_xor(true, AcqRel);
    }
    pub fn set_confirmed_only(&self, on: bool) {
        self.confirmed_only.store(on, Release);
        if on {
            self.translate.clear_preview();
            self.cancel_draft.fetch_add(1, Release);
            self.cancel_tentative.fetch_add(1, Release);
        }
    }
    pub fn stop(&self) {
        self.activate(0);
    }
    pub fn wait_input(&self, timeout_ms: u32) -> u32 {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            MsgWaitForMultipleObjectsEx, MWMO_INPUTAVAILABLE, QS_ALLINPUT,
        };
        let handle = self.send.ready.as_ref().map(|h| h.as_raw_handle());
        let timeout = if handle.is_some() {
            timeout_ms
        } else {
            timeout_ms.min(12)
        };
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(
                u32::from(handle.is_some()),
                handle.as_ref().map_or(std::ptr::null(), std::ptr::from_ref),
                timeout,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };
        if result == windows_sys::Win32::Foundation::WAIT_FAILED {
            thread::sleep(std::time::Duration::from_millis(4));
        }
        result
    }
    pub fn start(&mut self) {
        self.generation += 1;
        let id = self.generation;
        let epoch = self.activate(id);
        let active = self.active.clone();
        let mut tracker = self.tracker(id, epoch);
        let tx = self.send.clone();
        let subtitles = self.subtitles.clone();
        thread::spawn(move || {
            let mut phrases = audio::Phrases::listening();
            let mut tick = Instant::now();
            let mut last_due: Option<Instant> = None;
            let mut silent = 0usize;
            let result = audio::capture(id, active, |samples| {
                if !tracker.is_active() {
                    return;
                }
                let due = monotonic_due(&mut last_due, Instant::now());
                if samples.iter().all(|v| v.abs() < 1e-6) {
                    silent += 1;
                    if silent >= PAUSED_BLOCKS {
                        let blocks = if silent == PAUSED_BLOCKS { silent } else { 1 };
                        subtitles.with(|s| {
                            s.silence(blocks as i64 * 20);
                            None::<()>
                        });
                    }
                } else {
                    silent = 0;
                }
                if tick.elapsed().as_millis() > 80 {
                    let peak = samples.iter().fold(0f32, |a, b| a.max(b.abs()));
                    let _ = tx.send(Event::Level(id, (peak * 5.).min(1.)));
                    tick = Instant::now();
                }
                if let Some((x, end)) = phrases.feed(samples) {
                    tracker.submit(x, end, due);
                }
            });
            if let Err(e) = result {
                if tracker.is_active() {
                    let _ = tx.send(Event::Error(id, e.to_string()));
                }
            }
        });
    }
}
impl Drop for Live {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
#[path = "../tests/unit/live.rs"]
mod live_tests;
