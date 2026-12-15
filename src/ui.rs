use crate::{
    live::{Event, Live},
    paint::{self, wide, WIDTH},
    reading::Reader,
};
use anyhow::{ensure, Result};
use std::{
    cell::Cell,
    mem::zeroed,
    path::PathBuf,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{DataExchange::*, LibraryLoader::GetModuleHandleW, Memory::*},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

thread_local! {static PRESSED:Cell<paint::Control>=const{Cell::new(paint::Control::None)};static CLICK:Cell<i32>=const{Cell::new(-1)}; static DRAG:Cell<Option<(i32,i32)>>=const{Cell::new(None)};}
// Arrange a wake-up on exit so idle windows need no hover polling.
pub unsafe fn track_exit(hwnd: HWND) {
    let mut event = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    TrackMouseEvent(&mut event);
}
unsafe extern "system" fn handler(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let x = l as i16 as i32;
    let y = (l >> 16) as i16 as i32;
    match msg {
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            PRESSED.set(paint::control(x));
            if paint::control(x) == paint::Control::Drag {
                DRAG.set(Some((x, y)))
            }
            0
        }
        WM_MOUSEMOVE => {
            track_exit(hwnd);
            if let Some((dx, dy)) = DRAG.get() {
                let mut r = zeroed();
                GetWindowRect(hwnd, &mut r);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left + x - dx,
                    r.top + y - dy,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            0
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            DRAG.set(None);
            let pressed = PRESSED.replace(paint::Control::None);
            if msg == WM_LBUTTONUP {
                if pressed != paint::Control::Drag
                    && pressed != paint::Control::None
                    && pressed == paint::control(x)
                    && (0..paint::BAR_HEIGHT).contains(&y)
                {
                    CLICK.set(x)
                }
                ReleaseCapture();
            }
            0
        }
        WM_RBUTTONUP => {
            CLICK.set(475);
            0
        }
        WM_CLOSE => {
            CLICK.set(575);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

pub unsafe fn error(s: &str) {
    MessageBoxW(
        null_mut(),
        wide(s).as_ptr(),
        wide("Kiku").as_ptr(),
        MB_OK | MB_ICONERROR | MB_TOPMOST,
    );
}
unsafe fn clipboard(bar: HWND, s: &str) {
    if OpenClipboard(bar) == 0 {
        return;
    }
    let v = wide(s);
    let handle = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2);
    if !handle.is_null() {
        let p = GlobalLock(handle);
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(v.as_ptr(), p.cast(), v.len());
            GlobalUnlock(handle);
            EmptyClipboard();
            if SetClipboardData(13, handle).is_null() {
                GlobalFree(handle);
            }
        } else {
            GlobalFree(handle);
        }
    }
    CloseClipboard();
}
type Row = (String, String);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CaptionId(usize, Instant);
#[derive(Clone, Default)]
struct History {
    rows: Vec<Row>,
    ids: Vec<CaptionId>,
}
impl History {
    fn push(&mut self, key: CaptionId, row: Row) {
        self.ids.push(key);
        self.rows.push(row);
        if self.rows.len() > 100 {
            self.rows.remove(0);
            self.ids.remove(0);
        }
    }
    fn update(&mut self, key: CaptionId, en: &str) -> bool {
        let Some(i) = self.ids.iter().rposition(|id| *id == key) else {
            return false;
        };
        if self.rows[i].1 == en {
            return false;
        }
        self.rows[i].1 = en.to_owned();
        true
    }
    fn last_id(&self) -> Option<CaptionId> {
        self.ids.last().copied()
    }
}
impl std::ops::Deref for History {
    type Target = [Row];
    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}
#[test]
fn repeated_lines_keep_their_identity() {
    let now = Instant::now();
    let a = CaptionId(1, now);
    let b = CaptionId(1, now + Duration::from_secs(1));
    let mut h = History::default();
    for key in [a, b] {
        h.push(key, ("はい".into(), String::new()));
    }
    let mut menu = h.clone();
    assert!(h.update(b, "Yes."));
    assert!(h.update(a, "Sure."));
    assert!(!h.update(CaptionId(2, now), "Wrong session"));
    assert_eq!(h[0].1, "Sure.");
    assert_eq!(h[1].1, "Yes.");
    for n in 2..102 {
        h.push(CaptionId(1, now + Duration::from_secs(n)), Row::default());
    }
    assert!(!h.update(a, "Old"));
    assert!(menu.update(a, "Sure."));
    assert_eq!(menu[0].1, "Sure.");
    assert_eq!(menu[1].1, "");
    assert_eq!(h.len(), 100);
}
#[derive(Default)]
struct UpdateTimes(std::collections::VecDeque<Duration>);
impl UpdateTimes {
    fn record(&mut self, elapsed: Duration) {
        self.0.push_front(elapsed);
        self.0.truncate(60);
    }
    fn label(&self) -> String {
        let mut times: Vec<_> = self.0.iter().copied().collect();
        if times.is_empty() {
            return "Caption processing · waiting for speech".into();
        }
        times.sort_unstable();
        let n = times.len();
        let median = if n % 2 == 0 {
            (times[n / 2] + times[n / 2 - 1]) / 2
        } else {
            times[n / 2]
        };
        format!(
            "Caption processing · {} ms median · {} updates",
            median.as_millis(),
            n
        )
    }
}

#[test]
fn rolling_processing_time() {
    let mut times = UpdateTimes::default();
    assert!(times.label().contains("waiting"));
    times.record(Duration::from_millis(999));
    for millis in 1..=60 {
        times.record(Duration::from_millis(millis));
    }
    assert!(times.label().contains("30 ms median · 60 updates"));
}

unsafe fn area(hwnd: HWND) -> RECT {
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as _;
    GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
    mi.rcWork
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EngineState {
    Cold,
    Loading,
    Ready,
    Failed,
}
impl EngineState {
    fn prepare(&mut self, live: &mut Live, create: impl FnOnce() -> Live) -> bool {
        if matches!(self, Self::Loading | Self::Ready) {
            return false;
        }
        let enabled = live.translate();
        *live = create();
        if !enabled {
            live.flip();
        }
        *self = Self::Loading;
        true
    }
}
#[test]
fn prepare_once_until_initialization_fails() {
    let mut engine = Live::idle();
    engine.flip();
    let mut state = EngineState::Cold;
    assert_eq!(engine.id(), 0);
    assert!(engine.events.try_recv().is_err());
    assert!(state.prepare(&mut engine, Live::idle));
    assert_eq!(state, EngineState::Loading);
    assert!(!engine.translate());
    assert!(!state.prepare(&mut engine, || panic!("already initializing")));
    state = EngineState::Failed;
    assert!(state.prepare(&mut engine, Live::idle));
    assert!(!engine.translate());
    assert_eq!(engine.id(), 0);
    state = EngineState::Ready;
    assert!(!state.prepare(&mut engine, || panic!("warm relaunch")));
}
const CAPTION_TTL: Duration = Duration::from_secs(5);
const NOTICE_TTL: Duration = Duration::from_secs(2);
fn overlay_timeout(
    now: Instant,
    last: Option<Instant>,
    notice: Option<Instant>,
    recording: bool,
) -> u32 {
    // Writer failures don't publish live events. Check them periodically,
    // and keep a bounded fallback for missed notifications.
    let mut wait = if recording { 250 } else { 1000 };
    for (start, ttl) in [(last, CAPTION_TTL), (notice, NOTICE_TTL)] {
        if let Some(t) = start {
            let left = ttl.saturating_sub(now.saturating_duration_since(t));
            wait = wait.min(left.as_nanos().div_ceil(1_000_000) as u32);
        }
    }
    wait
}
pub unsafe fn run(dir: PathBuf) -> Result<()> {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    paint::init();
    let reader = Reader::open(&dir)?;
    let name = wide("KikuRustOverlay");
    let report_layout = std::env::args().nth(1).as_deref() == Some("--check-layout");
    let title = wide(if report_layout {
        "Kiku • Layout check"
    } else {
        "Kiku • Rust"
    });
    let existing = FindWindowW(name.as_ptr(), title.as_ptr());
    if !existing.is_null() {
        for class in ["KikuStudyWindow", "KikuTranscriptLibrary"] {
            let home = FindWindowW(wide(class).as_ptr(), null());
            if !home.is_null() && IsWindowVisible(home) != 0 {
                if IsIconic(home) != 0 {
                    ShowWindow(home, SW_RESTORE);
                }
                SetForegroundWindow(home);
                return Ok(());
            }
        }
        PostMessageW(existing, WM_APP + 33, 0, 0);
        return Ok(());
    }
    let mut wc: WNDCLASSW = zeroed();
    wc.lpfnWndProc = Some(handler);
    wc.lpszClassName = name.as_ptr();
    wc.hInstance = GetModuleHandleW(null());
    wc.hIcon = paint::app_icon();
    wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
    ensure!(RegisterClassW(&wc) != 0, "Window registration failed");
    let window = |style, label: &[u16]| {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | style,
            name.as_ptr(),
            label.as_ptr(),
            WS_POPUP,
            0,
            0,
            WIDTH,
            paint::BAR_HEIGHT,
            null_mut(),
            null_mut(),
            wc.hInstance,
            null(),
        )
    };
    let bar = window(0, &title);
    let sub = window(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, &wide("Kiku captions"));
    let recent = window(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, &wide("Kiku history"));
    ensure!(
        !bar.is_null() && !sub.is_null() && !recent.is_null(),
        "Failed to create overlay"
    );
    let register_shortcut = || {
        [
            (MOD_CONTROL | MOD_ALT, "Ctrl+Alt+K"),
            (MOD_ALT | MOD_SHIFT, "Alt+Shift+K"),
        ]
        .into_iter()
        .find_map(|(mods, label)| {
            (RegisterHotKey(bar, 1, mods | MOD_NOREPEAT, b'K' as u32) != 0).then_some(label)
        })
    };
    let mut shortcut = None;
    let mut bar_hidden = false;
    let screen = area(bar);
    let mut bx = (screen.right + screen.left - WIDTH) / 2;
    let mut by = screen.top + 24;
    SetWindowPos(
        bar,
        null_mut(),
        bx,
        by,
        0,
        0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
    let mut live = Live::idle();
    let mut engine = EngineState::Cold;
    let mut hide = false;
    let mut level = 0.;
    let mut player_bar = paint::PlayerBar::default();
    let mut size = 23f32;
    let mut history = History::default();

    let mut layout_log = String::new();
    if report_layout {
        history.push(
            CaptionId(0, Instant::now()),
            ("こんにちは".into(), String::new()),
        );
    }
    let mut sidebar = paint::Sidebar::default();
    let mut history_cache = None;
    let mut current_cache = paint::LiveCaption::default();
    let mut review: Option<Row> = None;
    let mut shown = if report_layout {
        (
            "あんたたち何してるの?".to_owned(),
            "What are you guys doing?".to_owned(),
        )
    } else {
        Row::default()
    };
    let mut last = None::<Instant>;
    let mut dirty = true;
    let mut changed = true;
    let mut msg: MSG = zeroed();
    let mut times = UpdateTimes::default();
    let mut confirmed = false;
    let mut study = crate::study::Study::new()?;
    let mut overlay = report_layout;
    if overlay {
        shortcut = register_shortcut();
    }
    let mut clip_indices = std::collections::HashMap::new();
    let mut pending_stars = std::collections::HashMap::<String, CaptionId>::new();
    let mut shown_id: Option<CaptionId> = None;
    let mut draft = false;
    let mut review_id: Option<CaptionId> = None;
    if !overlay {
        study.welcome(screen, &reader)
    }
    use paint::Control;
    let mut recorder = crate::transcripts::Recorder::default();
    let finish = |recorder: &mut crate::transcripts::Recorder| {
        if let Err(e) = recorder.stop() {
            error(&format!("Could not finish the transcript. {e}"));
            false
        } else {
            true
        }
    };
    let mut library = crate::transcripts::Library::new()?;
    let mut menu = crate::menu::Menu::new()?;
    let mut hover = Control::None;
    let mut menu_history = History::default();
    let mut bookmarks = crate::transcripts::Bookmarks::default();
    let mut bookmark_state = None;
    let mut notice: Option<(Instant, String)> = None;
    'outer: loop {
        let mut caption_input = None;
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_QUIT {
                break 'outer;
            }
            if msg.message == WM_APP + 33 && overlay {
                bar_hidden = false;
                dirty = true;
                continue;
            }
            if overlay && msg.message == WM_HOTKEY && msg.wParam == 1 {
                bar_hidden = !bar_hidden;
                if bar_hidden {
                    menu.close();
                    ShowWindow(bar, SW_HIDE);
                }
                dirty = true;
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if let Err(e) = recorder.check() {
            dirty = true;
            error(&format!("Transcript recording stopped. {e}"));
        }
        // Use the caption visible at click time, before consuming newer recognition results.
        let click = CLICK.replace(-1);
        let clicked_id = review_id.or(shown_id);
        let mut clicked_row = (paint::control(click) == Control::Bookmark)
            .then(|| review.as_ref().unwrap_or(&shown).clone());
        let id = live.id();
        for event in live.events.try_iter() {
            match event {
                Event::Ready => {
                    engine = EngineState::Ready;
                    dirty = true;
                }
                Event::Error(n, s) if n == 0 || n == id => {
                    live.stop();
                    level = 0.;
                    finish(&mut recorder);
                    menu.close();
                    if n == 0 {
                        engine = EngineState::Failed;
                    }
                    if overlay {
                        error(&s);
                    }
                    dirty = true;
                }
                Event::Skipped(n, count) if n == live.id() => {
                    notice = Some((Instant::now(), format!("{count} skipped")));
                    dirty = true;
                }
                Event::Level(n, v) if n != 0 && n == live.id() => {
                    if (v - level).abs() > 0.04 {
                        level = v;
                        dirty = true;
                    }
                }
                Event::Caption(n, s, end, immediate, timing) if n == id => {
                    if confirmed && !end {
                        continue;
                    }
                    let key = CaptionId(n, timing.due);
                    shown_id = Some(key);
                    if s != shown.0 || !draft {
                        caption_input = Some(timing.due);
                        changed |= review.is_none();
                        shown = (s, String::new());
                    }
                    draft = !end;
                    if let Some(en) = immediate {
                        changed |= review.is_none() && shown.1 != en;
                        shown.1 = en;
                    }
                    last = Some(Instant::now());
                    if end && !shown.0.is_empty() {
                        if recorder.active() {
                            if let Err(e) = recorder.push(timing.due, &shown.0, &shown.1, &reader) {
                                finish(&mut recorder);
                                error(&format!("Transcript recording stopped. {e}"));
                            }
                            dirty = true;
                        }
                        if study.record {
                            match study.archive.record(&shown, &timing.audio) {
                                Ok(index) => {
                                    clip_indices.insert(key, index);
                                }
                                Err(e) => {
                                    study.record = false;
                                    dirty = true;
                                    error(&format!("Audio saving stopped. {e}"))
                                }
                            }
                        }
                        history.push(key, shown.clone());
                    }
                }
                Event::Preview(n, source, s, due)
                    if !confirmed
                        && n == id
                        && live.translate()
                        && draft
                        && shown_id == Some(CaptionId(n, due))
                        && shown.0 == source =>
                {
                    changed |= review.is_none() && shown.1 != s;
                    shown.1 = s;
                }
                Event::English(n, source, s, due) if n == id => {
                    let key = CaptionId(n, due);
                    if let Some(row) = clicked_row
                        .as_mut()
                        .filter(|r| clicked_id == Some(key) && r.0 == source)
                    {
                        row.1 = s.clone();
                    }
                    if pending_stars.get(&source) == Some(&key) {
                        pending_stars.remove(&source);
                        if let Err(e) = bookmarks.fill_english(&source, &s, &reader) {
                            error(&format!("Could not update a bookmarked meaning. {e}"))
                        }
                    }
                    if recorder.active() {
                        if let Err(e) = recorder.translate(due, &s) {
                            finish(&mut recorder);
                            dirty = true;
                            error(&format!("Transcript recording stopped. {e}"));
                        }
                    }
                    if let Some(index) = clip_indices.remove(&key) {
                        if let Err(e) = study.archive.translate(index, &s) {
                            study.record = false;
                            dirty = true;
                            error(&format!("Audio saving stopped. {e}"))
                        }
                    }
                    if shown_id == Some(key) {
                        changed |= shown.1 != s;
                        shown.1 = s.clone();
                    }
                    if let Some(row) = review.as_mut().filter(|_| review_id == Some(key)) {
                        changed |= row.1 != s;
                        row.1 = s.clone();
                    }
                    changed |= history.update(key, &s);
                    menu_history.update(key, &s);
                }
                Event::TranslationUnavailable(n) if n == id && live.translate() => {
                    live.flip();
                    dirty = true;
                    changed = true;
                    error("English translation is unavailable. Keep the translator folder beside the app folder. Japanese captions will continue.");
                }
                _ => {}
            }
        }
        use crate::study::Action;
        let mut action = study.poll(&reader, &history);
        if let Some(rows) = library.poll() {
            if rows.is_empty() {
                action = Action::Home
            } else {
                study.open_transcript(
                    &reader,
                    &rows,
                    area(bar),
                    library.is_bookmarks(),
                    library.revision_start(),
                )
            }
        }
        let selected = menu.poll();
        if overlay && (click >= 0 || selected.is_some()) {
            let hit = if selected.is_some() {
                Control::Options
            } else {
                paint::control(click)
            };
            if hit != Control::Options {
                menu.close()
            }
            match hit {
                Control::Listen if engine == EngineState::Failed => {
                    engine.prepare(&mut live, || Live::new(dir.clone()));
                }
                Control::Listen | Control::Record if engine == EngineState::Ready => {
                    notice = None;
                    if recorder.active() {
                        let n = recorder.count();
                        let saved = finish(&mut recorder);
                        notice = Some((
                            Instant::now(),
                            if !saved {
                                "Save failed".into()
                            } else if n == 0 {
                                "No lines".into()
                            } else {
                                format!("{n} saved")
                            },
                        ));
                    } else if hit == Control::Record {
                        if let Err(e) = recorder.start() {
                            error(&format!("Could not start a transcript. {e}"));
                            continue;
                        }
                    }
                    if live.id() == 0 {
                        times = UpdateTimes::default();
                        clip_indices.clear();
                        pending_stars.clear();
                        live.start();
                        review = None;
                        review_id = None;
                        shown = Row::default();
                        shown_id = None;
                        draft = false;
                        last = None;
                    } else if hit == Control::Listen {
                        live.stop();
                        level = 0.;
                    }
                }
                Control::Visibility => hide = !hide,
                Control::Smaller => size = (size - 2.).max(16.),
                Control::Bigger => size = (size + 2.).min(56.),
                Control::Options => {
                    if selected.is_none() {
                        menu_history = history.clone();
                        menu.toggle(
                            bar,
                            &history,
                            live.translate(),
                            shortcut,
                            times.label(),
                            confirmed,
                            !review.as_ref().unwrap_or(&shown).0.is_empty(),
                            review.is_some(),
                        )
                    }
                    match selected.unwrap_or(0) {
                        8 => {
                            confirmed = !confirmed;
                            if confirmed {
                                shown_id = history.last_id();
                                draft = false;
                                shown = history.last().cloned().unwrap_or_default();
                            }
                        }
                        6 if shortcut.is_some() => {
                            bar_hidden = true;
                            ShowWindow(bar, SW_HIDE);
                        }
                        1 => live.flip(),
                        2 => {
                            let row = review.as_ref().unwrap_or(&shown);
                            if row.0.is_empty() {
                                notice = Some((Instant::now(), "No caption".into()));
                                dirty = true;
                                continue;
                            }
                            let words = reader.words(&row.0);
                            let line = |j: usize| {
                                words
                                    .iter()
                                    .map(|w| w[j].as_str())
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            };
                            clipboard(
                                bar,
                                format!(
                                    "{}\r\n{}\r\n{}\r\n{}\r\n{}",
                                    row.0,
                                    line(1),
                                    line(2),
                                    line(3),
                                    row.1
                                )
                                .trim(),
                            );
                        }
                        203 => action = Action::Transcripts,
                        202 => action = Action::Home,
                        mode @ (200 | 201) => {
                            finish(&mut recorder);
                            menu.close();
                            live.stop();
                            level = 0.;
                            overlay = false;
                            if shortcut.take().is_some() {
                                UnregisterHotKey(bar, 1);
                            }
                            study.record = false;
                            for h in [bar, sub, recent] {
                                ShowWindow(h, SW_HIDE);
                            }
                            study.open(&reader, &history, mode == 201, area(bar))
                        }
                        3 => {
                            review = None;
                            review_id = None;
                        }
                        i if i >= 10 => {
                            let i = i as usize - 10;
                            review = menu_history.get(i).cloned();
                            review_id = menu_history.ids.get(i).copied();
                        }
                        _ => {}
                    }
                }
                Control::Bookmark => {
                    if let Some(row) = clicked_row.filter(|r| !r.0.is_empty()) {
                        match bookmarks.toggle(&row, &reader) {
                            Ok(added) => {
                                pending_stars.remove(&row.0);
                                if added && row.1.is_empty() {
                                    if let Some(key) = clicked_id {
                                        pending_stars.insert(row.0.clone(), key);
                                    }
                                }
                                notice = Some((
                                    Instant::now(),
                                    if added { "Bookmarked" } else { "Removed" }.into(),
                                ))
                            }
                            Err(e) => error(&format!("Could not update bookmarks. {e}")),
                        }
                    }
                }
                Control::Home => action = Action::Home,
                _ => {}
            }
            changed = true;
            dirty = true;
        }
        match action {
            Action::Quit => break 'outer,
            Action::Launch => {
                if engine.prepare(&mut live, || Live::new(dir.clone())) {
                    paint::LiveCaption::warm(&reader);
                }
                if let Err(e) = bookmarks.refresh() {
                    error(&format!("Could not load bookmarks. {e}"))
                }
                notice = None;
                overlay = true;
                shortcut = register_shortcut();
                bar_hidden = false;
                dirty = true;
                hide = false;
                review = None;
                review_id = None;
                shown = Row::default();
                shown_id = None;
                draft = false;
                last = None;
                history_cache = None;
            }
            Action::Home | Action::Transcripts => {
                if let Some((row, part)) = study.take_progress() {
                    if let Err(err) = library.save_progress(row, part) {
                        error(&format!("Could not save your reading position. {err}"))
                    }
                }
                finish(&mut recorder);
                menu.close();
                overlay = false;
                if shortcut.take().is_some() {
                    UnregisterHotKey(bar, 1);
                }
                live.stop();
                level = 0.;
                for h in [bar, sub, recent] {
                    ShowWindow(h, SW_HIDE);
                }
                if matches!(action, Action::Transcripts) {
                    study.archive.stop();
                    study.record = false;
                    study.hide_window();
                    library.open(area(bar));
                } else {
                    study.home(area(bar), &reader);
                }
            }
            Action::None => {}
        }
        if !overlay {
            live.wait_input(1000);
            continue;
        }
        if last.is_some_and(|t| t.elapsed() >= CAPTION_TTL) {
            last = None;
            shown = Row::default();
            shown_id = None;
            draft = false;
            changed = true;
        }
        let mut rect = zeroed();
        GetWindowRect(bar, &mut rect);
        let moved = rect.left != bx || rect.top != by;
        let mut cursor = zeroed();
        GetCursorPos(&mut cursor);
        let next = if !bar_hidden && WindowFromPoint(cursor) == bar {
            paint::control(cursor.x - rect.left)
        } else {
            Control::None
        };
        if next != hover {
            hover = next;
            dirty = true
        }
        if notice
            .as_ref()
            .is_some_and(|(t, _)| t.elapsed() >= NOTICE_TTL)
        {
            notice = None;
            dirty = true
        }
        if moved {
            menu.close();
            bx = rect.left;
            by = rect.top;
        }
        if changed || moved {
            let jp = &review.as_ref().unwrap_or(&shown).0;
            let next = (!jp.is_empty()).then(|| bookmarks.contains(jp));
            dirty |= bookmark_state != next;
            bookmark_state = next;
        }
        let overlay_redrawn = (dirty && !bar_hidden) || changed || moved;
        if dirty && !bar_hidden {
            let state = if engine == EngineState::Failed {
                "Load failed"
            } else if engine == EngineState::Loading {
                "Warming up…"
            } else if let Some((_, label)) = &notice {
                label.as_str()
            } else if hover == Control::Bookmark {
                match bookmark_state {
                    Some(true) => "Unstar",
                    Some(false) => "Bookmark",
                    None => "No caption",
                }
            } else if study.record {
                if live.id() != 0 {
                    "Audio on"
                } else {
                    "Audio ready"
                }
            } else if review.is_some() {
                "Review"
            } else if live.id() > 0 {
                "Listening"
            } else {
                "Ready"
            };
            player_bar
                .render(
                    state,
                    paint::BarStyle {
                        live: live.id() != 0,
                        hide,
                        recording: recorder.active().then(|| recorder.count()),
                        hover,
                        bookmark: bookmark_state,
                    },
                    level,
                )
                .show(bar, bx, by);
            dirty = false;
        }
        if changed || moved {
            let r = area(bar);
            let row = review.as_ref().unwrap_or(&shown);
            if !hide && review.is_none() {
                sidebar.archive(&mut current_cache, history.last(), &row.0);
            }
            let active_width = WIDTH.min(r.right - r.left);
            let x = bx.clamp(r.left, r.right - active_width);
            let mut top = by + paint::BAR_HEIGHT + 8;
            let bottom = r.bottom - 12;
            if hide || row.0.is_empty() {
                ShowWindow(sub, SW_HIDE);
                current_cache = paint::LiveCaption::default();
            } else {
                let en = if live.translate() { row.1.as_str() } else { "" };
                let (image, height) = current_cache.render(&reader, &row.0, en, active_width, size);
                let y = by.min((r.bottom - 70 - height).max(r.top)).max(r.top);
                if y != by {
                    by = y;
                    SetWindowPos(
                        bar,
                        null_mut(),
                        bx,
                        by,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                }
                image.show(sub, x, by + paint::BAR_HEIGHT + 8);
                // Count only changed Japanese text actually sent to the live
                // window. Exclude menu interactions, review and hidden lines.
                if review.is_none() && click < 0 {
                    if let Some(input) = caption_input {
                        times.record(input.elapsed());
                    }
                }
                top = by + paint::BAR_HEIGHT + 8 + height + 16;
            }
            let mut rows: Vec<_> = history
                .iter()
                .rev()
                .skip(usize::from(
                    shown_id.is_some() && shown_id == history.last_id(),
                ))
                .take(((bottom - top).max(0) / 90 + 1) as usize)
                .cloned()
                .collect();
            rows.reverse();
            if !live.translate() {
                for row in &mut rows {
                    row.1.clear()
                }
            }
            if hide || review.is_some() || rows.is_empty() || bottom - top < 90 {
                ShowWindow(recent, SW_HIDE);
                history_cache = None;
            } else {
                let key = (rows, x, top, active_width, bottom - top, size);
                if history_cache.as_ref() != Some(&key) {
                    sidebar
                        .render(&reader, &key.0, active_width, bottom - top, size)
                        .show(recent, x, top);
                    history_cache = Some(key);
                }
            }
            changed = false;
            if report_layout {
                let mut output = format!("shortcut={shortcut:?}\n");
                for (name, hwnd) in [("toolbar", bar), ("live", sub), ("history", recent)] {
                    let mut bounds = zeroed();
                    GetWindowRect(hwnd, &mut bounds);
                    output += &format!(
                        "{name} x={} y={} width={} height={} visible={}\n",
                        bounds.left,
                        bounds.top,
                        bounds.right - bounds.left,
                        bounds.bottom - bounds.top,
                        IsWindowVisible(hwnd)
                    );
                }
                if layout_log.is_empty() {
                    layout_log = output;
                    SetWindowPos(
                        bar,
                        null_mut(),
                        screen.left + 24,
                        screen.top + (screen.bottom - screen.top) / 3,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                    changed = true;
                } else {
                    layout_log.push_str(&output);
                    std::fs::write("work/kiku-layout.txt", layout_log)?;
                    break 'outer;
                }
            }
        }
        if overlay_redrawn {
            menu.raise_if_open();
        }
        if !changed {
            live.wait_input(overlay_timeout(
                Instant::now(),
                last,
                notice.as_ref().map(|(t, _)| *t),
                recorder.active(),
            ));
        }
    }
    finish(&mut recorder);
    live.stop();
    if shortcut.is_some() {
        UnregisterHotKey(bar, 1);
    }
    DestroyWindow(recent);
    DestroyWindow(sub);
    DestroyWindow(bar);
    Ok(())
}

#[test]
fn overlay_deadlines() {
    let now = Instant::now();
    let ago = |ms| Some(now - Duration::from_millis(ms));
    assert_eq!(overlay_timeout(now, None, None, false), 1000);
    assert_eq!(overlay_timeout(now, None, None, true), 250);
    assert_eq!(overlay_timeout(now, ago(4910), ago(1980), true), 20);
    assert_eq!(overlay_timeout(now, ago(4999), ago(100), false), 1);
    assert_eq!(overlay_timeout(now, ago(5000), None, false), 0);
    assert_eq!(
        overlay_timeout(
            now,
            None,
            Some(now - NOTICE_TTL + Duration::from_nanos(1)),
            false
        ),
        1
    );
}

#[test]
fn toolbar_pointer_dispatch() {
    unsafe {
        for x in [185, 280, 362, 405, 437, 475, 515, 575] {
            let down = (27 << 16) + x;
            handler(null_mut(), WM_LBUTTONDOWN, 0, down);
            assert_eq!(CLICK.get(), -1);
            handler(null_mut(), WM_LBUTTONUP, 0, down);
            assert_eq!(CLICK.replace(-1), x as i32);
            handler(null_mut(), WM_LBUTTONDOWN, 0, down);
            handler(null_mut(), WM_LBUTTONUP, 0, 12);
            assert_eq!(CLICK.get(), -1);
        }
    }
}
