use crate::{
    paint::{self, wide, Canvas},
    reading::{Reader, Word},
};
use std::{
    cell::Cell,
    collections::HashSet,
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};

const W: i32 = 574;
const H: i32 = 482;
const INK: u32 = 0xff172d38;
const GREEN: u32 = 0xff126857;
const DIM: u32 = 0xff465961;
const BG: u32 = 0xfffffaf0;
const BUTTON: u32 = 0xffeee9dd;
const CORAL: u32 = 0xffcc402f;
type Row = (String, String);
type Phrase = (Vec<Word>, String);
fn samples() -> Vec<Phrase> {
    [
        (
            "Let's take the train.",
            "電車|でんしゃ|densha|train に|に|ni|onto 乗ろう|のろう|norō|let’s_ride",
        ),
        (
            "The sea is beautiful.",
            "海|うみ|umi|sea が|が|ga|subject_marker きれい|きれい|kirei|beautiful",
        ),
        (
            "I like Japan.",
            "日本|にほん|nihon|Japan が|が|ga|subject_marker 好き|すき|suki|like",
        ),
        (
            "Let’s go home together.",
            "一緒に|いっしょに|issho_ni|together 帰ろう|かえろう|kaerō|let’s_go_home",
        ),
        (
            "Where’s the station?",
            "駅|えき|eki|station は|は|wa|topic_marker どこ|どこ|doko|where",
        ),
        (
            "I’ll see you tomorrow.",
            "また|また|mata|again 明日|あした|ashita|tomorrow",
        ),
    ]
    .into_iter()
    .map(|(en, s)| {
        (
            s.split_whitespace()
                .map(|v| {
                    v.split('|')
                        .map(|x| x.replace('_', " "))
                        .collect::<Vec<_>>()
                        .try_into()
                        .unwrap()
                })
                .collect(),
            en.to_owned(),
        )
    })
    .collect()
}
fn shuffle<T>(items: &mut [T]) {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    for i in (1..items.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        items.swap(i, seed as usize % (i + 1))
    }
}
#[derive(Default)]
struct Book {
    lines: Vec<Phrase>,
    page: usize,
    practice: bool,
    kana: bool,
    deck: Vec<(usize, Word)>,
    pos: usize,
    missed: Vec<(usize, Word)>,
    choices: Vec<String>,
    pick: Option<usize>,
}
impl Book {
    fn field(&self) -> usize {
        if self.kana {
            1
        } else {
            3
        }
    }
    fn restart(&mut self, retry: bool) {
        let f = self.field();
        let mut seen = HashSet::new();
        self.deck = if retry {
            std::mem::take(&mut self.missed)
        } else {
            self.lines
                .iter()
                .enumerate()
                .flat_map(|(i, (ws, _))| ws.iter().map(move |w| (i, w)))
                .filter(|(_, w)| {
                    !w[f].trim().is_empty()
                        && w[0] != w[f]
                        && w[0]
                            .chars()
                            .any(|c| matches!(c,'ぁ'..='ヿ'|'一'..='鿿'|'々'))
                        && seen.insert(w[0].clone())
                })
                .map(|(i, w)| (i, w.clone()))
                .collect()
        };
        shuffle(&mut self.deck);
        self.deck.truncate(15);
        self.pos = 0;
        self.missed.clear();
        self.prepare()
    }
    fn prepare(&mut self) {
        self.pick = None;
        self.choices.clear();
        let Some((_, word)) = self.deck.get(self.pos) else {
            return;
        };
        let f = self.field();
        let mut choices = vec![word[f].clone()];
        let mut pool: Vec<_> = self
            .lines
            .iter()
            .flat_map(|(ws, _)| ws.iter().map(|w| w[f].clone()))
            .collect();
        shuffle(&mut pool);
        for other in pool.into_iter().chain(
            samples()
                .into_iter()
                .flat_map(|(ws, _)| ws.into_iter().map(move |w| w[f].clone())),
        ) {
            if !other.is_empty() && !choices.contains(&other) {
                choices.push(other)
            }
            if choices.len() == 4 {
                break;
            }
        }
        shuffle(&mut choices);
        self.choices = choices;
    }
    fn answer(&mut self, n: usize) {
        if self.pick.is_some() || n >= self.choices.len() {
            return;
        }
        let entry = &self.deck[self.pos];
        if self.choices[n] != entry.1[self.field()] {
            self.missed.push(entry.clone())
        }
        self.pick = Some(n)
    }
    fn click(&mut self, x: i32, y: i32) {
        if (12..51).contains(&y) {
            if (186..280).contains(&x) {
                self.practice = false
            }
            if (286..402).contains(&x) {
                self.practice = true
            }
            return;
        }
        if !self.practice {
            if (411..461).contains(&y) {
                if (22..167).contains(&x) {
                    self.page = (self.page + self.lines.len() - 1) % self.lines.len()
                }
                if (407..552).contains(&x) {
                    self.page = (self.page + 1) % self.lines.len()
                }
                if (200..374).contains(&x) {
                    self.practice = true
                }
            }
            return;
        }
        if (64..104).contains(&y) && (392..552).contains(&x) {
            self.kana = !self.kana;
            self.restart(false);
            return;
        }
        if self.pos == self.deck.len() {
            if (411..461).contains(&y) {
                if (22..235).contains(&x) {
                    self.restart(false)
                } else if x >= 310 && x <= 552 && !self.missed.is_empty() {
                    self.restart(true)
                }
            }
            return;
        }
        for i in 0..4 {
            let a = 24 + 268 * (i % 2);
            let b = 213 + 60 * (i / 2);
            if (a..a + 258).contains(&x) && (b..b + 50).contains(&y) {
                self.answer(i as usize);
                return;
            }
        }
        if (411..461).contains(&y) {
            if (22..213).contains(&x) {
                self.page = self.deck[self.pos].0;
                self.practice = false
            }
            if (367..552).contains(&x) && self.pick.is_some() {
                self.pos += 1;
                self.prepare()
            }
        }
    }
}
thread_local! {static HOME:Cell<bool>=const{Cell::new(false)};static HIT:Cell<Option<(i32,i32)>>=const{Cell::new(None)};}
unsafe extern "system" fn handler(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_CLOSE => {
            HIT.set(Some((541, 30)));
            0
        }
        WM_KEYDOWN if w == 27 => {
            HIT.set(Some((541, 30)));
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
            if y < 56 && x < 460 && HOME.get() {
                SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            } else if y < 54 && x >= 520 {
                HIT.set(Some((541, 30)));
            } else {
                HIT.set(Some((x, y)))
            }
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
pub struct Study {
    hwnd: HWND,
    pub archive: crate::archive::Archive,
    pub record: bool,
    home_view: bool,
    cards_view: bool,
    revealed: bool,
    library: bool,
    links: Vec<usize>,
    book: Book,
    sample: bool,
    source: Vec<Row>,
}
pub enum Action {
    None,
    Launch,
    Home,
    Quit,
}
impl Study {
    pub unsafe fn home(&mut self, area: RECT) {
        self.archive.stop();
        self.home_view = true;
        self.record = false;
        let x = area.left + (area.right - area.left - W).max(0) / 2;
        let y = area.top + (area.bottom - area.top - H).max(0) / 2;
        self.draw().show(self.hwnd, x, y);
        SetForegroundWindow(self.hwnd);
    }
    unsafe fn dashboard(&self) -> Canvas {
        let c = Canvas::paper(W, H);
        c.background(BG);
        c.brand(25., 17., 38., 0.);
        c.left("Kiku", 73., 35., 27., INK, true);
        c.pill(146., 23., 64., 25., 0xffd9efe3);
        c.text("BETA", 178., 35., 11., GREEN, true, false);
        c.text("−", 493., 33., 23., DIM, false, false);
        c.text("×", 541., 33., 24., INK, false, false);
        c.coast(282, 60);
        c.left("Live captions", 25., 106., 32., INK, true);
        c.left("Learn Japanese as you watch.", 26., 142., 16., DIM, false);
        c.pill(25., 168., 170., 43., 0xffaa3327);
        c.pill(25., 165., 170., 43., CORAL);
        c.text("Launch bar   →", 110., 186., 16., 0xffffffff, true, false);
        for (x, title, subtitle, fill, accent) in [
            (
                24.,
                "Flashcards",
                "Flip a card or take a quiz.",
                0xffffe3b4,
                0xff92551a,
            ),
            (
                294.,
                "Revision",
                "Read and replay captions.",
                0xffd9efe3,
                GREEN,
            ),
        ] {
            c.rounded(x, 234., 256., 116., 19., fill);
            if x < 100. {
                c.rounded(x + 23., 249., 23., 16., 4., accent);
                c.rounded(x + 18., 254., 23., 16., 4., fill);
                c.rounded(x + 19., 255., 21., 14., 3., accent);
                c.rounded(x + 21., 257., 17., 10., 2., fill);
            } else {
                for (i, h) in [8., 16., 23., 13., 8.].iter().enumerate() {
                    c.rounded(x + 20. + i as f32 * 5., 260. - h / 2., 3., *h, 1.4, accent);
                }
            }
            c.text("↗", x + 225., 260., 20., INK, true, false);
            c.left(title, x + 20., 292., 23., INK, true);
            c.left(subtitle, x + 20., 323., 15., INK, false);
        }
        c.rounded(24., 364., 526., 94., 18., 0xffe5dfd1);
        c.rounded(25., 365., 524., 92., 17., 0xfffffefa);
        c.left("Save audio for revision", 44., 391., 17., INK, true);
        c.text(
            &format!("{} saved", self.archive.clips.len()),
            390.,
            391.,
            14.,
            DIM,
            false,
            false,
        );
        c.pill(
            451.,
            376.,
            78.,
            30.,
            if self.record { GREEN } else { 0xffeae6db },
        );
        c.pill(
            if self.record { 503. } else { 455. },
            380.,
            22.,
            22.,
            0xffffffff,
        );
        c.text(
            if self.record { "ON" } else { "OFF" },
            if self.record { 477. } else { 501. },
            391.,
            12.,
            if self.record { 0xffffffff } else { INK },
            true,
            false,
        );
        c.left(
            "Keep short clips on this PC while listening.",
            44.,
            419.,
            14.,
            DIM,
            false,
        );
        c.left(
            "Clips may include sound from other apps.",
            44.,
            439.,
            14.,
            DIM,
            false,
        );
        c
    }
    fn saved(&mut self, r: &Reader) {
        let rows: Vec<_> = self
            .archive
            .clips
            .iter()
            .map(|(_, row)| row.clone())
            .collect();
        self.load(r, &rows, false);
        self.library = !self.sample;
    }
    fn source_next(&mut self, r: &Reader, history: &[Row]) {
        if self.library && !history.is_empty() {
            self.load(r, history, false)
        } else if !self.sample {
            self.load(r, history, true)
        } else if !self.archive.clips.is_empty() {
            self.saved(r)
        } else if !history.is_empty() {
            self.load(r, history, false)
        }
    }
    fn card(&self) -> Option<&(usize, Word)> {
        self.book.deck.get(self.book.pos)
    }
    unsafe fn cards(&self, c: &Canvas) {
        let b = &self.book;
        let text = |s: &str, x: f32, y: f32, z: f32, col| {
            let w = c.text(s, -1000., -100., z, 0, true, true);
            c.text(s, x, y, z * (484. / w.max(1.)).min(1.), col, true, true);
        };
        let button = |s: &str, x: f32, w: f32, col| {
            c.pill(
                x,
                411.,
                w,
                50.,
                if col == GREEN { 0xffdf4534 } else { BUTTON },
            );
            c.text(
                s,
                x + w / 2.,
                436.,
                16.,
                if col == BUTTON { INK } else { BG },
                true,
                false,
            );
        };
        if let Some((_, w)) = self.card() {
            text(
                &format!("Card {} of {}", b.pos + 1, b.deck.len()),
                450.,
                84.,
                16.,
                DIM,
            );
            c.rounded(30., 129., 514., 260., 20., 0xffefc995);
            c.rounded(30., 124., 514., 260., 20., 0xffffe3b4);
            c.pill(53., 145., 468., 5., 0xfff5cd92);
            c.pill(
                53.,
                145.,
                (468. * (b.pos + 1) as f32 / b.deck.len() as f32).max(5.),
                5.,
                CORAL,
            );
            text(
                &w[0],
                287.,
                if self.revealed { 184. } else { 233. },
                44.,
                INK,
            );
            if self.revealed {
                text(&format!("{}    {}", w[1], w[2]), 287., 257., 22., GREEN);
                text(&w[3], 287., 321., 22., CORAL);
                button("Study again", 24., 166., BUTTON);
                button("Read phrase", 204., 166., BUTTON);
                button("Got it", 384., 166., GREEN);
            } else {
                text("Recall the reading and meaning", 287., 322., 17., DIM);
                button("Show answer", 175., 224., GREEN);
            }
        } else if b.deck.is_empty() {
            text("No words with meanings yet", 287., 224., 25., INK);
            button("Use samples", 175., 224., GREEN);
        } else {
            text(
                &format!("{} of {} remembered", b.pos - b.missed.len(), b.pos),
                287.,
                232.,
                32.,
                GREEN,
            );
            button("New deck", 24., 210., BUTTON);
            if !b.missed.is_empty() {
                button("Retry missed", 310., 240., GREEN)
            }
        }
    }
    fn card_click(&mut self, r: &Reader, x: i32, y: i32) {
        let b = &mut self.book;
        if b.pos == b.deck.len() {
            if (411..461).contains(&y) {
                if b.deck.is_empty() {
                    self.load(r, &[], true)
                } else if (24..234).contains(&x) {
                    b.restart(false)
                } else if (310..550).contains(&x) && !b.missed.is_empty() {
                    b.restart(true)
                }
            }
        } else if !self.revealed {
            if ((411..461).contains(&y) && (175..399).contains(&x))
                || ((124..384).contains(&y) && (30..544).contains(&x))
            {
                self.revealed = true
            }
        } else if (411..461).contains(&y) {
            if (204..370).contains(&x) {
                b.page = b.deck[b.pos].0;
                self.cards_view = false
            } else if (24..190).contains(&x) || (384..550).contains(&x) {
                if x < 190 {
                    b.missed.push(b.deck[b.pos].clone())
                }
                b.pos += 1;
                b.prepare();
                self.revealed = false;
            }
        }
    }

    pub unsafe fn new() -> anyhow::Result<Self> {
        let name = wide("KikuStudyWindow");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(handler);
        wc.lpszClassName = name.as_ptr();
        wc.hInstance = GetModuleHandleW(null());
        wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            name.as_ptr(),
            wide("Kiku").as_ptr(),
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
        anyhow::ensure!(!hwnd.is_null(), "Could not open Kiku Study");
        Ok(Self {
            hwnd,
            archive: crate::archive::Archive::open().unwrap_or_default(),
            record: false,
            home_view: false,
            cards_view: false,
            revealed: false,
            library: false,
            links: vec![],
            book: Book::default(),
            sample: false,
            source: vec![],
        })
    }
    fn load(&mut self, r: &Reader, history: &[Row], sample: bool) {
        self.library = false;
        self.links.clear();
        self.revealed = false;
        self.source = history.to_vec();
        self.sample = sample || history.is_empty();
        let mut lines = vec![];
        if !self.sample {
            for (index, (jp, en)) in history.iter().enumerate().rev() {
                let ws = r.words(jp);
                for group in ws.chunks(6) {
                    self.links.push(index);
                    lines.push((group.to_vec(), en.clone()))
                }
            }
        }
        if lines.is_empty() {
            self.sample = true;
            lines = samples()
        }
        self.book = Book {
            lines,
            practice: self.book.practice,
            ..Default::default()
        };
        self.book.restart(false)
    }
    pub unsafe fn open(&mut self, r: &Reader, history: &[Row], practice: bool, area: RECT) {
        self.home_view = false;
        self.cards_view = false;
        if !self.archive.clips.is_empty() {
            self.saved(r)
        } else if self.library || self.book.lines.is_empty() || self.source != history {
            self.load(r, history, false)
        }
        self.book.practice = practice;
        let x = area.left + (area.right - area.left - W).max(0) / 2;
        let y = area.top + (area.bottom - area.top - H).max(0) / 2;
        self.draw().show(self.hwnd, x, y);
        SetForegroundWindow(self.hwnd);
    }
    pub unsafe fn poll(&mut self, r: &Reader, history: &[Row]) -> Action {
        let Some((x, y)) = HIT.take() else {
            return Action::None;
        };
        if IsWindowVisible(self.hwnd) == 0 {
            return Action::None;
        }
        if y < 55 && x >= 520 {
            return if self.home_view {
                Action::Quit
            } else {
                Action::Home
            };
        }
        if self.home_view {
            if y < 55 && x >= 465 {
                ShowWindow(self.hwnd, SW_MINIMIZE);
                return Action::None;
            }
            if (24..550).contains(&x) {
                if (76..220).contains(&y) {
                    self.archive.stop();
                    ShowWindow(self.hwnd, SW_HIDE);
                    return Action::Launch;
                }
                if (364..458).contains(&y) {
                    self.record = !self.record
                }
                if (234..350).contains(&y) {
                    self.home_view = false;
                    self.cards_view = x < 287;
                    self.revealed = false;
                    if !self.archive.clips.is_empty() {
                        self.saved(r)
                    } else {
                        self.load(r, history, false)
                    }
                    self.book.practice = false;
                }
            }
        } else if y < 56 {
            if (10..115).contains(&x) {
                return Action::Home;
            }
            if (125..241).contains(&x) {
                self.cards_view = false;
                self.book.practice = false
            }
            if (248..365).contains(&x) {
                if !self.cards_view {
                    self.book.kana = false;
                    self.book.restart(false);
                    self.revealed = false
                }
                self.cards_view = true;
                self.book.practice = false
            }
            if (373..480).contains(&x) {
                if self.cards_view {
                    self.book.restart(false)
                }
                self.cards_view = false;
                self.book.practice = true
            }
        } else if (65..104).contains(&y) && (22..181).contains(&x) {
            if history.is_empty() && self.archive.clips.is_empty() {
                MessageBoxW(self.hwnd,wide("Launch the bar and click Listen to collect captions. Enable Save audio on Home to keep clips.").as_ptr(),wide("Sample phrases").as_ptr(),MB_OK|MB_ICONINFORMATION);
            } else {
                self.source_next(r, history)
            }
        } else if self.cards_view {
            self.card_click(r, x, y)
        } else if self.library
            && !self.book.practice
            && (65..104).contains(&y)
            && (190..385).contains(&x)
        {
            let index = self.links[self.book.page];
            if x < 288 {
                if let Err(e) = self.archive.play(index) {
                    crate::ui::error(&e.to_string())
                }
            } else if x >= 297
                && MessageBoxW(
                    self.hwnd,
                    wide("Delete this saved recording and its caption from this PC?").as_ptr(),
                    wide("Kiku revision").as_ptr(),
                    MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                ) == IDYES
            {
                let old = self.book.page;
                match self.archive.delete(index) {
                    Ok(()) => {
                        self.saved(r);
                        self.book.page = old.min(self.book.lines.len() - 1)
                    }
                    Err(e) => crate::ui::error(&e.to_string()),
                }
            }
        } else if self.book.practice
            && self.book.deck.is_empty()
            && (411..461).contains(&y)
            && (22..235).contains(&x)
        {
            self.load(r, history, true)
        } else {
            self.book.click(x, y)
        }
        let mut rect = zeroed();
        GetWindowRect(self.hwnd, &mut rect);
        self.draw().show(self.hwnd, rect.left, rect.top);
        Action::None
    }

    unsafe fn draw(&self) -> Canvas {
        HOME.set(self.home_view);
        if self.home_view {
            return self.dashboard();
        }
        let b = &self.book;
        let c = Canvas::paper(W, H);
        c.background(BG);
        let label = |s: &str, x: f32, y: f32, size: f32, color, max: f32| {
            let width = c.text(s, -5000., -100., size, 0, true, true);
            c.text(
                s,
                x,
                y,
                size * (max / width.max(1.)).min(1.),
                color,
                true,
                true,
            );
        };
        let btn = |s: &str, x: f32, y: f32, w: f32, h: f32, color| {
            let fill = if y < 55. && color == GREEN {
                INK
            } else if y >= 410. && color == GREEN {
                0xffdf4534
            } else if y == 65. && color == BUTTON {
                0xffd9efe3
            } else {
                color
            };
            c.pill(x, y, w, h, fill);
            let width = c.text(s, -5000., -100., 16., 0, true, true);
            let size = 16. * ((w - 22.) / width.max(1.)).min(1.);
            c.text(
                s,
                x + w / 2.,
                y + h / 2.,
                size,
                if color == BUTTON { INK } else { BG },
                true,
                false,
            );
        };
        btn("‹ Home", 12., 12., 102., 39., BUTTON);
        btn(
            "Revision",
            125.,
            12.,
            116.,
            39.,
            if !self.cards_view && !b.practice {
                GREEN
            } else {
                BUTTON
            },
        );
        btn(
            "Flashcards",
            248.,
            12.,
            117.,
            39.,
            if self.cards_view { GREEN } else { BUTTON },
        );
        btn(
            "Quiz",
            373.,
            12.,
            107.,
            39.,
            if b.practice { GREEN } else { BUTTON },
        );
        label("×", 545., 31., 24., INK, 30.);
        btn(
            if self.library {
                "Saved  ⇄"
            } else if self.sample {
                "Samples  ⇄"
            } else {
                "My captions  ⇄"
            },
            22.,
            65.,
            159.,
            38.,
            BUTTON,
        );
        if self.cards_view {
            self.cards(&c);
            return c;
        }
        if !b.practice {
            if self.library {
                btn("Replay", 190., 65., 98., 38., GREEN);
                btn("Delete", 297., 65., 88., 38., BUTTON);
            }
            label(
                &format!("Phrase {} of {}", b.page + 1, b.lines.len()),
                474.,
                84.,
                16.,
                DIM,
                156.,
            );
            let (ws, en) = &b.lines[b.page];
            let (card, _) = paint::themed_captions(ws, en, 520, 22., true);
            c.rounded(18., 116., 538., 282., 20., 0xffe0dbd1);
            c.rounded(19., 117., 536., 280., 19., 0xffffffff);
            c.study_card(&card);
            btn("Previous", 22., 411., 145., 50., BUTTON);
            btn("Quiz", 200., 411., 174., 50., GREEN);
            btn("Next", 407., 411., 145., 50., BUTTON);
        } else {
            btn(
                if b.kana {
                    "Hiragana  ⇄"
                } else {
                    "Meaning  ⇄"
                },
                392.,
                65.,
                160.,
                38.,
                BUTTON,
            );
            let total = b.deck.len();
            if let Some((_, word)) = b.deck.get(b.pos) {
                let score = b.pos + usize::from(b.pick.is_some()) - b.missed.len();
                label(
                    &format!("{} / {}    ·    {} correct", b.pos + 1, total, score),
                    286.,
                    84.,
                    15.,
                    DIM,
                    188.,
                );
                label(
                    if b.kana {
                        "Choose the hiragana reading"
                    } else {
                        "Choose the English meaning"
                    },
                    287.,
                    131.,
                    16.,
                    DIM,
                    500.,
                );
                label(&word[0], 287., 173., 36., INK, 510.);
                let answer = &word[b.field()];
                for (i, s) in b.choices.iter().enumerate() {
                    let color = if b.pick.is_some() && s == answer {
                        GREEN
                    } else if b.pick == Some(i) {
                        CORAL
                    } else {
                        BUTTON
                    };
                    btn(
                        s,
                        24. + 268. * (i % 2) as f32,
                        213. + 60. * (i / 2) as f32,
                        258.,
                        50.,
                        color,
                    )
                }
                if let Some(n) = b.pick {
                    let ok = &b.choices[n] == answer;
                    label(
                        if ok {
                            "Correct!"
                        } else {
                            "Review the answer in green"
                        },
                        287.,
                        349.,
                        17.,
                        if ok { GREEN } else { CORAL },
                        518.,
                    );
                    label(
                        &format!("{}    ·    {}    ·    {}", word[1], word[2], word[3]),
                        287.,
                        380.,
                        18.,
                        INK,
                        526.,
                    );
                }
                btn("Read this phrase", 22., 411., 191., 50., BUTTON);
                if b.pick.is_some() {
                    btn(
                        if b.pos + 1 == total {
                            "See results"
                        } else {
                            "Next word"
                        },
                        367.,
                        411.,
                        185.,
                        50.,
                        GREEN,
                    )
                }
            } else if total == 0 {
                label("No words for this quiz yet", 287., 187., 26., INK, 515.);
                label(
                    "Try the other quiz, switch to samples, or listen longer.",
                    287.,
                    248.,
                    18.,
                    DIM,
                    530.,
                );
                btn("Use samples", 22., 411., 213., 50., BUTTON)
            } else {
                label(
                    &format!("{} of {} correct", total - b.missed.len(), total),
                    287.,
                    190.,
                    37.,
                    GREEN,
                    510.,
                );
                label(
                    if b.missed.is_empty() {
                        "Every word correct. Nice work!"
                    } else {
                        "Try the missed words again at your own pace."
                    },
                    287.,
                    253.,
                    18.,
                    INK,
                    520.,
                );
                btn("New round", 22., 411., 213., 50., BUTTON);
                if !b.missed.is_empty() {
                    btn("Retry missed words", 310., 411., 242., 50., GREEN)
                }
            }
        }
        c
    }
}
impl Drop for Study {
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
    fn practice_round() {
        let mut b = Book {
            lines: samples(),
            practice: true,
            ..Default::default()
        };
        b.restart(false);
        assert_eq!(b.deck.len(), 15);
        let original = b.deck[0].clone();
        for i in 0..15 {
            let w = &b.deck[i].1;
            assert_eq!(b.choices.iter().collect::<HashSet<_>>().len(), 4);
            let n = b
                .choices
                .iter()
                .position(|s| (s == &w[3]) == (i != 0))
                .unwrap();
            b.answer(n);
            b.answer(n);
            b.click(55, 429);
            assert!(!b.practice);
            assert_eq!(b.page, b.deck[i].0);
            b.click(320, 35);
            b.click(490, 430);
        }
        assert_eq!(b.missed.len(), 1);
        b.click(420, 435);
        assert_eq!(b.deck, vec![original]);
        b.click(435, 75);
        assert!(b.kana);
        assert!(b.deck.iter().all(|(_, w)| w[0] != w[1]));
    }
    #[test]
    fn history_and_render() {
        unsafe {
            paint::init();
            let r = Reader::open(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app"))
                .unwrap();
            let mut study = Study::new().unwrap();
            study.archive = Default::default();
            let testfile = std::env::temp_dir().join(format!(
                "kiku-silent-{}-{}.kiku",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let testrow = (
                "電車に乗ろう".to_string(),
                "Let's take the train.".to_string(),
            );
            let mut bytes = serde_json::to_vec(&testrow).unwrap();
            bytes.push(10);
            bytes.extend([0u8; 6400]);
            std::fs::write(&testfile, bytes).unwrap();
            study.archive.clips.push((testfile, testrow));
            study.saved(&r);
            assert!(study.library);
            assert_eq!(study.links[0], 0);
            assert_eq!(study.book.lines[0].1, "Let's take the train.");
            if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                paint::toolbar("Ready", false, false, 0.)
                    .export(std::path::Path::new(&path).join("newbar.raw"))
                    .unwrap();
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("saved.raw"))
                    .unwrap();
                study.archive.play(0).unwrap();
            }
            study.archive.delete(0).unwrap();
            let bounds = RECT {
                left: -10000,
                top: -10000,
                right: -9000,
                bottom: -9000,
            };
            study.home(bounds);
            assert!(!study.record);
            HIT.set(Some((499, 384)));
            study.poll(&r, &[]);
            assert!(study.record);
            HIT.set(Some((115, 175)));
            assert!(matches!(study.poll(&r, &[]), Action::Launch));
            assert_eq!(IsWindowVisible(study.hwnd), 0);
            study.home(bounds);
            assert!(!study.record);
            HIT.set(Some((95, 280)));
            study.poll(&r, &[]);
            assert!(study.cards_view);
            study.card_click(&r, 210, 434);
            assert!(study.revealed);
            study.card_click(&r, 77, 434);
            assert_eq!(study.book.missed.len(), 1);
            assert_eq!(study.book.pos, 1);
            study.cards_view = false;
            study.load(
                &r,
                &[("日本語を勉強します".into(), "I study Japanese.".into())],
                false,
            );
            assert!(!study.sample);
            assert!(!study.book.deck.is_empty());
            study.draw().show(study.hwnd, -10000, -10000);
            assert_ne!(IsWindowVisible(study.hwnd), 0);
            SendMessageW(study.hwnd, WM_LBUTTONDOWN, 0, (30 << 16) + 410);
            study.poll(&r, &[]);
            assert!(study.book.practice);
            study.load(&r, &[], true);
            for (i, name) in ["read", "practice", "home", "flashcards"]
                .iter()
                .enumerate()
            {
                study.home_view = i == 2;
                study.cards_view = i == 3;
                study.book.practice = i == 1;
                if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                    study
                        .draw()
                        .export(std::path::Path::new(&path).join(format!("{}.raw", name)))
                        .unwrap()
                }
            }
        }
    }
}
