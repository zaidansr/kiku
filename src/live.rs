use crate::{audio, speech};
use std::{
    collections::VecDeque,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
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
    Skipped(usize, usize),
}
pub struct Timing {
    pub audio: Vec<f32>,
    pub due: Instant,
    pub queued: Instant,
    pub started: Instant,
    pub decoded: Instant,
}
type Job = (usize, Vec<f32>, bool, Instant, Instant);

// A trailing draft can be replaced. It must never take a confirmed
// utterance's slot, even on a slow CPU. Limit queued confirmations to
// about 3.5 MB of 4.5-second audio and report sustained overload.
const MAX_FINALS: usize = 12;
#[derive(Default)]
struct Pending {
    jobs: VecDeque<Job>,
    session: usize,
    skipped: usize,
}
impl Pending {
    fn push(&mut self, active: usize, job: Job) {
        if active != self.session {
            self.jobs.clear();
            self.skipped = 0;
            self.session = active;
        }
        if active == 0 || job.0 != active {
            return;
        }
        if self.jobs.back().is_some_and(|j| !j.2) {
            self.jobs.pop_back();
        }
        if job.2 && self.jobs.len() == MAX_FINALS {
            self.jobs.pop_front();
            self.skipped += 1;
        }
        self.jobs.push_back(job);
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
pub struct Live {
    active: Arc<AtomicUsize>,
    generation: usize,
    english: Arc<AtomicBool>,
    jobs: Sender<Job>,
    send: EventSender,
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
        let (tx, events) = channel();
        let ready = unsafe {
            windows::Win32::System::Threading::CreateEventW(None, false, false, None)
                .ok()
                .map(|h| Arc::new(OwnedHandle::from_raw_handle(h.0)))
        };
        let send = EventSender { tx, ready };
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
    pub fn new(path: PathBuf) -> Self {
        let (state, rx) = Self::channels();
        let active = state.active.clone();
        let english = state.english.clone();
        let send = state.send.clone();
        thread::spawn(move || {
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
                            }
                            Ok(en) if !en.is_empty() => {
                                let _ = results.send(Event::English(id, line, en, due));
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
                    return;
                }
            };
            let reader = crate::reading::Reader::open(&path).ok();
            let _ = send.send(Event::Ready);
            let mut draft = speech::Draft::default();
            let mut draft_session = 0;
            let mut pending = Pending::default();
            loop {
                if pending.jobs.is_empty() {
                    let Ok(job) = rx.recv() else { return };
                    pending.push(active.load(Relaxed), job);
                }
                for job in rx.try_iter() {
                    pending.push(active.load(Relaxed), job);
                }
                let Some((id, x, end, due, queued)) = pending.jobs.pop_front() else {
                    continue;
                };
                if active.load(Relaxed) != id {
                    pending = Pending::default();
                    continue;
                }
                if pending.skipped != 0 {
                    let _ = send.send(Event::Skipped(id, std::mem::take(&mut pending.skipped)));
                }
                if draft_session != id {
                    draft = speech::Draft::default();
                    draft_session = id;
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

#[cfg(test)]
mod queue_tests {
    use super::*;
    fn job(id: usize, n: usize, end: bool) -> Job {
        let now = Instant::now();
        (id, vec![n as f32], end, now, now)
    }
    #[test]
    fn drafts_never_displace_confirmations() {
        let mut queue = Pending::default();
        for n in 1..=3 {
            queue.push(7, job(7, n, true));
        }
        queue.push(7, job(7, 4, false));
        queue.push(7, job(7, 5, false));
        queue.push(7, job(6, 99, true));
        assert_eq!(queue.jobs.len(), 4);
        assert_eq!(queue.jobs.back().unwrap().1[0], 5.);
        queue.push(7, job(7, 6, true));
        assert!(queue.jobs.iter().all(|j| j.2));
        assert_eq!(
            queue.jobs.iter().map(|j| j.1[0]).collect::<Vec<_>>(),
            [1., 2., 3., 6.]
        );
        assert_eq!(queue.skipped, 0);
        queue.push(8, job(8, 7, false));
        queue.push(8, job(7, 55, false));
        assert_eq!(queue.jobs.len(), 1);
        assert_eq!(queue.jobs[0].1[0], 7.);
        queue.push(0, job(8, 8, true));
        assert!(queue.jobs.is_empty());
    }
    #[test]
    fn overload_is_bounded_counted_and_reset_on_restart() {
        let mut queue = Pending::default();
        for _ in 0..MAX_FINALS {
            queue.push(1, job(1, 42, true));
        }
        for i in 0..500 {
            queue.push(1, job(1, i, false));
        }
        assert_eq!(queue.skipped, 0);
        assert_eq!(queue.jobs.len(), MAX_FINALS + 1);
        for i in 0..4 {
            queue.push(1, job(1, i, true));
        }
        assert_eq!(queue.skipped, 4);
        assert_eq!(queue.jobs.len(), MAX_FINALS);
        assert_eq!(
            queue.jobs.iter().filter(|j| j.1[0] == 42.).count(),
            MAX_FINALS - 4
        );
        queue.push(2, job(2, 1, true));
        assert_eq!(queue.skipped, 0);
        assert_eq!(queue.jobs.len(), 1);
    }
}

#[cfg(test)]
mod wake_tests {
    use super::*;
    use std::{ptr::null_mut, time::Duration};
    use windows_sys::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        UI::WindowsAndMessaging::*,
    };

    #[test]
    fn worker_signals_and_pending_window_input() {
        // Isolate the Windows message queue from all other test windows.
        thread::spawn(|| unsafe {
            let live = Live::idle();
            assert!(live.send.ready.is_some());
            live.send.send(Event::Ready).unwrap();
            live.send.send(Event::TranslationUnavailable(1)).unwrap();
            assert_eq!(live.wait_input(1000), WAIT_OBJECT_0);
            assert_eq!(live.events.try_iter().count(), 2);
            assert_eq!(live.wait_input(0), WAIT_TIMEOUT);
            let send = live.send.clone();
            let worker = thread::spawn(move || {
                thread::sleep(Duration::from_millis(10));
                send.send(Event::Error(2, "synthetic".into())).unwrap();
            });
            assert_eq!(live.wait_input(1000), WAIT_OBJECT_0);
            assert!(matches!(live.events.try_recv(), Ok(Event::Error(2, _))));
            worker.join().unwrap();
            let mut msg: MSG = std::mem::zeroed();
            assert_ne!(PostMessageW(null_mut(), WM_APP + 37, 0, 0), 0);
            assert_ne!(PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE), 0);
            assert_eq!(live.wait_input(10), WAIT_OBJECT_0 + 1);
            assert_ne!(PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE), 0);
            assert_eq!(msg.message, WM_APP + 37);
            assert_eq!(live.wait_input(3), WAIT_TIMEOUT);
        })
        .join()
        .unwrap();
    }

    #[test]
    #[ignore = "Compares UI wait loops with synthetic audio meter traffic"]
    fn wake_throughput() {
        for polling in [true, false] {
            let mut live = Live::idle();
            if polling {
                live.send.ready = None;
            }
            let send = live.send.clone();
            let (start_tx, start_rx) = channel();
            let worker = thread::spawn(move || {
                for i in 1..=24 {
                    thread::sleep(Duration::from_millis(83));
                    start_tx.send(Instant::now()).unwrap();
                    send.send(Event::Level(i, 0.5)).unwrap();
                }
            });
            let mut times = vec![];
            let mut waits = 0;
            let start = Instant::now();
            while times.len() < 24 {
                if polling {
                    unsafe {
                        MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 12, QS_ALLINPUT);
                    }
                } else {
                    live.wait_input(1000);
                }
                waits += 1;
                for _ in live.events.try_iter() {
                    times.push(start_rx.recv().unwrap().elapsed().as_micros());
                }
                assert!(start.elapsed() < Duration::from_secs(10));
            }
            worker.join().unwrap();
            times.sort_unstable();
            println!(
                "WAKE polling={polling} waits={waits} median={}us p95={}us duration={:?}",
                times[12],
                times[22],
                start.elapsed()
            );
        }
    }
}
