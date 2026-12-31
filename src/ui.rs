use crate::{
    live::{Event, Live},
    paint::{self, wide, WIDTH},
    reading::Reader,
};
use anyhow::{ensure, Result};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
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

const FOCUS_ORDER: [paint::Control; 8] = [
    paint::Control::Listen,
    paint::Control::Record,
    paint::Control::Visibility,
    paint::Control::Smaller,
    paint::Control::Bigger,
    paint::Control::Options,
    paint::Control::Bookmark,
    paint::Control::Home,
];
const KEY_SHIFT_FLAG: u32 = 1 << 16;

fn step_focus(current: paint::Control, delta: isize) -> paint::Control {
    let len = FOCUS_ORDER.len() as isize;
    match FOCUS_ORDER.iter().position(|&c| c == current) {
        Some(i) => FOCUS_ORDER[(i as isize + delta).rem_euclid(len) as usize],
        None if delta >= 0 => FOCUS_ORDER[0],
        None => FOCUS_ORDER[FOCUS_ORDER.len() - 1],
    }
}

fn control_center_x(control: paint::Control) -> Option<i32> {
    match control {
        paint::Control::Listen => Some(185),
        paint::Control::Record => Some(280),
        paint::Control::Visibility => Some(362),
        paint::Control::Smaller => Some(405),
        paint::Control::Bigger => Some(437),
        paint::Control::Options => Some(475),
        paint::Control::Bookmark => Some(515),
        paint::Control::Home => Some(575),
        paint::Control::Drag | paint::Control::None => None,
    }
}

fn clamp_bar(work: RECT, x: i32, y: i32) -> (i32, i32) {
    let (bar_w, bar_h) = paint::bar_size(work.right - work.left);
    let max_x = (work.right - bar_w).max(work.left);
    let max_y = (work.bottom - bar_h).max(work.top);
    (x.clamp(work.left, max_x), y.clamp(work.top, max_y))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OverlayLayout {
    active_width: i32,
    x: i32,
    sub_y: Option<i32>,
    sub_max_h: i32,
    hist_y: Option<i32>,
    hist_h: i32,
    above: bool,
}

fn max_live_height(work: RECT, by: i32) -> i32 {
    const GAP: i32 = 8;
    const EDGE: i32 = 12;
    let bar_h = paint::bar_size(work.right - work.left).1;
    let below = ((work.bottom - EDGE) - (by + bar_h + GAP)).max(0);
    let above = ((by - GAP) - (work.top + EDGE)).max(0);
    below.max(above)
}

fn overlay_layout(
    work: RECT,
    bx: i32,
    by: i32,
    live_h: i32,
    live_slot_h: i32,
    has_live: bool,
    show_history: bool,
) -> OverlayLayout {
    const GAP: i32 = 8;
    const HIST_GAP: i32 = 16;
    const EDGE: i32 = 12;
    const MIN_HIST: i32 = 90;
    let work_w = (work.right - work.left).max(1);
    let (_, bar_h) = paint::bar_size(work_w);
    let active_width = WIDTH.min(work_w);
    let x = bx.clamp(work.left, (work.right - active_width).max(work.left));
    let below_top = by + bar_h + GAP;
    let below_space = ((work.bottom - EDGE) - below_top).max(0);
    let above_top = work.top + EDGE;
    let above_bottom = by - GAP;
    let above_space = (above_bottom - above_top).max(0);
    let slot = live_slot_h.max(live_h).max(0);
    let above = if has_live {
        slot > below_space && above_space > below_space
    } else {
        below_space < MIN_HIST && above_space > below_space
    };
    if has_live {
        let side_space = if above { above_space } else { below_space };
        if side_space <= 0 {
            return OverlayLayout {
                active_width,
                x,
                sub_y: None,
                sub_max_h: 0,
                hist_y: None,
                hist_h: 0,
                above,
            };
        }
        let vis_slot = slot.min(side_space);
        if above {
            let sub_y = above_bottom - vis_slot;
            let hist_space = (sub_y - HIST_GAP) - above_top;
            let (hist_y, hist_h) = if show_history && hist_space >= MIN_HIST {
                (Some(above_top), hist_space)
            } else {
                (None, 0)
            };
            OverlayLayout {
                active_width,
                x,
                sub_y: Some(sub_y),
                sub_max_h: side_space,
                hist_y,
                hist_h,
                above: true,
            }
        } else {
            let sub_y = below_top;
            let hist_top = sub_y + vis_slot + HIST_GAP;
            let hist_space = (work.bottom - EDGE) - hist_top;
            let (hist_y, hist_h) = if show_history && hist_space >= MIN_HIST {
                (Some(hist_top), hist_space)
            } else {
                (None, 0)
            };
            OverlayLayout {
                active_width,
                x,
                sub_y: Some(sub_y),
                sub_max_h: side_space,
                hist_y,
                hist_h,
                above: false,
            }
        }
    } else {
        let (hist_y, hist_h) = if !show_history {
            (None, 0)
        } else if above && above_space >= MIN_HIST {
            (Some(above_top), above_space)
        } else if !above && below_space >= MIN_HIST {
            (Some(below_top), below_space)
        } else {
            (None, 0)
        };
        OverlayLayout {
            active_width,
            x,
            sub_y: None,
            sub_max_h: 0,
            hist_y,
            hist_h,
            above,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyOutcome {
    click: Option<i32>,
    dirty: bool,
    close_menu: bool,
}

fn process_key_queue(queue: &mut VecDeque<u32>, focused: &mut paint::Control) -> KeyOutcome {
    let mut out = KeyOutcome {
        click: None,
        dirty: false,
        close_menu: false,
    };
    while let Some(key) = queue.pop_front() {
        let vk = (key & 0xffff) as u16;
        let shift = (key & KEY_SHIFT_FLAG) != 0;
        match vk {
            VK_TAB => {
                *focused = step_focus(*focused, if shift { -1 } else { 1 });
                out.dirty = true;
            }
            VK_RIGHT => {
                *focused = step_focus(*focused, 1);
                out.dirty = true;
            }
            VK_LEFT => {
                *focused = step_focus(*focused, -1);
                out.dirty = true;
            }
            VK_HOME => {
                *focused = FOCUS_ORDER[0];
                out.dirty = true;
            }
            VK_END => {
                *focused = FOCUS_ORDER[FOCUS_ORDER.len() - 1];
                out.dirty = true;
            }
            VK_RETURN | VK_SPACE => {
                if *focused == paint::Control::None {
                    *focused = paint::Control::Listen;
                    out.dirty = true;
                } else if let Some(cx) = control_center_x(*focused) {
                    out.click = Some(cx);
                    break;
                }
            }
            VK_OEM_PLUS | VK_ADD => {
                out.click = control_center_x(paint::Control::Bigger);
                break;
            }
            VK_OEM_MINUS | VK_SUBTRACT => {
                out.click = control_center_x(paint::Control::Smaller);
                break;
            }
            VK_ESCAPE => {
                out.close_menu = true;
                if *focused != paint::Control::None {
                    *focused = paint::Control::None;
                    out.dirty = true;
                }
            }
            _ => {}
        }
    }
    out
}

thread_local! {
    static PRESSED: Cell<paint::Control> = const { Cell::new(paint::Control::None) };
    static CLICK: Cell<i32> = const { Cell::new(-1) };
    static DRAG: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
    static KEY_EVENTS: RefCell<VecDeque<u32>> = const { RefCell::new(VecDeque::new()) };
    static BAR_FOCUSED: Cell<bool> = const { Cell::new(false) };
    static CLEAR_FOCUS: Cell<bool> = const { Cell::new(false) };
    static BAR_WIDTH: Cell<i32> = const { Cell::new(WIDTH) };
}

unsafe fn active_bar_width(hwnd: HWND) -> i32 {
    if !hwnd.is_null() {
        let mut r = zeroed();
        if GetWindowRect(hwnd, &mut r) != 0 && r.right > r.left {
            return r.right - r.left;
        }
    }
    BAR_WIDTH.get()
}

fn clear_key_events() {
    KEY_EVENTS.with_borrow_mut(VecDeque::clear);
}

fn has_pending_keys() -> bool {
    KEY_EVENTS.with_borrow(|q| !q.is_empty())
}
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
            CLEAR_FOCUS.set(true);
            clear_key_events();
            let hit = paint::control_at(active_bar_width(hwnd), x, y);
            PRESSED.set(hit);
            if hit == paint::Control::Drag {
                DRAG.set(Some((x, y)))
            }
            0
        }
        WM_MOUSEMOVE => {
            track_exit(hwnd);
            if let Some((dx, dy)) = DRAG.get() {
                let mut r = zeroed();
                GetWindowRect(hwnd, &mut r);
                let bw = (r.right - r.left).max(1);
                let bh = (r.bottom - r.top).max(1);
                let mut nx = r.left + x - dx;
                let mut ny = r.top + y - dy;
                let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
                let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
                if vw > 0 && vh > 0 {
                    let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
                    let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
                    nx = nx.clamp(vx, (vx + vw - bw).max(vx));
                    ny = ny.clamp(vy, (vy + vh - bh).max(vy));
                }
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    nx,
                    ny,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            0
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            DRAG.set(None);
            clear_key_events();
            let pressed = PRESSED.replace(paint::Control::None);
            if msg == WM_LBUTTONUP {
                if pressed == paint::Control::Drag && !hwnd.is_null() {
                    let mut r = zeroed();
                    GetWindowRect(hwnd, &mut r);
                    let (cx, cy) = clamp_bar(area(hwnd), r.left, r.top);
                    if cx != r.left || cy != r.top {
                        SetWindowPos(
                            hwnd,
                            null_mut(),
                            cx,
                            cy,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    }
                } else if pressed != paint::Control::Drag
                    && pressed != paint::Control::None
                    && pressed == paint::control_at(active_bar_width(hwnd), x, y)
                {
                    if let Some(cx) = control_center_x(pressed) {
                        CLICK.set(cx);
                    }
                }
                ReleaseCapture();
            }
            0
        }
        WM_SETFOCUS => {
            BAR_FOCUSED.set(true);
            0
        }
        WM_KILLFOCUS => {
            BAR_FOCUSED.set(false);
            CLEAR_FOCUS.set(true);
            clear_key_events();
            0
        }
        WM_KEYDOWN => {
            let vk = w as u32;
            let handled = BAR_FOCUSED.get()
                && matches!(
                    vk as u16,
                    VK_TAB
                        | VK_LEFT
                        | VK_RIGHT
                        | VK_HOME
                        | VK_END
                        | VK_RETURN
                        | VK_SPACE
                        | VK_ESCAPE
                        | VK_OEM_PLUS
                        | VK_ADD
                        | VK_OEM_MINUS
                        | VK_SUBTRACT
                );
            if handled {
                let repeat = (l & (1 << 30)) != 0;
                if !repeat || !matches!(vk as u16, VK_RETURN | VK_SPACE) {
                    let shift = if (GetKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 {
                        KEY_SHIFT_FLAG
                    } else {
                        0
                    };
                    KEY_EVENTS.with_borrow_mut(|queue| {
                        if queue.len() < 32 {
                            queue.push_back(vk | shift);
                        }
                    });
                }
                0
            } else {
                DefWindowProcW(hwnd, msg, w, l)
            }
        }
        WM_RBUTTONUP => {
            CLEAR_FOCUS.set(true);
            clear_key_events();
            CLICK.set(475);
            0
        }
        WM_CLOSE => {
            clear_key_events();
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
        wide("KotoBar").as_ptr(),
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
const MAX_PENDING_CLIPS: usize = crate::live::MAX_TRANSLATE_FINALS + 8;
#[derive(Default)]
struct PendingClips {
    entries: VecDeque<(CaptionId, usize)>,
}
impl PendingClips {
    fn track(&mut self, key: CaptionId, index: usize, english_enabled: bool, immediate: bool) {
        if !english_enabled || immediate {
            return;
        }
        if let Some((_, existing)) = self.entries.iter_mut().find(|(k, _)| *k == key) {
            *existing = index;
            return;
        }
        if self.entries.len() >= MAX_PENDING_CLIPS {
            self.entries.pop_front();
        }
        self.entries.push_back((key, index));
    }
    fn drop_key(&mut self, key: CaptionId) -> bool {
        let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) else {
            return false;
        };
        self.entries.remove(pos);
        true
    }
    fn take(&mut self, key: CaptionId) -> Option<usize> {
        let mut found = None;
        self.entries.retain(|&(k, idx)| {
            if k == key {
                found = Some(idx);
                false
            } else {
                !(k.0 == key.0 && k.1 < key.1)
            }
        });
        found
    }
    fn clear(&mut self) {
        self.entries.clear();
    }
    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}
fn event_for_active_session(active: usize, event: &Event) -> bool {
    match *event {
        Event::Ready => true,
        Event::Error(n, _) => n == 0 || (active != 0 && n == active),
        Event::Skipped(n, _)
        | Event::Level(n, _)
        | Event::Caption(n, ..)
        | Event::Preview(n, ..)
        | Event::English(n, ..)
        | Event::TranslationUnavailable(n)
        | Event::TranslationDropped(n, _) => active != 0 && n == active,
    }
}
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
#[test]
fn error_stop_blocks_following_queued_session_events() {
    let now = Instant::now();
    let timing = || crate::live::Timing {
        audio: Vec::new(),
        due: now,
        queued: now,
        started: now,
        decoded: now,
        ghost: String::new(),
    };
    let batch = vec![
        Event::Error(1, "capture failed".into()),
        Event::Caption(1, "はい".into(), true, None, timing()),
        Event::English(1, "はい".into(), "Yes.".into(), now),
        Event::Preview(1, "はい".into(), "Yes".into(), now),
        Event::TranslationUnavailable(1),
        Event::TranslationDropped(1, now),
        Event::Skipped(1, 2),
        Event::Level(1, 0.5),
        Event::Error(1, "duplicate".into()),
        Event::Ready,
        Event::Error(0, "load failed".into()),
    ];
    let mut active = 1usize;
    let mut dispatched = Vec::new();
    for event in batch {
        if !event_for_active_session(active, &event) {
            continue;
        }
        match event {
            Event::Error(n, msg) => {
                active = 0;
                dispatched.push(format!("error:{n}:{msg}"));
            }
            Event::Ready => dispatched.push("ready".into()),
            Event::Caption(..) => dispatched.push("caption".into()),
            Event::English(..) => dispatched.push("english".into()),
            Event::Preview(..) => dispatched.push("preview".into()),
            Event::TranslationUnavailable(_) => dispatched.push("unavailable".into()),
            Event::TranslationDropped(..) => dispatched.push("dropped".into()),
            Event::Skipped(..) => dispatched.push("skipped".into()),
            Event::Level(..) => dispatched.push("level".into()),
        }
    }
    assert_eq!(
        dispatched,
        vec![
            "error:1:capture failed",
            "ready",
            "error:0:load failed",
        ]
    );
    assert!(!event_for_active_session(0, &Event::Caption(0, "x".into(), true, None, timing())));
    assert!(!event_for_active_session(0, &Event::English(0, "x".into(), "y".into(), now)));
    assert!(!event_for_active_session(2, &Event::Caption(1, "x".into(), true, None, timing())));
    assert!(event_for_active_session(2, &Event::Caption(2, "x".into(), true, None, timing())));
}
#[test]
fn pending_clips_bounded_cleanup_overload_and_repeated_identity() {
    let base = Instant::now();
    let key = |session: usize, idx: usize| CaptionId(session, base + Duration::from_millis(idx as u64));
    let mut clips = PendingClips::default();

    // English disabled and immediate translations are never tracked.
    clips.track(key(1, 0), 0, false, false);
    clips.track(key(1, 1), 1, true, true);
    assert_eq!(clips.len(), 0);

    // Repeated identical Japanese captions keep distinct identity via exact CaptionId.
    clips.track(key(1, 10), 10, true, false);
    clips.track(key(1, 11), 11, true, false);
    assert_eq!(clips.len(), 2);
    assert_eq!(clips.take(key(1, 10)), Some(10));
    assert_eq!(clips.len(), 1);
    assert_eq!(clips.take(key(1, 11)), Some(11));
    assert_eq!(clips.len(), 0);

    // Overload: job #0 is in-flight while #1..=#40 arrive and #1..=#16 are evicted.
    clips.track(key(1, 0), 0, true, false);
    for i in 1..=crate::live::MAX_TRANSLATE_FINALS {
        clips.track(key(1, i), i, true, false);
    }
    assert_eq!(clips.len(), crate::live::MAX_TRANSLATE_FINALS + 1);
    for i in (crate::live::MAX_TRANSLATE_FINALS + 1)..=40 {
        clips.track(key(1, i), i, true, false);
        assert!(clips.drop_key(key(1, i - crate::live::MAX_TRANSLATE_FINALS)));
        assert_eq!(clips.len(), crate::live::MAX_TRANSLATE_FINALS + 1);
    }
    // Legitimate in-flight job #0 is preserved and resolves on delayed English arrival.
    assert_eq!(clips.take(key(1, 0)), Some(0));
    // Evicted jobs #1..=#16 are gone; surviving #17..=#40 still resolve accurately.
    assert_eq!(clips.take(key(1, 1)), None);
    for i in 17..=40 {
        assert_eq!(clips.take(key(1, i)), Some(i));
    }
    assert_eq!(clips.len(), 0);

    // Older orphaned entries in the same session are pruned when a later English arrives,
    // without touching a different session, and hard cap bounds unmatched inserts.
    clips.track(key(1, 50), 50, true, false);
    clips.track(key(1, 51), 51, true, false);
    assert_eq!(clips.take(key(1, 51)), Some(51));
    assert_eq!(clips.len(), 0);

    for i in 0..(MAX_PENDING_CLIPS + 20) {
        clips.track(key(2, i), i, true, false);
    }
    assert_eq!(clips.len(), MAX_PENDING_CLIPS);
    clips.clear();
    assert_eq!(clips.len(), 0);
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
        let subtitles = live.take_subtitles();
        *live = create();
        live.set_subtitles(subtitles);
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
// Japanese subtitle files are often Shift-JIS or UTF-16 rather than UTF-8.
fn decode_subtitles(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;
    let wide = |pair: fn([u8; 2]) -> u16| {
        let units: Vec<_> = bytes[2..].chunks_exact(2).map(|b| pair([b[0], b[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    if bytes.starts_with(&[0xff, 0xfe]) {
        return wide(u16::from_le_bytes);
    }
    if bytes.starts_with(&[0xfe, 0xff]) {
        return wide(u16::from_be_bytes);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    let mut out = vec![0u16; bytes.len()];
    let n = unsafe {
        MultiByteToWideChar(932, 0, bytes.as_ptr(), bytes.len() as i32, out.as_mut_ptr(), out.len() as i32)
    };
    String::from_utf16_lossy(&out[..n.max(0) as usize])
}
#[test]
fn subtitle_encodings() {
    let sjis = [0x82, 0xb1, 0x82, 0xf1, 0x82, 0xc9, 0x82, 0xbf, 0x82, 0xcd];
    assert_eq!(decode_subtitles(&sjis), "こんにちは");
    assert_eq!(decode_subtitles("猫".as_bytes()), "猫");
    assert_eq!(decode_subtitles(&[0xff, 0xfe, 0x2b, 0x73]), "猫");
    assert_eq!(decode_subtitles(&[0xfe, 0xff, 0x73, 0x2b]), "猫");
}
unsafe fn open_subtitles(owner: HWND) -> Result<Option<(String, Vec<crate::cues::Cue>)>> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut name = vec![0u16; 32768];
    let filter = wide("Subtitles (*.srt;*.vtt;*.ass)\0*.srt;*.vtt;*.ass;*.ssa\0");
    let title = wide("Open Japanese subtitles for what you are watching");
    let mut dlg: OPENFILENAMEW = zeroed();
    dlg.lStructSize = std::mem::size_of_val(&dlg) as u32;
    dlg.hwndOwner = owner;
    dlg.lpstrFile = name.as_mut_ptr();
    dlg.nMaxFile = name.len() as u32;
    dlg.lpstrFilter = filter.as_ptr();
    dlg.nFilterIndex = 1;
    dlg.lpstrTitle = title.as_ptr();
    dlg.Flags = OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST | OFN_EXPLORER | OFN_HIDEREADONLY;
    if GetOpenFileNameW(&mut dlg) == 0 {
        let code = CommDlgExtendedError();
        ensure!(code == 0, "Could not open the file picker ({code}).");
        return Ok(None);
    }
    let end = name.iter().position(|&c| c == 0).unwrap_or(0);
    let path = PathBuf::from(std::ffi::OsString::from_wide(&name[..end]));
    ensure!(
        std::fs::metadata(&path)?.len() <= 8 << 20,
        "That file is too large to be subtitles."
    );
    let cues = crate::cues::parse(&decode_subtitles(&std::fs::read(&path)?));
    let japanese = cues
        .iter()
        .filter(|c| c.text.chars().any(|c| matches!(c, 'ぁ'..='ヿ')))
        .count();
    ensure!(
        japanese * 2 > cues.len(),
        "No Japanese subtitles found. Choose an SRT, VTT or ASS file with Japanese text."
    );
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    Ok(Some((name, cues)))
}
pub unsafe fn run(dir: PathBuf) -> Result<()> {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    paint::init();
    let reader = Reader::open(&dir)?;
    let name = wide("KotoBarRustOverlay");
    let report_layout = std::env::args().nth(1).as_deref() == Some("--check-layout");
    let title = wide(if report_layout {
        "KotoBar • Layout check"
    } else {
        "KotoBar • Rust"
    });
    let existing = FindWindowW(name.as_ptr(), title.as_ptr());
    if !existing.is_null() {
        for class in ["KotoBarStudyWindow", "KotoBarTranscriptLibrary"] {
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
    let sub = window(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, &wide("KotoBar captions"));
    let recent = window(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, &wide("KotoBar history"));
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
    let mut last_work = (screen.left, screen.top, screen.right, screen.bottom);
    let mut bar_width = paint::bar_width(screen.right - screen.left);
    BAR_WIDTH.set(bar_width);
    let (init_w, init_h) = paint::bar_size(screen.right - screen.left);
    let (mut bx, mut by) =
        clamp_bar(screen, (screen.right + screen.left - init_w) / 2, screen.top + 24);
    SetWindowPos(
        bar,
        null_mut(),
        bx,
        by,
        init_w,
        init_h,
        SWP_NOZORDER | SWP_NOACTIVATE,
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
    // The predicted rest of the caption, or the whole next line when
    // `ahead` is set because nobody has started saying it.
    let mut ghost = String::new();
    let mut ahead = false;
    let mut subtitle_name: Option<String> = None;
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
    let mut clip_indices = PendingClips::default();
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
    let mut focused = Control::None;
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
                    focused = Control::None;
                    clear_key_events();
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
        let mut click = CLICK.replace(-1);
        if CLEAR_FOCUS.replace(false) && focused != Control::None {
            focused = Control::None;
            dirty = true;
        }
        if overlay && !bar_hidden && click < 0 {
            let key_out = KEY_EVENTS.with_borrow_mut(|q| process_key_queue(q, &mut focused));
            if key_out.close_menu {
                menu.close();
            }
            if let Some(cx) = key_out.click {
                click = cx;
            }
            dirty |= key_out.dirty;
        } else {
            clear_key_events();
        }
        let clicked_id = review_id.or(shown_id);
        let mut clicked_row = (paint::control(click) == Control::Bookmark)
            .then(|| review.as_ref().unwrap_or(&shown).clone());
        for event in live.events.try_iter() {
            if !event_for_active_session(live.id(), &event) {
                continue;
            }
            match event {
                Event::Ready => {
                    engine = EngineState::Ready;
                    dirty = true;
                }
                Event::Error(n, s) => {
                    live.stop();
                    clip_indices.clear();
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
                Event::Skipped(_, count) => {
                    notice = Some((Instant::now(), format!("{count} skipped")));
                    dirty = true;
                }
                Event::Level(_, v) => {
                    if (v - level).abs() > 0.04 {
                        level = v;
                        dirty = true;
                    }
                }
                Event::Caption(n, s, end, immediate, timing) => {
                    if confirmed && !end {
                        continue;
                    }
                    if ghost != timing.ghost {
                        ghost.clone_from(&timing.ghost);
                        changed |= review.is_none();
                    }
                    ahead = false;
                    let key = CaptionId(n, timing.due);
                    shown_id = Some(key);
                    if s != shown.0 || !draft {
                        caption_input = Some(timing.due);
                        changed |= review.is_none();
                        shown = (s, String::new());
                    }
                    let next_draft = !end;
                    if draft != next_draft {
                        changed |= review.is_none();
                    }
                    draft = next_draft;
                    let has_immediate = immediate.is_some();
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
                                    clip_indices.track(key, index, live.translate(), has_immediate);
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
                        && live.translate()
                        && draft
                        && shown_id == Some(CaptionId(n, due))
                        && shown.0 == source =>
                {
                    changed |= review.is_none() && shown.1 != s;
                    shown.1 = s;
                }
                Event::English(n, source, s, due) => {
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
                    if let Some(index) = clip_indices.take(key) {
                        if let Err(e) = study.archive.translate(index, &s) {
                            study.record = false;
                            clip_indices.clear();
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
                Event::TranslationDropped(n, due) => {
                    clip_indices.drop_key(CaptionId(n, due));
                }
                Event::TranslationUnavailable(_) if live.translate() => {
                    live.flip();
                    clip_indices.clear();
                    dirty = true;
                    changed = true;
                    error("English translation is unavailable. Keep the translator folder beside the app folder. Japanese captions will continue.");
                }
                _ => {}
            }
        }
        // Show the next subtitle just before it is spoken. Leave a finished
        // caption up for a moment first; it stays readable in the history.
        let next_line = (overlay
            && live.id() != 0
            && !confirmed
            && review.is_none()
            && (shown.0.is_empty() || !draft)
            && last.is_none_or(|t| t.elapsed() >= Duration::from_millis(700)))
        .then(|| live.upcoming())
        .flatten();
        if let Some(line) = next_line {
            if !ahead || ghost != line {
                ghost = line;
                ahead = true;
                shown = Row::default();
                shown_id = None;
                draft = false;
                last = None;
                changed = true;
            }
        } else if ahead {
            ghost.clear();
            ahead = false;
            changed = true;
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
                    if engine.prepare(&mut live, || Live::new(dir.clone())) {
                        live.set_confirmed_only(confirmed);
                    }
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
                        ghost.clear();
                        last = None;
                    } else if hit == Control::Listen {
                        live.stop();
                        clip_indices.clear();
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
                            subtitle_name.as_deref(),
                        )
                    }
                    match selected.unwrap_or(0) {
                        8 => {
                            confirmed = !confirmed;
                            live.set_confirmed_only(confirmed);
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
                        1 => {
                            live.flip();
                            if !live.translate() {
                                clip_indices.clear();
                            }
                        }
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
                        204 if subtitle_name.is_some() => {
                            live.set_subtitles(None);
                            subtitle_name = None;
                            ghost.clear();
                            ahead = false;
                            notice = Some((Instant::now(), "Subtitles off".into()));
                        }
                        204 => match open_subtitles(bar) {
                            Ok(Some((name, cues))) => {
                                notice = Some((Instant::now(), format!("{} lines", cues.len())));
                                live.set_subtitles(Some(crate::cues::Lookahead::new(cues)));
                                subtitle_name = Some(name);
                            }
                            Ok(None) => {}
                            Err(e) => error(&e.to_string()),
                        },
                        203 => action = Action::Transcripts,
                        202 => action = Action::Home,
                        mode @ (200 | 201) => {
                            finish(&mut recorder);
                            menu.close();
                            live.stop();
                            clip_indices.clear();
                            level = 0.;
                            overlay = false;
                            focused = Control::None;
                            clear_key_events();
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
                    live.set_confirmed_only(confirmed);
                    paint::LiveCaption::warm(&reader);
                }
                if let Err(e) = bookmarks.refresh() {
                    error(&format!("Could not load bookmarks. {e}"))
                }
                notice = None;
                overlay = true;
                shortcut = register_shortcut();
                bar_hidden = false;
                focused = Control::None;
                clear_key_events();
                dirty = true;
                hide = false;
                review = None;
                review_id = None;
                shown = Row::default();
                shown_id = None;
                draft = false;
                ghost.clear();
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
                focused = Control::None;
                clear_key_events();
                if shortcut.take().is_some() {
                    UnregisterHotKey(bar, 1);
                }
                live.stop();
                clip_indices.clear();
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
            ghost.clear();
            changed = true;
        }
        let mut rect = zeroed();
        GetWindowRect(bar, &mut rect);
        let work = area(bar);
        let work_key = (work.left, work.top, work.right, work.bottom);
        let next_bar_width = paint::bar_width(work.right - work.left);
        if next_bar_width != bar_width {
            bar_width = next_bar_width;
            BAR_WIDTH.set(bar_width);
            menu.close();
            dirty = true;
            changed = true;
        }
        if work_key != last_work {
            last_work = work_key;
            changed = true;
        }
        if DRAG.get().is_none() {
            let (cx, cy) = clamp_bar(work, rect.left, rect.top);
            if cx != rect.left || cy != rect.top {
                rect.left = cx;
                rect.top = cy;
                SetWindowPos(
                    bar,
                    null_mut(),
                    cx,
                    cy,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                );
            }
        }
        let moved = rect.left != bx || rect.top != by;
        let mut cursor = zeroed();
        GetCursorPos(&mut cursor);
        let next = if !bar_hidden && WindowFromPoint(cursor) == bar {
            paint::control_at(bar_width, cursor.x - rect.left, cursor.y - rect.top)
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
            } else if hover == Control::Bookmark || focused == Control::Bookmark {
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
                .render_width(
                    state,
                    paint::BarStyle {
                        live: live.id() != 0,
                        hide,
                        recording: recorder.active().then(|| recorder.count()),
                        hover,
                        focus: focused,
                        bookmark: bookmark_state,
                    },
                    level,
                    bar_width,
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
            let active_width = WIDTH.min((r.right - r.left).max(1));
            current_cache.set_ghost(if review.is_none() { &ghost } else { "" });
            let has_live =
                !hide && (!row.0.is_empty() || (review.is_none() && !ghost.is_empty()));
            let en = if live.translate() { row.1.as_str() } else { "" };
            let mut live_h = 0;
            let mut live_slot_h = 0;
            let mut render_size = size;
            if has_live {
                let max_live_h = max_live_height(r, by);
                (render_size, live_h, live_slot_h) = current_cache.fit_size(
                    &reader,
                    &row.0,
                    en,
                    live.translate(),
                    active_width,
                    size,
                    max_live_h,
                );
            }
            let layout = overlay_layout(
                r,
                bx,
                by,
                live_h,
                live_slot_h,
                has_live,
                !hide && review.is_none(),
            );
            if let Some(sub_y) = layout.sub_y {
                let (image, _) =
                    current_cache.render(&reader, &row.0, en, layout.active_width, render_size);
                let alpha = if draft && review.is_none() { 218 } else { 255 };
                if image.height() > layout.sub_max_h {
                    image
                        .crop_bounded(layout.sub_max_h)
                        .show_alpha(sub, layout.x, sub_y, alpha);
                } else {
                    image.show_alpha(sub, layout.x, sub_y, alpha);
                }
                // Count only changed Japanese text actually sent to the live
                // window. Exclude menu interactions, review and hidden lines.
                if review.is_none() && click < 0 {
                    if let Some(input) = caption_input {
                        times.record(input.elapsed());
                    }
                }
            } else {
                ShowWindow(sub, SW_HIDE);
                current_cache = paint::LiveCaption::default();
            }
            if let Some(hist_y) = layout.hist_y {
                let skip = usize::from(shown_id.is_some() && shown_id == history.last_id());
                let limit = (layout.hist_h / 90 + 1) as usize;
                let mut rows: Vec<_> = history
                    .iter()
                    .rev()
                    .skip(skip)
                    .take(limit)
                    .cloned()
                    .collect();
                rows.reverse();
                if !live.translate() {
                    for row in &mut rows {
                        row.1.clear();
                    }
                }
                if rows.is_empty() {
                    ShowWindow(recent, SW_HIDE);
                    history_cache = None;
                } else {
                    let content_key = (rows, layout.active_width, layout.hist_h, size);
                    let need_render = history_cache
                        .as_ref()
                        .is_none_or(|(key, _, _): &(_, paint::Canvas, (i32, i32))| *key != content_key);
                    if need_render {
                        let canvas = sidebar.render(
                            &reader,
                            &content_key.0,
                            layout.active_width,
                            layout.hist_h,
                            size,
                        );
                        canvas.show(recent, layout.x, hist_y);
                        history_cache = Some((content_key, canvas, (layout.x, hist_y)));
                    } else if let Some((_, canvas, pos)) = history_cache.as_mut() {
                        if *pos != (layout.x, hist_y) {
                            canvas.show(recent, layout.x, hist_y);
                            *pos = (layout.x, hist_y);
                        }
                    }
                }
            } else {
                ShowWindow(recent, SW_HIDE);
                history_cache = None;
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
                    std::fs::write("work/kotobar-layout.txt", layout_log)?;
                    break 'outer;
                }
            }
        }
        if overlay_redrawn {
            menu.raise_if_open();
        }
        if !changed && !has_pending_keys() {
            let wait = overlay_timeout(
                Instant::now(),
                last,
                notice.as_ref().map(|(t, _)| *t),
                recorder.active(),
            );
            // Upcoming lines appear on time, not in response to an event.
            live.wait_input(if live.synced() { wait.min(80) } else { wait });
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
        BAR_WIDTH.set(WIDTH);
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

#[test]
fn narrow_toolbar_pointer_keyboard_and_wide_transitions() {
    let pack = |x: i32, y: i32| ((y as u16 as usize) << 16 | (x as u16 as usize)) as isize;
    unsafe {
        for width in [380, 420, 480, 560, 623] {
            BAR_WIDTH.set(width);
            let layout = paint::BarLayout::for_width(width);
            assert!(layout.compact);
            for control in FOCUS_ORDER {
                let b = layout.button_box(control).expect("compact button box");
                let (px, py) = b.center();
                let expected = control_center_x(control).expect("logical center");
                assert_eq!(paint::control_at(width, px, py), control);
                // Pointer down/up maps compact coordinates to existing logical control centers.
                handler(null_mut(), WM_LBUTTONDOWN, 0, pack(px, py));
                assert_eq!(CLICK.get(), -1);
                handler(null_mut(), WM_LBUTTONUP, 0, pack(px, py));
                let dispatched = CLICK.replace(-1);
                assert_eq!(dispatched, expected, "width={width} control={control:?}");
                assert_eq!(paint::control(dispatched), control);
                // Releasing on drag area cancels the click.
                handler(null_mut(), WM_LBUTTONDOWN, 0, pack(px, py));
                handler(null_mut(), WM_LBUTTONUP, 0, pack(24, 24));
                assert_eq!(CLICK.get(), -1);
            }
            // Drag area starts drag and does not click.
            handler(null_mut(), WM_LBUTTONDOWN, 0, pack(24, 24));
            assert_eq!(DRAG.get(), Some((24, 24)));
            handler(null_mut(), WM_LBUTTONUP, 0, pack(24, 24));
            assert_eq!(DRAG.get(), None);
            assert_eq!(CLICK.get(), -1);
            // Right-click Options and WM_CLOSE -> Home continue to work in compact mode.
            handler(null_mut(), WM_RBUTTONUP, 0, 0);
            assert_eq!(paint::control(CLICK.replace(-1)), paint::Control::Options);
            handler(null_mut(), WM_CLOSE, 0, 0);
            assert_eq!(paint::control(CLICK.replace(-1)), paint::Control::Home);
            // Keyboard End -> Enter activates rightmost Home control identically.
            clear_key_events();
            handler(null_mut(), WM_SETFOCUS, 0, 0);
            assert_eq!(handler(null_mut(), WM_KEYDOWN, VK_END as usize, 0), 0);
            assert_eq!(handler(null_mut(), WM_KEYDOWN, VK_RETURN as usize, 0), 0);
            let mut focused = paint::Control::None;
            let out = KEY_EVENTS.with_borrow_mut(|q| process_key_queue(q, &mut focused));
            assert_eq!(focused, paint::Control::Home);
            assert_eq!(out.click, control_center_x(paint::Control::Home));
            assert_eq!(paint::control(out.click.unwrap()), paint::Control::Home);
            handler(null_mut(), WM_KILLFOCUS, 0, 0);
            CLEAR_FOCUS.set(false);
        }

        // Transition back to wide desktop restores 624x54 hit geometry and clamping.
        BAR_WIDTH.set(WIDTH);
        for control in FOCUS_ORDER {
            let cx = control_center_x(control).unwrap();
            handler(null_mut(), WM_LBUTTONDOWN, 0, pack(cx, 27));
            handler(null_mut(), WM_LBUTTONUP, 0, pack(cx, 27));
            assert_eq!(CLICK.replace(-1), cx);
        }
    }

    // Negative narrow monitor -> wide monitor transition preserves clamping and 8px caption gap.
    let neg_narrow = RECT {
        left: -380,
        top: -800,
        right: 0,
        bottom: 0,
    };
    assert_eq!(clamp_bar(neg_narrow, -500, -900), (-380, -800));
    assert_eq!(
        clamp_bar(neg_narrow, 50, 50),
        (-380, -paint::COMPACT_BAR_HEIGHT)
    );
    let nn_top = overlay_layout(neg_narrow, -380, -776, 176, 176, true, true);
    assert_eq!(nn_top.active_width, 380);
    assert_eq!(nn_top.x, -380);
    assert!(!nn_top.above);
    assert_eq!(nn_top.sub_y, Some(-776 + paint::COMPACT_BAR_HEIGHT + 8));

    let nn_bot_by = -paint::COMPACT_BAR_HEIGHT - 12;
    let nn_bot = overlay_layout(neg_narrow, -380, nn_bot_by, 176, 176, true, true);
    assert!(nn_bot.above);
    assert_eq!(nn_bot.sub_y, Some(nn_bot_by - 8 - 176));

    // Transition back to wide monitor (e.g. dragged from -380..0 onto 0..1920).
    let wide = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    assert_eq!(
        clamp_bar(wide, 1800, 1020),
        (1920 - WIDTH, 1040 - paint::BAR_HEIGHT)
    );
    let wide_layout = overlay_layout(wide, 648, 24, 176, 176, true, true);
    assert_eq!(wide_layout.active_width, WIDTH);
    assert_eq!(wide_layout.sub_y, Some(24 + paint::BAR_HEIGHT + 8));
}

#[cfg(test)]
fn test_asset_dir() -> PathBuf {
    std::env::var_os("KOTOBAR_TEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app"))
}

#[test]
fn toolbar_keyboard_navigation_is_window_scoped() {
    assert_eq!(step_focus(paint::Control::None, 1), paint::Control::Listen);
    assert_eq!(step_focus(paint::Control::None, -1), paint::Control::Home);
    assert_eq!(step_focus(paint::Control::Listen, 1), paint::Control::Record);
    assert_eq!(step_focus(paint::Control::Home, 1), paint::Control::Listen);
    assert_eq!(step_focus(paint::Control::Listen, -1), paint::Control::Home);
    for control in FOCUS_ORDER {
        let cx = control_center_x(control).expect("interactive control center");
        assert_eq!(paint::control(cx), control);
    }
    unsafe {
        clear_key_events();
        BAR_FOCUSED.set(false);
        CLEAR_FOCUS.set(false);
        // Keys while unfocused are not captured.
        handler(null_mut(), WM_KEYDOWN, VK_RETURN as usize, 0);
        assert!(!has_pending_keys());

        handler(null_mut(), WM_SETFOCUS, 0, 0);
        assert!(BAR_FOCUSED.get());
        for vk in [
            VK_TAB,
            VK_LEFT,
            VK_RIGHT,
            VK_HOME,
            VK_END,
            VK_RETURN,
            VK_SPACE,
            VK_ESCAPE,
            VK_OEM_PLUS,
            VK_OEM_MINUS,
        ] {
            assert_eq!(handler(null_mut(), WM_KEYDOWN, vk as usize, 0), 0);
            let got = KEY_EVENTS.with_borrow_mut(|q| q.pop_front()).unwrap();
            assert_eq!((got & 0xffff) as u16, vk);
        }
        // Unrelated keys are not swallowed.
        handler(null_mut(), WM_KEYDOWN, b'A' as usize, 0);
        assert!(!has_pending_keys());

        // Suppress WM_KEYDOWN autorepeat (lParam bit 30) for Space/Enter only.
        for vk in [VK_SPACE, VK_RETURN] {
            assert_eq!(handler(null_mut(), WM_KEYDOWN, vk as usize, 1 << 30), 0);
            assert!(!has_pending_keys());
            assert_eq!(handler(null_mut(), WM_KEYDOWN, vk as usize, 0), 0);
            assert!(has_pending_keys());
            clear_key_events();
        }
        // Navigation/zoom autorepeat remains allowed.
        for vk in [VK_RIGHT, VK_OEM_PLUS] {
            assert_eq!(handler(null_mut(), WM_KEYDOWN, vk as usize, 1 << 30), 0);
            assert_eq!(
                (KEY_EVENTS.with_borrow_mut(|q| q.pop_front()).unwrap() & 0xffff) as u16,
                vk
            );
        }

        // Burst Tab -> Enter preserves order and activates Listen.
        assert_eq!(handler(null_mut(), WM_KEYDOWN, VK_TAB as usize, 0), 0);
        assert_eq!(handler(null_mut(), WM_KEYDOWN, VK_RETURN as usize, 0), 0);
        let mut focused = paint::Control::None;
        let out = KEY_EVENTS.with_borrow_mut(|q| process_key_queue(q, &mut focused));
        assert_eq!(focused, paint::Control::Listen);
        assert_eq!(out.click, control_center_x(paint::Control::Listen));
        assert!(out.dirty);
        assert!(!has_pending_keys());

        // Multi-activation burst (Tab -> Space -> Tab -> Enter) executes in order across ticks.
        focused = paint::Control::None;
        for vk in [VK_TAB, VK_SPACE, VK_TAB, VK_RETURN] {
            assert_eq!(handler(null_mut(), WM_KEYDOWN, vk as usize, 0), 0);
        }
        let first = KEY_EVENTS.with_borrow_mut(|q| process_key_queue(q, &mut focused));
        assert_eq!(focused, paint::Control::Listen);
        assert_eq!(first.click, control_center_x(paint::Control::Listen));
        assert!(has_pending_keys());
        let second = KEY_EVENTS.with_borrow_mut(|q| process_key_queue(q, &mut focused));
        assert_eq!(focused, paint::Control::Record);
        assert_eq!(second.click, control_center_x(paint::Control::Record));
        assert!(!has_pending_keys());

        // Focus loss clears queued keys and prevents stale activation.
        assert_eq!(handler(null_mut(), WM_KEYDOWN, VK_TAB as usize, 0), 0);
        assert_eq!(handler(null_mut(), WM_KEYDOWN, VK_RETURN as usize, 0), 0);
        assert!(has_pending_keys());
        handler(null_mut(), WM_KILLFOCUS, 0, 0);
        assert!(!BAR_FOCUSED.get());
        assert!(CLEAR_FOCUS.replace(false));
        assert!(!has_pending_keys());
        handler(null_mut(), WM_KEYDOWN, VK_SPACE as usize, 0);
        assert!(!has_pending_keys());

        // Mouse interactions clear pending keyboard actions and focus.
        handler(null_mut(), WM_SETFOCUS, 0, 0);
        for (msg, lparam) in [
            (WM_LBUTTONDOWN, (27 << 16) + 185),
            (WM_LBUTTONUP, (27 << 16) + 185),
            (WM_CAPTURECHANGED, 0),
            (WM_RBUTTONUP, 0),
        ] {
            assert_eq!(handler(null_mut(), WM_KEYDOWN, VK_TAB as usize, 0), 0);
            assert_eq!(handler(null_mut(), WM_KEYDOWN, VK_RETURN as usize, 0), 0);
            assert!(has_pending_keys());
            handler(null_mut(), msg, 0, lparam);
            assert!(!has_pending_keys(), "pending keys survived msg {msg}");
            CLICK.set(-1);
            CLEAR_FOCUS.set(false);
        }
        BAR_FOCUSED.set(false);
    }
}

#[test]
fn overlay_layout_stays_stable_during_draft_final_english_and_edges() {
    let assert_no_bar_overlap = |work: RECT, by: i32, layout: OverlayLayout, live_h: i32| {
        let bar_h = paint::bar_size(work.right - work.left).1;
        if let Some(sub_y) = layout.sub_y {
            let vis_h = live_h.min(layout.sub_max_h);
            assert!(layout.sub_max_h > 0 && vis_h > 0);
            assert!(sub_y >= work.top + 12, "sub_y {sub_y} above work top");
            assert!(
                sub_y + vis_h <= work.bottom - 12,
                "sub bottom {} exceeds work bottom {}",
                sub_y + vis_h,
                work.bottom - 12
            );
            if layout.above {
                assert!(
                    sub_y + vis_h <= by - 8,
                    "above caption {}..{} overlaps bar at {by}",
                    sub_y,
                    sub_y + vis_h
                );
            } else {
                assert!(
                    sub_y >= by + bar_h + 8,
                    "below caption {sub_y} overlaps bar at {by}..{}",
                    by + bar_h
                );
            }
        }
    };

    let work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    // Screen-edge clamping keeps the bar completely reachable inside the work area.
    assert_eq!(clamp_bar(work, -80, -30), (0, 0));
    assert_eq!(clamp_bar(work, 1800, 1020), (1920 - WIDTH, 1040 - paint::BAR_HEIGHT));
    let narrow = RECT {
        left: 100,
        top: 20,
        right: 520,
        bottom: 800,
    };
    assert_eq!(clamp_bar(narrow, 50, 10), (100, 20));
    assert_eq!(
        clamp_bar(narrow, 900, 900),
        (100, 800 - paint::COMPACT_BAR_HEIGHT)
    );

    // Top-docked bar: draft (no en, reserve 36) -> final (no en) -> English (1 line).
    let draft = overlay_layout(work, 648, 24, 140, 176, true, true);
    let final_no_en = overlay_layout(work, 648, 24, 140, 176, true, true);
    let with_en = overlay_layout(work, 648, 24, 176, 176, true, true);
    assert!(!draft.above);
    assert_eq!(draft.sub_y, Some(24 + paint::BAR_HEIGHT + 8));
    assert_eq!(draft, final_no_en);
    assert_eq!(draft, with_en);
    assert_no_bar_overlap(work, 24, with_en, 176);

    // Middle-placed bar on normal desktop: fits below without overlap.
    let mid_by = 480;
    let mid = overlay_layout(work, 648, mid_by, 176, 176, true, true);
    assert!(!mid.above);
    assert_eq!(mid.sub_y, Some(mid_by + paint::BAR_HEIGHT + 8));
    assert_no_bar_overlap(work, mid_by, mid, 176);

    // Bottom-docked bar: flips captions above without pushing the bar, and stays anchored.
    let bot_draft = overlay_layout(work, 648, 960, 140, 176, true, true);
    let bot_en = overlay_layout(work, 648, 960, 176, 176, true, true);
    assert!(bot_draft.above);
    assert_eq!(bot_draft.sub_y, Some(960 - 8 - 176));
    assert_eq!(bot_draft, bot_en);
    assert!(bot_draft.hist_y == Some(12) && bot_draft.hist_h > 90);
    assert_no_bar_overlap(work, 960, bot_en, 176);

    // Negative monitor offsets (left + above primary monitor).
    let neg = RECT {
        left: -1920,
        top: -1080,
        right: 0,
        bottom: -40,
    };
    assert_eq!(clamp_bar(neg, -2100, -1200), (-1920, -1080));
    assert_eq!(clamp_bar(neg, 100, 100), (-WIDTH, -40 - paint::BAR_HEIGHT));
    let neg_bot_by = -120;
    let neg_bot = overlay_layout(neg, -1280, neg_bot_by, 176, 176, true, true);
    assert!(neg_bot.above);
    assert_eq!(neg_bot.x, -1280);
    assert_eq!(neg_bot.sub_y, Some(neg_bot_by - 8 - 176));
    assert!(neg_bot.hist_y == Some(-1080 + 12) && neg_bot.hist_h > 90);
    assert_no_bar_overlap(neg, neg_bot_by, neg_bot, 176);

    let neg_mid_by = -590;
    let neg_mid = overlay_layout(neg, -1280, neg_mid_by, 176, 176, true, true);
    assert!(!neg_mid.above);
    assert_no_bar_overlap(neg, neg_mid_by, neg_mid, 176);

    // Oversize 469px narrow caption at vertical center of 800px tall viewport.
    let tall800 = RECT {
        left: 0,
        top: 0,
        right: 380,
        bottom: 800,
    };
    for center_by in [373, 390, 355] {
        let over = overlay_layout(tall800, 0, center_by, 469, 469, true, true);
        assert_eq!(over.active_width, 380);
        assert!(over.sub_y.is_some());
        assert!(over.sub_max_h < 469);
        assert_eq!(over.hist_y, None);
        assert_no_bar_overlap(tall800, center_by, over, 469);
    }

    // Extreme tiny viewport with no room on either side hides caption safely instead of overlapping.
    let tiny = RECT {
        left: 0,
        top: 0,
        right: 380,
        bottom: 70,
    };
    let none_layout = overlay_layout(tiny, 0, 8, 200, 200, true, true);
    assert_eq!(none_layout.sub_y, None);
    assert_eq!(none_layout.sub_max_h, 0);
}

#[test]
fn caption_fit_reserves_english_avoids_drag_rerenders_and_renders_composites() {
    unsafe {
        paint::init();
        let reader = Reader::open(&test_asset_dir()).unwrap();
        let jp = "あんたたち何してるの？";
        let en = "What are you guys doing?";
        let long_jp = "本当に毒殺騒ぎの黒幕は誰なんだろう、駅前の古い喫茶店で長い話を聞いていたのにまだ分からない。";
        let long_en = "I still wonder who was truly behind the poisoning commotion even after listening to a long story at the old coffee shop in front of the station.";

        // English slot is reserved during fitting so draft -> English picks the same render size.
        let mut probe = paint::LiveCaption::default();
        let (sz_full, h_base_23, slot_23) =
            probe.fit_size(&reader, jp, "", true, WIDTH, 23., 1000);
        let (_, h_en_23, _) = probe.fit_size(&reader, jp, en, true, WIDTH, 23., 1000);
        assert_eq!(sz_full, 23.);
        assert_eq!(slot_23, h_en_23);
        assert!(slot_23 > h_base_23);
        // Pick a tight max_h strictly between base Japanese height and Japanese+English height.
        let tight = h_base_23 + 4;
        let (sz_no_en, _, slot_no_en) = probe.fit_size(&reader, jp, "", true, WIDTH, 23., tight);
        let (sz_with_en, _, slot_with_en) = probe.fit_size(&reader, jp, en, true, WIDTH, 23., tight);
        assert_eq!(sz_no_en, sz_with_en);
        assert!(sz_no_en < 23., "should shrink before English arrives");
        assert!(slot_no_en <= tight && slot_with_en <= tight);

        // Drag ticks across positions with constant fitted size perform zero extra full renders.
        let mut drag_cache = paint::LiveCaption::default();
        let drag_work = RECT {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        };
        for tick in 0..20 {
            let by = 24 + tick * 2;
            let max_h = max_live_height(drag_work, by);
            let (rs, lh, lsh) =
                drag_cache.fit_size(&reader, long_jp, long_en, true, WIDTH, 29., max_h);
            let layout = overlay_layout(drag_work, 328, by, lh, lsh, true, false);
            let (img, _) = drag_cache.render(&reader, long_jp, long_en, layout.active_width, rs);
            assert_eq!(img.height(), lh);
        }
        // Only the initial JP + EN render happened across all 20 drag ticks.
        assert_eq!(drag_cache.full_renders, 2);

        // Oversize narrow caption at center of 800px viewport uses bounded crop without overlap.
        let narrow_work = RECT {
            left: 0,
            top: 0,
            right: 380,
            bottom: 800,
        };
        let mut over_cache = paint::LiveCaption::default();
        let center_by = 352;
        let (rs, lh, lsh) = over_cache.fit_size(
            &reader,
            long_jp,
            long_en,
            true,
            380,
            23.,
            max_live_height(narrow_work, center_by),
        );
        let over_layout = overlay_layout(narrow_work, 0, center_by, lh, lsh, true, true);
        let (img, _) = over_cache.render(&reader, long_jp, long_en, over_layout.active_width, rs);
        assert!(img.height() > over_layout.sub_max_h);
        let bounded = img.crop_bounded(over_layout.sub_max_h);
        assert_eq!(bounded.height(), over_layout.sub_max_h);
        let sub_y = over_layout.sub_y.unwrap();
        assert!(!over_layout.above);
        assert!(sub_y >= center_by + paint::COMPACT_BAR_HEIGHT + 8);
        assert!(sub_y + bounded.height() <= narrow_work.bottom - 12);

        // Export synthetic composite scenes (toolbar + captions + history) when preview requested.
        if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
            let dir = std::path::Path::new(&path);
            let mut meta = serde_json::Map::new();
            let hist_rows = vec![
                ("今日はとてもいい天気ですね。".to_owned(), "It's really nice weather today.".to_owned()),
            ];
            let scenes = [
                (
                    "composite-top-1280x720",
                    RECT { left: 0, top: 0, right: 1280, bottom: 720 },
                    328,
                    24,
                    jp,
                    en,
                    23.0f32,
                    true,
                    paint::Control::Home,
                ),
                (
                    "composite-bottom-1280x720",
                    RECT { left: 0, top: 0, right: 1280, bottom: 720 },
                    328,
                    642,
                    jp,
                    en,
                    23.0f32,
                    true,
                    paint::Control::None,
                ),
                (
                    "composite-narrow-top-380x800",
                    RECT { left: 0, top: 0, right: 380, bottom: 800 },
                    0,
                    24,
                    jp,
                    en,
                    23.0f32,
                    true,
                    paint::Control::Home,
                ),
                (
                    "composite-middle-oversize-380x800",
                    RECT { left: 0, top: 0, right: 380, bottom: 800 },
                    0,
                    352,
                    long_jp,
                    long_en,
                    23.0f32,
                    true,
                    paint::Control::Home,
                ),
                (
                    "composite-middle-above-oversize-380x800",
                    RECT { left: 0, top: 0, right: 380, bottom: 800 },
                    0,
                    373,
                    long_jp,
                    long_en,
                    23.0f32,
                    true,
                    paint::Control::Options,
                ),
                (
                    "composite-negative-1280x720",
                    RECT { left: -1280, top: -720, right: 0, bottom: 0 },
                    -952,
                    -78,
                    jp,
                    en,
                    23.0f32,
                    true,
                    paint::Control::Listen,
                ),
                (
                    "composite-negative-narrow-380x800",
                    RECT { left: -380, top: -800, right: 0, bottom: 0 },
                    -380,
                    -108,
                    jp,
                    en,
                    23.0f32,
                    true,
                    paint::Control::Home,
                ),
            ];
            for (name, work, bx, by, line_jp, line_en, req_size, show_hist, focus) in scenes {
                let vw = work.right - work.left;
                let vh = work.bottom - work.top;
                let (bx, by) = clamp_bar(work, bx, by);
                let active_width = WIDTH.min(vw.max(1));
                let mut cap = paint::LiveCaption::default();
                let (rs, lh, lsh) = cap.fit_size(
                    &reader,
                    line_jp,
                    line_en,
                    true,
                    active_width,
                    req_size,
                    max_live_height(work, by),
                );
                let layout = overlay_layout(work, bx, by, lh, lsh, true, show_hist);
                let scene = paint::Canvas::new(vw, vh);
                scene.background(0xff141a22);
                let bar = paint::player_bar_for_width(
                    "Listening",
                    true,
                    false,
                    0.45,
                    Some(4),
                    paint::Control::None,
                    focus,
                    Some(false),
                    paint::bar_width(vw),
                );
                scene.composite_over(&bar, bx - work.left, by - work.top, 255);
                if let Some(sub_y) = layout.sub_y {
                    let (img, _) =
                        cap.render(&reader, line_jp, line_en, layout.active_width, rs);
                    if img.height() > layout.sub_max_h {
                        let cropped = img.crop_bounded(layout.sub_max_h);
                        scene.composite_over(&cropped, layout.x - work.left, sub_y - work.top, 255);
                    } else {
                        scene.composite_over(img, layout.x - work.left, sub_y - work.top, 255);
                    }
                }
                if let Some(hist_y) = layout.hist_y {
                    let mut sb = paint::Sidebar::default();
                    let sb_img = sb.render(&reader, &hist_rows, layout.active_width, layout.hist_h, req_size);
                    scene.composite_over(&sb_img, layout.x - work.left, hist_y - work.top, 255);
                }
                scene.export(dir.join(format!("{name}.raw"))).unwrap();
                meta.insert(
                    name.to_owned(),
                    serde_json::json!({ "w": vw, "h": vh, "kind": "composite", "alpha": 255 }),
                );
            }
            std::fs::write(
                dir.join("composite-meta.json"),
                serde_json::to_string_pretty(&meta).unwrap(),
            )
            .unwrap();
        }
    }
}
