use crate::paint::{wide, Canvas};
use std::{
    cell::Cell,
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture, SetFocus},
        WindowsAndMessaging::*,
    },
};

const W: i32 = 384;
const H: i32 = 550;
const PAPER: u32 = 0xfff8f8f5;
const INK: u32 = 0xff172d38;
const TEAL: u32 = 0xff126857;
const DIM: u32 = 0xff6a777b;
const ROW: u32 = 0xffe8efeb;
const RECENT: i32 = -100;
thread_local! {
    static POINTER:Cell<Option<(i32,i32)>>=const{Cell::new(None)};
    static CLICK:Cell<Option<(i32,i32)>>=const{Cell::new(None)};
    static KEY:Cell<u32>=const{Cell::new(0)};
    static DISMISS:Cell<bool>=const{Cell::new(false)};
}
unsafe extern "system" fn handler(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            POINTER.set(Some((l as i16 as i32, (l >> 16) as i16 as i32)));
            0
        }
        WM_LBUTTONUP => {
            CLICK.set(Some((l as i16 as i32, (l >> 16) as i16 as i32)));
            0
        }
        WM_RBUTTONUP | WM_CLOSE => {
            DISMISS.set(true);
            0
        }
        WM_KEYDOWN => {
            KEY.set(w as u32);
            0
        }
        WM_ACTIVATE if w & 0xffff == WA_INACTIVE as usize => {
            DISMISS.set(true);
            0
        }
        WM_CAPTURECHANGED => {
            if l as HWND != hwnd {
                DISMISS.set(true);
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}
struct Item {
    id: i32,
    label: String,
    hint: String,
    y: i32,
    toggle: Option<bool>,
    enabled: bool,
}
impl Item {
    fn new(id: i32, label: &str, y: i32) -> Self {
        Self {
            id,
            label: label.to_string(),
            hint: String::new(),
            y,
            toggle: None,
            enabled: true,
        }
    }
}
pub struct Menu {
    hwnd: HWND,
    items: Vec<Item>,
    history: Vec<(usize, String)>,
    hovered: Option<usize>,
    recent: bool,
    english: bool,
    confirmed: bool,
    can_copy: bool,
    reviewing: bool,
    shortcut: Option<String>,
    timing: String,
    x: i32,
    y: i32,
}
impl Menu {
    pub unsafe fn new() -> anyhow::Result<Self> {
        let name = wide("KikuOptions");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(handler);
        wc.lpszClassName = name.as_ptr();
        wc.hInstance = GetModuleHandleW(null());
        wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            name.as_ptr(),
            wide("Kiku viewing options").as_ptr(),
            WS_POPUP,
            0,
            0,
            W,
            H,
            null_mut(),
            null_mut(),
            wc.hInstance,
            null(),
        );
        anyhow::ensure!(!hwnd.is_null(), "Could not create Kiku options");
        Ok(Self {
            hwnd,
            items: vec![],
            history: vec![],
            hovered: None,
            recent: false,
            english: false,
            confirmed: false,
            can_copy: false,
            reviewing: false,
            shortcut: None,
            timing: String::new(),
            x: 0,
            y: 0,
        })
    }
    fn rebuild(&mut self) {
        self.items.clear();
        if self.recent {
            self.items.push(Item::new(RECENT, "←  Viewing options", 18));
            for (n, (index, text)) in self.history.iter().enumerate() {
                let mut item = Item::new(*index as i32 + 10, text, 90 + n as i32 * 34);
                item.hint = format!("{:02}", n + 1);
                self.items.push(item);
            }
        } else {
            let mut english = Item::new(1, "English translation", 66);
            english.toggle = Some(self.english);
            let mut confirmed = Item::new(8, "Confirmed captions only", 106);
            confirmed.toggle = Some(self.confirmed);
            self.items.extend([english, confirmed]);
            for (id, label, y) in [
                (202, "Home", 184),
                (203, "Saved transcripts", 222),
                (200, "Revision", 260),
                (201, "Quiz", 298),
                (2, "Copy caption", 352),
                (3, "Return to live captions", 390),
                (6, "Hide toolbar", 428),
                (RECENT, "Recent captions", 466),
            ] {
                let mut item = Item::new(id, label, y);
                if id == 2 {
                    item.enabled = self.can_copy;
                }
                if id == 3 {
                    item.enabled = self.reviewing;
                }
                if id == 6 {
                    item.enabled = self.shortcut.is_some();
                    item.hint = self
                        .shortcut
                        .clone()
                        .unwrap_or_else(|| "Unavailable".into());
                }
                if id == RECENT {
                    item.hint = format!("{}  →", self.history.len());
                }
                self.items.push(item);
            }
        }
        self.hovered = None;
    }
    pub unsafe fn toggle(
        &mut self,
        bar: HWND,
        history: &[(String, String)],
        english: bool,
        shortcut: Option<&str>,
        timing: String,
        confirmed: bool,
        can_copy: bool,
        reviewing: bool,
    ) {
        if IsWindowVisible(self.hwnd) != 0 {
            self.close();
            return;
        }
        self.history = history
            .iter()
            .enumerate()
            .rev()
            .take(12)
            .map(|(i, r)| (i, r.0.clone()))
            .collect();
        self.english = english;
        self.confirmed = confirmed;
        self.can_copy = can_copy;
        self.reviewing = reviewing;
        self.shortcut = shortcut.map(str::to_string);
        self.timing = timing;
        self.recent = false;
        self.rebuild();
        let mut rect: RECT = zeroed();
        GetWindowRect(bar, &mut rect);
        let mut monitor: MONITORINFO = zeroed();
        monitor.cbSize = std::mem::size_of::<MONITORINFO>() as _;
        GetMonitorInfoW(
            MonitorFromWindow(bar, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        );
        let work = monitor.rcWork;
        self.x = (rect.right - W).clamp(work.left, (work.right - W).max(work.left));
        self.y = if rect.bottom + H + 6 <= work.bottom {
            rect.bottom + 6
        } else {
            (rect.top - H - 6).max(work.top)
        };
        POINTER.set(None);
        CLICK.set(None);
        KEY.set(0);
        DISMISS.set(false);
        self.draw().show(self.hwnd, self.x, self.y);
        SetForegroundWindow(self.hwnd);
        SetFocus(self.hwnd);
        SetCapture(self.hwnd);
        DISMISS.set(false);
    }
    pub unsafe fn close(&mut self) {
        ShowWindow(self.hwnd, SW_HIDE);
        if GetCapture() == self.hwnd {
            ReleaseCapture();
        }
        POINTER.set(None);
        CLICK.set(None);
        KEY.set(0);
        DISMISS.set(false);
    }
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.items
            .iter()
            .position(|r| r.enabled && (14..W - 14).contains(&x) && (r.y..r.y + 36).contains(&y))
    }
    fn move_selection(&mut self, down: bool) {
        let choices: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.enabled.then_some(i))
            .collect();
        if choices.is_empty() {
            return;
        }
        let position = self
            .hovered
            .and_then(|i| choices.iter().position(|n| *n == i));
        self.hovered = Some(
            choices[match position {
                Some(i) if down => (i + 1) % choices.len(),
                Some(i) => (i + choices.len() - 1) % choices.len(),
                None if down => 0,
                None => choices.len() - 1,
            }],
        );
    }
    unsafe fn choose(&mut self, index: usize) -> Option<i32> {
        let id = self.items[index].id;
        if id == RECENT {
            self.recent = !self.recent;
            self.rebuild();
            self.draw().show(self.hwnd, self.x, self.y);
            None
        } else {
            self.close();
            Some(id)
        }
    }
    pub unsafe fn raise_if_open(&self) {
        if IsWindowVisible(self.hwnd) != 0 {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
    pub unsafe fn poll(&mut self) -> Option<i32> {
        if IsWindowVisible(self.hwnd) == 0 {
            return None;
        }
        if DISMISS.replace(false) {
            self.close();
            return None;
        }
        if let Some((x, y)) = CLICK.take() {
            if !(0..W).contains(&x) || !(0..H).contains(&y) {
                self.close();
                return None;
            }
            if let Some(index) = self.hit(x, y) {
                return self.choose(index);
            }
        }
        let mut dirty = false;
        match KEY.replace(0) {
            27 => {
                self.close();
                return None;
            }
            38 => {
                self.move_selection(false);
                dirty = true
            }
            40 => {
                self.move_selection(true);
                dirty = true
            }
            37 if self.recent => {
                self.recent = false;
                self.rebuild();
                dirty = true
            }
            13 | 32 => {
                if let Some(index) = self.hovered {
                    return self.choose(index);
                }
            }
            _ => {}
        }
        if let Some((x, y)) = POINTER.take() {
            let next = self.hit(x, y);
            if next != self.hovered {
                self.hovered = next;
                dirty = true
            }
        }
        if dirty {
            self.draw().show(self.hwnd, self.x, self.y);
        }
        None
    }
    unsafe fn draw(&self) -> Canvas {
        let c = Canvas::paper(W, H);
        c.rounded(0., 3., W as f32, H as f32 - 3., 18., 0x38203239);
        c.rounded(1., 0., W as f32 - 2., H as f32 - 6., 17., 0xffdfe4df);
        c.rounded(2., 1., W as f32 - 4., H as f32 - 8., 16., PAPER);
        if self.recent {
            c.left("RECENT CAPTIONS", 25., 76., 10., DIM, true);
            if self.history.is_empty() {
                c.left(
                    "Your next conversation starts here.",
                    25.,
                    145.,
                    17.,
                    INK,
                    true,
                );
                c.left(
                    "Click Listen to collect Japanese captions.",
                    25.,
                    179.,
                    13.,
                    DIM,
                    false,
                );
            }
        } else {
            c.left("Viewing options", 25., 31., 20., INK, true);
            c.left("CAPTIONS", 25., 54., 9., DIM, true);
            c.rounded(24., 154., 336., 1., 0.5, 0xffe0e5e0);
            c.left("YOUR WORKSPACE", 25., 171., 9., DIM, true);
            c.rounded(24., 340., 336., 1., 0.5, 0xffe0e5e0);
        }
        for (index, r) in self.items.iter().enumerate() {
            if self.hovered == Some(index) {
                c.rounded(14., r.y as f32, 356., 36., 9., ROW);
            }
            let color = if r.enabled { INK } else { DIM };
            let limit = if r.toggle.is_some() {
                262.
            } else if !r.hint.is_empty() {
                if self.recent {
                    286.
                } else {
                    218.
                }
            } else {
                318.
            };
            let mut title = r.label.clone();
            while c.text(&title, -5000., 0., 14., 0, true, true) > limit {
                title.pop();
                if title.is_empty() {
                    break;
                }
            }
            if title != r.label {
                title.push('…')
            }
            if !self.recent {
                use crate::paint::Icon::*;
                let icon = match r.id {
                    1 => Chat,
                    8 => Check,
                    202 => Home,
                    203 => File,
                    200 => Book,
                    201 => Quiz,
                    2 => Copy,
                    3 => Audio,
                    6 => Eye,
                    _ => Clock,
                };
                c.icon(
                    icon,
                    35.,
                    r.y as f32 + 18.,
                    17.,
                    if r.enabled { 0xff126857 } else { DIM },
                );
            }
            c.left(
                &title,
                if self.recent { 26. } else { 56. },
                r.y as f32 + 18.,
                14.,
                color,
                !self.recent || index == 0,
            );
            if let Some(on) = r.toggle {
                c.pill(
                    314.,
                    r.y as f32 + 8.,
                    43.,
                    21.,
                    if on { TEAL } else { 0xffdce2dd },
                );
                c.pill(
                    if on { 338. } else { 317. },
                    r.y as f32 + 11.,
                    15.,
                    15.,
                    0xffffffff,
                );
            }
            if !r.hint.is_empty() {
                let width = c.text(&r.hint, 0., 0., 11., 0, false, false);
                c.left(&r.hint, 357. - width, r.y as f32 + 18., 11., DIM, false);
            }
        }
        c.rounded(24., 511., 336., 1., 0.5, 0xffe0e5e0);
        let timing = self
            .timing
            .replace("Caption processing · ", "")
            .replace("Caption processing", "")
            .replace(" median · ", " median / ");
        let mut status = timing;
        while c.text(&status, 0., 0., 10., 0, false, false) > 330. {
            status.pop();
        }
        c.left(&status, 26., 529., 10., DIM, false);
        c
    }
}
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            self.close();
            DestroyWindow(self.hwnd);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigation_and_render() {
        unsafe {
            crate::paint::init();
            let mut m = Menu::new().unwrap();
            m.shortcut = Some("Ctrl+Alt+K".into());
            m.english = true;
            m.history = vec![(3, "今日はいい天気ですね。".into())];
            m.timing = "Caption processing · 23 ms median · 12 updates".into();
            m.rebuild();
            assert_eq!(m.hit(50, 75), Some(0));
            m.move_selection(true);
            assert_eq!(m.hovered, Some(0));
            m.move_selection(false);
            assert_eq!(m.hovered, Some(m.items.len() - 1));
            assert!(m.items.iter().any(|r| r.id == 203));
            if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                m.draw()
                    .export(std::path::Path::new(&path).join("menu.raw"))
                    .unwrap();
            }
            assert_eq!(m.hit(55, 370), None);
            assert_eq!(m.hit(55, 408), None);
            m.can_copy = true;
            m.reviewing = true;
            m.rebuild();
            for (y, id) in [
                (84, 1),
                (124, 8),
                (202, 202),
                (240, 203),
                (278, 200),
                (316, 201),
                (370, 2),
                (408, 3),
                (446, 6),
                (484, RECENT),
            ] {
                let index = m.hit(60, y).unwrap();
                assert_eq!(m.items[index].id, id);
            }
            m.recent = true;
            m.rebuild();
            assert_eq!(m.items[1].id, 13);
            assert_eq!(m.hit(45, 99), Some(1));
        }
    }
}
