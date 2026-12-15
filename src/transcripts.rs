use crate::{
    paint::{self, wide, Canvas},
    reading::Reader,
};
use anyhow::{ensure, Context, Result};
use std::{
    cell::Cell,
    fs::{self, OpenOptions},
    io::Write,
    mem::zeroed,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};
type Row = (String, String);
const W: i32 = 650;
const H: i32 = 570;
const PAPER: u32 = 0xfff8f8f5;
const INK: u32 = 0xff172d38;
const TEAL: u32 = 0xff126857;
const DIM: u32 = 0xff62747a;
const LINE: u32 = 0xffe2e7e3;
#[repr(C)]
#[derive(Default)]
struct LocalTime {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millis: u16,
}
#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut LocalTime);
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        h: HWND,
        op: *const u16,
        file: *const u16,
        args: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}
fn folder() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("LOCALAPPDATA").context("Windows local storage is unavailable")?,
    )
    .join("Kiku")
    .join("Transcripts"))
}
fn local_name() -> String {
    let mut t = LocalTime::default();
    unsafe { GetLocalTime(&mut t) }
    format!(
        "{:04}-{:02}-{:02}  {:02}.{:02}.{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}
fn clean(s: &str) -> String {
    s.replace(['\r', '\n', '\t'], " ")
}
#[derive(Clone)]
struct Entry {
    at: u64,
    jp: String,
    en: String,
    hira: String,
    romaji: String,
    gloss: String,
}
fn elapsed(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
fn serialize(title: &str, entries: &[Entry]) -> String {
    let mut out=format!("Kiku transcript\nSession\t{}\nSaved locally on this PC. Captions may contain recognition or translation errors.\n",title);
    for e in entries {
        out.push_str(&format!(
            "\n[{}]\nJapanese\t{}\nHiragana\t{}\nRomaji\t{}\nWord meanings\t{}\nEnglish\t{}\n",
            elapsed(e.at),
            clean(&e.jp),
            clean(&e.hira),
            clean(&e.romaji),
            clean(&e.gloss),
            clean(&e.en)
        ));
    }
    out
}
fn parse(text: &str) -> Result<(String, Vec<Row>)> {
    ensure!(
        text.starts_with("Kiku transcript\n"),
        "This file is not a Kiku transcript"
    );
    let mut title = String::new();
    let mut rows = vec![];
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("Session\t") {
            title = v.to_owned()
        }
        if let Some(v) = line.strip_prefix("Japanese\t") {
            rows.push((v.to_owned(), String::new()))
        }
        if let Some(v) = line.strip_prefix("English\t") {
            if let Some(row) = rows.last_mut() {
                row.1 = v.to_owned()
            }
        }
    }
    Ok((title, rows))
}
fn atomic_write(path: &Path, text: &str) -> Result<()> {
    let temp = path.with_extension("tmp");
    let result = (|| -> Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .truncate(true)
            .create(true)
            .open(&temp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        ensure!(
            unsafe {
                MoveFileExW(
                    wide(&temp.to_string_lossy()).as_ptr(),
                    wide(&path.to_string_lossy()).as_ptr(),
                    1 | 8,
                )
            } != 0,
            "Could not save transcript: {}",
            std::io::Error::last_os_error()
        );
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
#[derive(Default)]
pub struct Recorder {
    path: Option<PathBuf>,
    started: Option<Instant>,
    title: String,
    entries: Vec<Entry>,
}
impl Recorder {
    fn start_at(&mut self, root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        let title = local_name();
        let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path = root.join(format!(
            "{}-{id}.txt",
            title.replace("  ", "_").replace(' ', "")
        ));
        atomic_write(&path, &serialize(&title, &[]))?;
        self.path = Some(path);
        self.title = title;
        self.entries.clear();
        self.started = Some(Instant::now());
        Ok(())
    }
    pub fn start(&mut self) -> Result<()> {
        if self.active() {
            return Ok(());
        }
        self.start_at(&folder()?)
    }
    pub fn stop(&mut self) {
        self.started = None;
        if let Some(path) = self.path.take() {
            if self.entries.is_empty() {
                let _ = fs::remove_file(path);
            }
        }
    }
    pub fn active(&self) -> bool {
        self.started.is_some()
    }
    pub fn count(&self) -> usize {
        self.entries.len()
    }
    pub fn push(&mut self, due: Instant, jp: &str, en: &str, reader: &Reader) -> Result<()> {
        let Some(start) = self.started else {
            return Ok(());
        };
        if due < start || jp.trim().is_empty() {
            return Ok(());
        }
        let words = reader.words(jp);
        let line = |j: usize| {
            words
                .iter()
                .map(|w| w[j].as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        self.entries.push(Entry {
            at: due.duration_since(start).as_millis() as u64,
            jp: jp.into(),
            en: en.into(),
            hira: line(1),
            romaji: line(2),
            gloss: line(3),
        });
        if let Err(error) = self.flush() {
            self.entries.pop();
            return Err(error);
        }
        Ok(())
    }
    pub fn translate(&mut self, jp: &str, en: &str) -> Result<()> {
        if !self.active() || en.trim().is_empty() {
            return Ok(());
        }
        if let Some(i) = self.entries.iter().rposition(|e| e.jp == jp) {
            let old = std::mem::replace(&mut self.entries[i].en, en.into());
            if let Err(e) = self.flush() {
                self.entries[i].en = old;
                return Err(e);
            }
        }
        Ok(())
    }
    fn flush(&self) -> Result<()> {
        if let Some(path) = &self.path {
            atomic_write(path, &serialize(&self.title, &self.entries))?
        }
        Ok(())
    }
}
struct Session {
    path: PathBuf,
    title: String,
    rows: Vec<Row>,
}
fn scan(root: &Path) -> Result<Vec<Session>> {
    if !root.exists() {
        return Ok(vec![]);
    }
    let mut sessions = vec![];
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.extension().and_then(|v| v.to_str()) != Some("txt") {
            continue;
        }
        let metadata = fs::metadata(&path)?;
        if metadata.len() > 30_000_000 {
            continue;
        }
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok((title, rows)) = parse(&text) {
                sessions.push(Session { path, title, rows })
            }
        }
    }
    sessions.sort_by(|a, b| b.path.cmp(&a.path));
    Ok(sessions)
}
thread_local! {
 static HIT:Cell<Option<(i32,i32)>>=const{Cell::new(None)};
 static KEY:Cell<u32>=const{Cell::new(0)};
 static HOVER:Cell<Option<(i32,i32)>>=const{Cell::new(None)};
}
unsafe extern "system" fn handler(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let x = l as i16 as i32;
    let y = (l >> 16) as i16 as i32;
    match m {
        WM_CLOSE => {
            HIT.set(Some((35, 30)));
            0
        }
        WM_KEYDOWN => {
            KEY.set(w as u32);
            0
        }
        WM_MOUSEWHEEL => {
            KEY.set(if ((w >> 16) as i16) > 0 { 0x21 } else { 0x22 });
            0
        }
        WM_MOUSEMOVE => {
            HOVER.set(Some((x, y)));
            0
        }
        WM_LBUTTONDOWN => {
            if y < 64 && x > 105 && x < 555 {
                SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            } else {
                HIT.set(Some((x, y)))
            }
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
pub struct Library {
    hwnd: HWND,
    sessions: Vec<Session>,
    page: usize,
    selected: usize,
    error: String,
    hover: Option<(i32, i32)>,
}
impl Library {
    pub unsafe fn new() -> Result<Self> {
        let name = wide("KikuTranscriptLibrary");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(handler);
        wc.hInstance = GetModuleHandleW(null());
        wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
        wc.hIcon = paint::app_icon();
        wc.lpszClassName = name.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            name.as_ptr(),
            wide("Kiku transcripts").as_ptr(),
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
        ensure!(!hwnd.is_null(), "Could not create transcript library");
        Ok(Self {
            hwnd,
            sessions: vec![],
            page: 0,
            selected: 0,
            error: String::new(),
            hover: None,
        })
    }
    fn refresh(&mut self) {
        match folder().and_then(|p| scan(&p)) {
            Ok(s) => {
                self.sessions = s;
                self.error.clear()
            }
            Err(e) => self.error = e.to_string(),
        }
        self.selected = self.selected.min(self.sessions.len().saturating_sub(1));
        self.page = self.page.min(self.pages() - 1)
    }
    fn pages(&self) -> usize {
        self.sessions.len().div_ceil(4).max(1)
    }
    pub unsafe fn open(&mut self, area: RECT) {
        self.refresh();
        self.draw().show(
            self.hwnd,
            area.left + (area.right - area.left - W).max(0) / 2,
            area.top + (area.bottom - area.top - H).max(0) / 2,
        );
        SetForegroundWindow(self.hwnd);
    }
    pub unsafe fn poll(&mut self) -> Option<Vec<Row>> {
        if IsWindowVisible(self.hwnd) == 0 {
            HIT.take();
            KEY.take();
            return None;
        }
        let mut changed = false;
        if let Some(point) = HOVER.take() {
            if self.hover != Some(point) {
                self.hover = Some(point);
                changed = true
            }
        }
        let key = KEY.replace(0);
        let hit = HIT.take();
        if key == 27 || hit.is_some_and(|(x, y)| y < 61 && (x < 105 || x > 590)) {
            ShowWindow(self.hwnd, SW_HIDE);
            return Some(vec![]);
        }
        if key == 0x21 {
            self.page = self.page.saturating_sub(1);
            self.selected = self.page * 4;
            changed = true
        }
        if key == 0x22 {
            self.page = (self.page + 1).min(self.pages() - 1);
            self.selected = self.page * 4;
            changed = true
        }
        if key == 38 && self.selected > 0 {
            self.selected -= 1;
            self.page = self.selected / 4;
            changed = true
        }
        if key == 40 && self.selected + 1 < self.sessions.len() {
            self.selected += 1;
            self.page = self.selected / 4;
            changed = true
        }
        if let Some((x, y)) = hit {
            if (84..110).contains(&y) && x > 515 {
                self.refresh();
                changed = true
            }
            for i in 0..4 {
                let n = self.page * 4 + i;
                if n < self.sessions.len()
                    && (24..626).contains(&x)
                    && (126 + i as i32 * 80..198 + i as i32 * 80).contains(&y)
                {
                    self.selected = n;
                    changed = true
                }
            }
            if (516..555).contains(&y) && x < 130 {
                self.page = self.page.saturating_sub(1);
                self.selected = self.page * 4;
                changed = true
            }
            if (516..555).contains(&y) && x > 520 {
                self.page = (self.page + 1).min(self.pages() - 1);
                self.selected = self.page * 4;
                changed = true
            }
        }
        let open = key == 13
            || hit.is_some_and(|(x, y)| (468..508).contains(&y) && (24..264).contains(&x));
        let view = hit.is_some_and(|(x, y)| (468..508).contains(&y) && (280..450).contains(&x));
        let delete = key == 46
            || hit.is_some_and(|(x, y)| (468..508).contains(&y) && (467..626).contains(&x));
        if let Some(session) = self.sessions.get(self.selected) {
            if open && !session.rows.is_empty() {
                let rows = session.rows.clone();
                ShowWindow(self.hwnd, SW_HIDE);
                return Some(rows);
            }
            if view {
                if ShellExecuteW(
                    self.hwnd,
                    wide("open").as_ptr(),
                    wide(&session.path.to_string_lossy()).as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                ) <= 32
                {
                    self.error="Could not open the text file. Find it in LocalAppData / Kiku / Transcripts.".into();
                    changed = true
                }
            }
            if delete
                && MessageBoxW(
                    self.hwnd,
                    wide("Delete this saved transcript from this PC? This cannot be undone.")
                        .as_ptr(),
                    wide("Delete transcript").as_ptr(),
                    MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                ) == IDYES
            {
                match fs::remove_file(&session.path) {
                    Ok(()) => self.refresh(),
                    Err(e) => self.error = e.to_string(),
                }
                changed = true
            }
        }
        if changed {
            let mut r = zeroed();
            GetWindowRect(self.hwnd, &mut r);
            self.draw().show(self.hwnd, r.left, r.top);
        }
        None
    }
    unsafe fn draw(&self) -> Canvas {
        let c = Canvas::paper(W, H);
        c.background(PAPER);
        c.left("‹ Home", 25., 31., 15., INK, true);
        c.left("Kiku", 115., 31., 20., INK, true);
        c.text("×", 615., 31., 22., INK, false, false);
        c.rounded(24., 61., 602., 1., 0.5, LINE);
        c.left("Transcripts", 24., 94., 29., INK, true);
        c.text("Refresh", 579., 95., 13., TEAL, true, false);
        let text = if self.error.is_empty() {
            format!(
                "{} saved session{} · Stored only on this PC",
                self.sessions.len(),
                if self.sessions.len() == 1 { "" } else { "s" }
            )
        } else {
            "Unable to update the library. Check your storage permissions.".into()
        };
        c.left(&text, 25., 114., 12., DIM, false);
        if self.sessions.is_empty() {
            c.rounded(248., 191., 154., 117., 23., 0xffe8eeeb);
            for i in 0..4 {
                c.rounded(
                    277.,
                    214. + i as f32 * 17.,
                    if i == 3 { 65. } else { 96. },
                    4.,
                    2.,
                    0xff9aada5,
                );
            }
            c.text(
                "Your next session starts on the bar",
                325.,
                349.,
                22.,
                INK,
                true,
                false,
            );
            c.text(
                "Press Record while listening to keep a transcript here.",
                325.,
                382.,
                15.,
                DIM,
                false,
                false,
            );
        } else {
            for (i, s) in self.sessions.iter().skip(self.page * 4).take(4).enumerate() {
                let y = 126. + 80. * i as f32;
                let selected = self.page * 4 + i == self.selected;
                let hovered = self.hover.is_some_and(|(x, hy)| {
                    (24..626).contains(&x) && (y as i32..y as i32 + 72).contains(&hy)
                });
                c.rounded(
                    24.,
                    y,
                    602.,
                    72.,
                    12.,
                    if selected {
                        0xffdcece5
                    } else if hovered {
                        0xffeef1ed
                    } else {
                        0xffffffff
                    },
                );
                c.rounded(
                    39.,
                    y + 17.,
                    35.,
                    38.,
                    7.,
                    if selected { TEAL } else { 0xffe7eeea },
                );
                for line in 0..3 {
                    c.rounded(
                        47.,
                        y + 28. + line as f32 * 6.,
                        19.,
                        2.,
                        1.,
                        if selected { 0xffffffff } else { TEAL },
                    )
                }
                c.left(&s.title.replace('.', ":"), 89., y + 26., 16., INK, true);
                let preview = if s.rows.is_empty() {
                    "No confirmed captions captured".into()
                } else {
                    format!(
                        "{} caption{}  ·  {}",
                        s.rows.len(),
                        if s.rows.len() == 1 { "" } else { "s" },
                        s.rows[0].0.chars().take(37).collect::<String>()
                    )
                };
                let width = c.text(&preview, -1000., -1000., 13., 0, false, true);
                c.text(
                    &preview,
                    89. + width.min(485.) / 2.,
                    y + 51.,
                    13. * (485. / width.max(1.)).min(1.),
                    DIM,
                    false,
                    true,
                );
            }
            let ready = self
                .sessions
                .get(self.selected)
                .is_some_and(|s| !s.rows.is_empty());
            button(
                &c,
                "Open for revision",
                24.,
                468.,
                240.,
                40.,
                if ready { TEAL } else { LINE },
                if ready { 0xffffffff } else { DIM },
            );
            button(
                &c,
                "View text file ↗",
                280.,
                468.,
                170.,
                40.,
                0xffe8eeea,
                INK,
            );
            button(&c, "Delete", 467., 468., 159., 40., 0xfff1e7e4, 0xffb33d31);
        }
        if self.page > 0 {
            c.left("← Previous", 26., 535., 14., INK, true)
        }
        c.text(
            &format!("{} / {}", self.page + 1, self.pages()),
            325.,
            535.,
            13.,
            DIM,
            false,
            false,
        );
        if self.page + 1 < self.pages() {
            c.text("Next →", 579., 535., 14., INK, true, false);
        }
        c
    }
}
unsafe fn button(c: &Canvas, s: &str, x: f32, y: f32, w: f32, h: f32, bg: u32, fg: u32) {
    c.rounded(x, y, w, h, 12., bg);
    c.text(s, x + w / 2., y + h / 2., 14., fg, true, false);
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recorded_session_roundtrip() {
        let root = std::env::temp_dir().join(format!(
            "kiku-transcripts-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let r = Reader::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
        let mut recorder = Recorder::default();
        recorder.start_at(&root).unwrap();
        recorder.stop();
        assert!(scan(&root).unwrap().is_empty());
        let prior = Instant::now();
        recorder.start_at(&root).unwrap();
        assert!(recorder.active());
        recorder.push(prior, "海", "sea", &r).unwrap();
        assert_eq!(recorder.count(), 0);
        recorder.push(Instant::now(), "海がきれい", "", &r).unwrap();
        recorder
            .translate("海がきれい", "The sea is beautiful.")
            .unwrap();
        recorder.stop();
        recorder.push(Instant::now(), "日本", "Japan", &r).unwrap();
        assert_eq!(recorder.count(), 1);
        let sessions = scan(&root).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].rows[0],
            ("海がきれい".into(), "The sea is beautiful.".into())
        );
        let contents = fs::read_to_string(&sessions[0].path).unwrap();
        assert!(contents.contains("Hiragana\t"));
        assert!(contents.contains("Romaji\t"));
        assert!(contents.contains("[00:00:"));
        fs::remove_file(&sessions[0].path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn library_render() {
        unsafe {
            paint::init();
            let mut lib = Library::new().unwrap();
            lib.sessions = vec![Session {
                path: PathBuf::from("sample.txt"),
                title: "2026-12-15  20.30.00".into(),
                rows: vec![("海がきれい".into(), "The sea is beautiful.".into())],
            }];
            if let Ok(p) = std::env::var("KIKU_STUDY_PREVIEW") {
                lib.draw()
                    .export(Path::new(&p).join("transcripts.raw"))
                    .unwrap()
            }
            assert_eq!(lib.pages(), 1);
        }
    }
}
