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
const BG: u32 = 0xfff8f8f5;
const BUTTON: u32 = 0xffecefeb;
const CORAL: u32 = 0xffdf493e;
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
    shuffle_prefix(items, items.len())
}
// Partial Fisher-Yates: a uniform sample without copying the entire pool.
fn shuffle_prefix<T>(items: &mut [T], count: usize) {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    for i in 0..count.min(items.len().saturating_sub(1)) {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        items.swap(i, i + seed as usize % (items.len() - i))
    }
}
#[derive(Default)]
struct Book {
    schedule: Option<crate::schedule::Schedule>,
    due: usize,
    lines: Vec<Phrase>,
    page: usize,
    practice: bool,
    card_context: bool,
    quiz_context: bool,
    kana: bool,
    deck: Vec<(usize, Word)>,
    pos: usize,
    missed: Vec<(usize, Word)>,
    card_deck: bool,
    // Rows are immutable until the Book is replaced. Store one location per
    // distinct answer, separately for readings and meanings.
    pools: [Vec<(usize, usize)>; 2],
    choices: Vec<String>,
    pick: Option<usize>,
}
fn eligible(word: &Word, field: usize) -> bool {
    !word[field].trim().is_empty()
        && word[0] != word[field]
        && word[0]
            .chars()
            .any(|c| matches!(c,'ぁ'..='ヿ'|'一'..='鿿'|'々'))
}
fn bookmark_count(
    reader: &Reader,
    rows: &[Row],
    plan: &crate::schedule::Schedule,
) -> Option<usize> {
    let now = crate::schedule::now();
    let mut seen = HashSet::new();
    let mut count = 0;
    for word in rows.iter().flat_map(|r| reader.words(&r.0)) {
        if eligible(&word, 3)
            && seen.insert((word[0].clone(), word[1].clone()))
            && plan.due(&word, now)
        {
            count += 1;
        }
    }
    (!seen.is_empty()).then_some(count)
}
impl Book {
    fn field(&self) -> usize {
        if self.kana {
            1
        } else {
            3
        }
    }
    fn enter_quiz(&mut self) {
        self.practice = true;
        self.quiz_context = false;
        if self.card_deck {
            self.restart(false);
        } else if self.choices.is_empty() && self.pos < self.deck.len() {
            self.prepare();
        }
    }
    fn restart(&mut self, retry: bool) {
        self.build_deck(retry, false);
    }
    fn restart_cards(&mut self, retry: bool) {
        self.build_deck(retry, true);
    }
    fn build_deck(&mut self, retry: bool, cards: bool) {
        self.card_context = false;
        self.quiz_context = false;
        self.card_deck = cards;
        let f = self.field();
        let mut seen = HashSet::new();
        if retry {
            self.deck = std::mem::take(&mut self.missed);
            shuffle(&mut self.deck);
        } else {
            let mut candidates: Vec<_> = self
                .lines
                .iter()
                .enumerate()
                .flat_map(|(i, (ws, _))| ws.iter().map(move |w| (i, w)))
                .filter(|(_, w)| eligible(w, f) && seen.insert((&w[0], &w[1])))
                .collect();
            // Scheduled reviews need the whole set for due counts and ranking.
            // Otherwise select before cloning to bound allocations on long sessions.
            let plan = self.schedule.as_ref().filter(|_| cards);
            let limit = if plan.is_some() { candidates.len() } else { 15 };
            shuffle_prefix(&mut candidates, limit);
            self.deck = candidates
                .into_iter()
                .take(limit)
                .map(|(i, w)| (i, w.clone()))
                .collect();
            if let Some(plan) = plan {
                self.due = plan.order(&mut self.deck, crate::schedule::now());
                self.deck.truncate(15);
            }
        }
        self.pos = 0;
        self.missed.clear();
        self.pick = None;
        self.choices.clear();
        if !cards && self.practice {
            self.prepare();
        }
    }
    fn prepare(&mut self) {
        self.pick = None;
        self.choices.clear();
        let Some((_, word)) = self.deck.get(self.pos) else {
            return;
        };
        let f = self.field();
        let pool = &mut self.pools[usize::from(self.kana)];
        if pool.is_empty() {
            let mut seen = HashSet::new();
            for (page, (words, _)) in self.lines.iter().enumerate() {
                for (index, other) in words.iter().enumerate() {
                    let value = other[f].as_str();
                    if !value.trim().is_empty() && seen.insert(value) {
                        pool.push((page, index));
                    }
                }
            }
        }
        self.choices.push(word[f].clone());
        // With distinct candidates, at most one of the first four is the answer.
        shuffle_prefix(pool, 4);
        for &(page, index) in pool.iter().take(4) {
            let candidate = &self.lines[page].0[index][f];
            if candidate != &word[f] {
                self.choices.push(candidate.clone());
            }
            if self.choices.len() == 4 {
                break;
            }
        }
        if self.choices.len() < 4 {
            let mut extras = samples()
                .into_iter()
                .flat_map(|(words, _)| words)
                .collect::<Vec<_>>();
            shuffle(&mut extras);
            for other in extras {
                if !self.choices.contains(&other[f]) {
                    self.choices.push(other[f].clone());
                }
                if self.choices.len() == 4 {
                    break;
                }
            }
        }
        shuffle(&mut self.choices);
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
    fn quiz_key(&self, key: usize) -> Option<(i32, i32)> {
        if key == 0x4d {
            return Some((470, 82));
        }
        if self.pos == self.deck.len() {
            return match key {
                0x4e if !self.deck.is_empty() => Some((110, 434)),
                0x52 if !self.missed.is_empty() => Some((430, 434)),
                13 | 32 => Some((if self.missed.is_empty() { 110 } else { 430 }, 434)),
                _ => None,
            };
        }
        match key {
            0x50 => Some((110, 434)),
            13 | 32 if self.pick.is_some() => Some((470, 434)),
            0x31..=0x34 if self.pick.is_none() => {
                let i = (key - 0x31) as i32;
                Some((40 + 268 * (i % 2), 233 + 60 * (i / 2)))
            }
            _ => None,
        }
    }
    fn click(&mut self, x: i32, y: i32) {
        if !self.practice {
            if (411..461).contains(&y) {
                if (22..167).contains(&x) {
                    self.page = (self.page + self.lines.len() - 1) % self.lines.len()
                }
                if (407..552).contains(&x) {
                    self.page = (self.page + 1) % self.lines.len()
                }
                if (200..374).contains(&x) {
                    self.enter_quiz()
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
                } else if (310..552).contains(&x) && !self.missed.is_empty() {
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
                self.quiz_context = true;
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
thread_local! {static KEY:Cell<usize>=const{Cell::new(0)};static HOVER:Cell<(i32,i32)>=const{Cell::new((-1,-1))};static HOME:Cell<bool>=const{Cell::new(false)};static HIT:Cell<Option<(i32,i32)>>=const{Cell::new(None)};}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HomeControl {
    Launch,
    Cards,
    Revision,
    Bookmarks,
    Transcripts,
    Audio,
    Tour,
    Minimize,
    Close,
}
impl HomeControl {
    fn step(current: Option<Self>, backwards: bool, bookmarks: bool) -> Self {
        use HomeControl::*;
        let order = [
            Launch,
            Cards,
            Revision,
            Bookmarks,
            Transcripts,
            Audio,
            Tour,
            Minimize,
            Close,
        ];
        let mut i = order
            .iter()
            .position(|button| Some(*button) == current)
            .unwrap_or(if backwards { 0 } else { order.len() - 1 });
        loop {
            i = (i + if backwards { order.len() - 1 } else { 1 }) % order.len();
            if bookmarks || order[i] != Bookmarks {
                return order[i];
            }
        }
    }
    fn bounds(self, bookmarks: bool) -> Region {
        match self {
            Self::Launch => (24., 76., 526., 144.),
            Self::Cards => (24., 234., 256., 116.),
            Self::Revision => (294., 234., 256., 116.),
            Self::Bookmarks => (24., 359., 256., 34.),
            Self::Transcripts if bookmarks => (294., 359., 256., 34.),
            Self::Transcripts => (24., 359., 526., 34.),
            Self::Audio => (457., 408., 72., 30.),
            Self::Tour => (352., 18., 105., 34.),
            Self::Minimize => (476., 18., 34., 34.),
            Self::Close => (524., 18., 34., 34.),
        }
    }
}
#[derive(Clone, Copy)]
enum HomeKey {
    Move(bool),
    Activate,
}
thread_local! {
    static DASHBOARD:Cell<bool>=const{Cell::new(false)};
    static HOME_KEYS:std::cell::RefCell<Vec<HomeKey>>=const{std::cell::RefCell::new(Vec::new())};
}
unsafe extern "system" fn handler(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_CLOSE => {
            HIT.set(Some((541, 30)));
            0
        }
        // A held key must not carry through to the next screen.
        WM_KEYDOWN
            if matches!(w, 13 | 32 | 27 | 0x31..=0x34 | 0x50 | 0x4d | 0x4e | 0x52)
                && l & (1 << 30) != 0 =>
        {
            0
        }
        WM_KEYDOWN if w == 27 => {
            HIT.set(Some((541, 30)));
            0
        }
        WM_KEYDOWN if DASHBOARD.get() => {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
            let action = match w {
                9 => HomeKey::Move(GetKeyState(VK_SHIFT as i32) < 0),
                37 | 38 => HomeKey::Move(true),
                39 | 40 => HomeKey::Move(false),
                13 | 32 => HomeKey::Activate,
                _ => return 0,
            };
            HOME_KEYS.with_borrow_mut(|keys| keys.push(action));
            0
        }
        WM_KILLFOCUS => {
            HOME_KEYS.with_borrow_mut(Vec::clear);
            KEY.set(0);
            DefWindowProcW(h, m, w, l)
        }
        WM_KEYDOWN => {
            KEY.set(w);
            0
        }
        WM_MOUSEMOVE => {
            crate::ui::track_exit(h);
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
            if (y < 56 && x < 345 && HOME.get()) || y < 9 || x < 8 || x > 566 {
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
// Register the active hover regions while drawing. A pixel move within a
// region, or over a different app, does not change the rendered controls.
type Region = (f32, f32, f32, f32);
thread_local! {
    static REGIONS:std::cell::RefCell<Vec<Region>>=const{std::cell::RefCell::new(Vec::new())};
}
fn inside((px, py): (i32, i32), (x, y, w, h): Region) -> bool {
    px as f32 >= x && py as f32 >= y && (px as f32) < x + w && (py as f32) < y + h
}
fn hovering(x: f32, y: f32, w: f32, h: f32) -> bool {
    let rect = (x, y, w, h);
    REGIONS.with_borrow_mut(|regions| regions.push(rect));
    inside(HOVER.get(), rect)
}
unsafe fn shortcut_button(c: &Canvas, s: &str, key: &str, x: f32, y: f32, w: f32, col: u32) {
    c.rounded(
        x,
        y,
        w,
        50.,
        12.,
        if col != BUTTON {
            col
        } else if hovering(x, y, w, 50.) {
            0xffdce8e2
        } else {
            BUTTON
        },
    );
    let key_width = if key.len() > 1 { 54. } else { 23. };
    let foreground = if col == BUTTON { INK } else { BG };
    c.rounded(
        x + 11.,
        y + 13.,
        key_width,
        24.,
        6.,
        match col {
            GREEN => 0xff267e6c,
            BUTTON => 0xfffbfcfb,
            _ => 0xff903831,
        },
    );
    c.text(
        key,
        x + 11. + key_width / 2.,
        y + 25.,
        12.,
        foreground,
        true,
        false,
    );
    let span = w - key_width - 30.;
    let width = c.text(s, -1000., -100., 15., 0, true, true);
    c.text(
        s,
        x + key_width + 19. + span / 2.,
        y + 25.,
        15. * (span / width.max(1.)).min(1.),
        foreground,
        true,
        false,
    );
}
fn move_hover(next: (i32, i32)) -> bool {
    let prev = HOVER.replace(next);
    prev != next
        && REGIONS.with_borrow(|regions| {
            regions
                .iter()
                .any(|&rect| inside(next, rect) != inside(prev, rect))
        })
}
#[test]
fn movement_only_repaints_on_control_boundaries() {
    HOVER.set((-1, -1));
    REGIONS.with_borrow_mut(|r| r.clear());
    hovering(24., 234., 256., 116.);
    hovering(294., 234., 256., 116.);
    let mut paints = 0;
    for (x, y) in (0..1000)
        .map(|x| (x, 500))
        .chain((24..280).map(|x| (x, 250)))
        .chain((294..550).map(|x| (x, 250)))
        .chain([(570, 260)])
    {
        if move_hover((x, y)) {
            paints += 1;
        }
    }
    assert_eq!(paints, 3);
}
#[derive(Clone, Copy, Debug)]
struct PageLink {
    source: usize,
    phrase: usize,
    first: usize,
    parts: usize,
}

pub struct Study {
    hwnd: HWND,
    pub archive: crate::archive::Archive,
    pub record: bool,
    tour: Option<usize>,
    home_view: bool,
    home_focus: Option<HomeControl>,
    cards_view: bool,
    revealed: bool,
    library: bool,
    transcript: bool,
    reading_progress: Option<(usize, usize)>,
    bookmarks: bool,
    ready_bookmarks: Option<usize>,
    links: Vec<PageLink>,
    book: Book,
    sample: bool,
    source: Vec<Row>,
}
pub enum Action {
    None,
    Launch,
    Transcripts,
    Home,
    Quit,
}
impl Study {
    pub unsafe fn home(&mut self, area: RECT, reader: &Reader) {
        self.ready_bookmarks = crate::transcripts::Bookmarks::study_set()
            .ok()
            .and_then(|(rows, plan)| bookmark_count(reader, &rows, &plan));
        self.archive.stop();
        self.home_view = true;
        self.book.card_context = false;
        self.book.quiz_context = false;
        self.home_focus = None;
        HOME_KEYS.with_borrow_mut(Vec::clear);
        self.record = false;
        let x = area.left + (area.right - area.left - W).max(0) / 2;
        let y = area.top + (area.bottom - area.top - H).max(0) / 2;
        self.draw().show(self.hwnd, x, y);
        SetForegroundWindow(self.hwnd);
    }
    pub unsafe fn hide_window(&self) {
        ShowWindow(self.hwnd, SW_HIDE);
    }
    pub fn take_progress(&mut self) -> Option<(usize, usize)> {
        self.reading_progress.take()
    }
    fn reading(&self) -> bool {
        self.transcript
            && !self.sample
            && !self.bookmarks
            && !self.cards_view
            && !self.home_view
            && !self.book.practice
            && !self.book.card_context
            && !self.book.quiz_context
    }
    pub unsafe fn open_transcript(
        &mut self,
        r: &Reader,
        rows: &[Row],
        area: RECT,
        bookmarks: bool,
        (matched, part): (usize, usize),
    ) {
        self.archive.stop();
        self.home_view = false;
        self.cards_view = false;
        let reversed: Vec<Row> = rows.iter().rev().cloned().collect();
        self.load(r, &reversed, false);
        self.transcript = true;
        self.bookmarks = bookmarks;
        if bookmarks && !self.sample {
            self.load_schedule();
        }
        self.book.page = self
            .links
            .iter()
            .find(|link| rows.len() - 1 - link.source == matched)
            .map(|link| link.first + part.min(link.parts - 1))
            .unwrap_or(0);
        self.library = false;
        self.book.practice = false;
        let x = area.left + (area.right - area.left - W).max(0) / 2;
        let y = area.top + (area.bottom - area.top - H).max(0) / 2;
        self.draw().show(self.hwnd, x, y);
        SetForegroundWindow(self.hwnd);
    }
    fn bookmarked_cards(&mut self, reader: &Reader) -> anyhow::Result<()> {
        let (mut rows, plan) = crate::transcripts::Bookmarks::study_set()?;
        if rows.is_empty() {
            self.ready_bookmarks = None;
            return Ok(());
        }
        rows.reverse();
        self.load(reader, &rows, false);
        if self.sample || self.book.deck.is_empty() {
            self.ready_bookmarks = None;
            return Ok(());
        }
        self.archive.stop();
        self.record = false;
        self.home_view = false;
        self.cards_view = true;
        self.book.practice = false;
        self.transcript = true;
        self.bookmarks = true;
        self.book.schedule = Some(plan);
        self.book.restart_cards(false);
        Ok(())
    }
    fn tour_marker() -> Option<std::path::PathBuf> {
        std::env::var_os("LOCALAPPDATA").map(|p| {
            std::path::PathBuf::from(p)
                .join("Kiku")
                .join("tour-v1.done")
        })
    }
    pub unsafe fn welcome(&mut self, area: RECT, reader: &Reader) {
        if !Self::tour_marker().is_some_and(|p| p.exists()) {
            self.tour = Some(0);
        }
        self.home(area, reader);
    }
    fn finish_tour(&mut self) {
        self.tour = None;
        #[cfg(not(test))]
        if let Some(path) = Self::tour_marker() {
            if let Some(folder) = path.parent() {
                if std::fs::create_dir_all(folder).is_ok() {
                    let _ = std::fs::write(path, b"1");
                }
            }
        }
    }
    unsafe fn guide(&self, page: usize) -> Canvas {
        use paint::Icon::*;
        let c = Canvas::paper(W, H);
        c.background(BG);
        c.brand(24., 18., 34., 0.);
        c.left("Kiku", 69., 35., 24., INK, true);
        c.left(
            &format!("Quick tour   /   {} of 3", page + 1),
            143.,
            36.,
            13.,
            DIM,
            false,
        );
        c.text(
            "Skip tour",
            500.,
            35.,
            14.,
            if hovering(446., 14., 112., 43.) {
                GREEN
            } else {
                DIM
            },
            true,
            false,
        );
        let (title, a, b) = match page {
            0 => (
                "Listen to a show",
                "Launch the bar and wait for Ready. Play Japanese audio,",
                "then click Listen. Other apps playing sound can be heard too.",
            ),
            1 => (
                "Follow one color",
                "Match a word to its hiragana, pronunciation and meaning.",
                "Drag the Kiku logo to move captions. Use − and + to resize.",
            ),
            _ => (
                "Save a transcript",
                "Click Record to save lines, then Save to finish the transcript.",
                "Star a single line. Open Transcripts on Home to study it.",
            ),
        };
        c.left(title, 28., 104., 29., INK, true);
        c.rounded(26., 137., 522., 158., 19., INK);
        let chip = |x: f32, w: f32, label: &str, icon: paint::Icon, bg: u32, fg: u32| {
            c.rounded(x, 191., w, 50., 14., bg);
            match label {
                "Record" => c.pill(x + 17., 209., 14., 14., fg),
                "Save" => c.rounded(x + 18., 210., 12., 12., 2., fg),
                _ => c.icon(icon, x + 24., 216., 20., fg),
            }
            c.text(label, x + w / 2. + 13., 216., 15., fg, true, false);
        };
        let mint = 0xffa4e4ce;
        if page == 0 {
            for i in 0..2 {
                for (j, h) in [12., 22., 41., 59., 31., 16., 42., 26., 12.]
                    .iter()
                    .enumerate()
                {
                    c.rounded(
                        80. + i as f32 * 322. + j as f32 * 11.,
                        216. - h / 2.,
                        5.,
                        *h,
                        2.5,
                        if j == 3 { 0xffff927c } else { mint },
                    );
                }
            }
            chip(219., 136., "Listen", Audio, 0xfff8f8f5, INK);
        } else if page == 1 {
            let (words, en) = &samples()[0];
            for ((word, x), color) in words
                .iter()
                .zip([149., 287., 425.])
                .zip([mint, 0xffffbc87, 0xffb8c5ff])
            {
                for (i, line) in word.iter().enumerate() {
                    c.text(
                        line,
                        x,
                        [163., 192., 215., 237.][i],
                        [22., 15., 14., 13.][i],
                        color,
                        i == 0,
                        i < 2,
                    );
                }
            }
            c.text(en, 287., 272., 15., 0xffffffff, true, false);
        } else {
            chip(63., 125., "Record", Audio, 0xffffe3dd, 0xffab3226);
            chip(227., 109., "Save", Check, 0xffcf3d32, 0xffffffff);
            chip(375., 136., "Transcripts", File, BG, INK);
            for x in [207., 355.] {
                c.text("→", x, 216., 20., mint, true, false);
            }
            c.text(
                "Text only unless you enable Keep audio clips",
                287.,
                268.,
                13.,
                0xffd4e7e5,
                false,
                false,
            );
        }
        c.left(a, 28., 326., 16., INK, false);
        c.left(b, 28., 352., 16., INK, false);
        if page > 0 {
            c.rounded(
                26.,
                403.,
                95.,
                46.,
                13.,
                if hovering(26., 403., 95., 46.) {
                    0xffdce8e2
                } else {
                    BUTTON
                },
            );
            c.text("Back", 73., 426., 15., INK, true, false);
        }
        for i in 0..3 {
            c.pill(
                243. + i as f32 * 30.,
                423.,
                23.,
                6.,
                if i <= page { GREEN } else { 0xffd8dfdb },
            );
        }
        c.rounded(
            402.,
            403.,
            146.,
            46.,
            13.,
            if hovering(402., 403., 146., 46.) {
                0xff094c40
            } else {
                GREEN
            },
        );
        c.text(
            if page == 2 { "Go to Home" } else { "Next  →" },
            475.,
            426.,
            16.,
            0xffffffff,
            true,
            false,
        );
        c
    }
    unsafe fn dashboard(&self) -> Canvas {
        let c = Canvas::paper(W, H);
        c.background(BG);
        if let Some(target) = self.home_focus {
            let (x, y, w, h) = target.bounds(self.ready_bookmarks.is_some());
            let r = match target {
                HomeControl::Launch => 17.,
                HomeControl::Cards | HomeControl::Revision | HomeControl::Audio => 15.,
                _ => 10.,
            };
            c.rounded(x - 4., y - 4., w + 8., h + 8., r + 4., GREEN);
            c.rounded(x - 1.5, y - 1.5, w + 3., h + 3., r + 1.5, BG);
            c.text(
                "Tab to move   ·   Enter to select",
                237.,
                35.,
                12.,
                DIM,
                true,
                false,
            );
        }
        c.brand(24., 18., 34., 0.);
        c.left("Kiku", 69., 35., 25., INK, true);
        c.rounded(
            352.,
            18.,
            105.,
            34.,
            10.,
            if hovering(352., 18., 105., 34.) {
                0xffdce8e2
            } else {
                BUTTON
            },
        );
        c.icon(paint::Icon::Guide, 370., 35., 17., GREEN);
        c.text("Quick tour", 416., 35., 13., INK, true, false);
        c.text("−", 493., 33., 23., DIM, false, false);
        c.text("×", 541., 33., 24., INK, false, false);
        c.rounded(
            24.,
            76.,
            526.,
            144.,
            17.,
            if hovering(24., 76., 526., 144.) {
                0xff213e47
            } else {
                INK
            },
        );
        c.left("Live Japanese captions", 44., 110., 25., 0xffffffff, true);
        c.left(
            "Use Record on the bar to save a transcript.",
            44.,
            141.,
            14.,
            0xffd1dedc,
            false,
        );
        c.rounded(44., 167., 151., 34., 9., 0xfff5f8f3);
        c.text("Launch bar  →", 119., 184., 14., INK, true, false);
        for (i, h) in [9., 19., 34., 45., 24., 17., 31., 13., 8.]
            .iter()
            .enumerate()
        {
            c.rounded(
                411. + i as f32 * 10.,
                183. - h / 2.,
                4.,
                *h,
                2.,
                if i % 3 == 1 { 0xffffb49e } else { 0xffa4d6c8 },
            );
        }
        for (x, title, desc, count) in [
            (24., "Flashcards", "Recall a word. Keep what sticks.", "01"),
            (294., "Revision", "Revisit a phrase in context.", "02"),
        ] {
            c.rounded(x, 234., 256., 116., 15., 0xffdce3df);
            c.rounded(
                x + 1.,
                235.,
                254.,
                114.,
                14.,
                if hovering(x, 234., 256., 116.) {
                    0xffeef4f0
                } else {
                    0xffffffff
                },
            );
            c.rounded(x + 17., 250., 31., 31., 8., 0xffe5f0eb);
            if x < 100. {
                c.rounded(x + 27., 257., 14., 16., 3., GREEN);
                c.rounded(x + 22., 262., 15., 13., 3., 0xffe5f0eb);
                c.rounded(x + 23., 263., 13., 11., 2., GREEN);
                c.rounded(x + 25., 265., 9., 7., 1., 0xffe5f0eb);
            } else {
                for i in 0..3 {
                    c.rounded(
                        x + 24.,
                        258. + i as f32 * 6.,
                        17. - i as f32 * 3.,
                        2.,
                        1.,
                        GREEN,
                    );
                }
            }
            c.text(count, x + 224., 263., 12., 0xff7a8b8a, false, false);
            c.left(title, x + 17., 299., 21., INK, true);
            c.left(desc, x + 17., 328., 13., DIM, false);
        }
        if let Some(due) = self.ready_bookmarks {
            c.rounded(
                24.,
                359.,
                256.,
                34.,
                9.,
                if hovering(24., 359., 256., 34.) {
                    0xffffdf9f
                } else {
                    0xffffedcd
                },
            );
            c.star(44., 376., 0xffae620a, true);
            c.left("Bookmarks", 62., 376., 15., INK, true);
            let hint = if due == 0 {
                "Extra practice".to_string()
            } else {
                format!("{due} ready")
            };
            c.text(&hint, 217., 376., 13., 0xff855011, true, false);
            c.rounded(
                294.,
                359.,
                256.,
                34.,
                9.,
                if hovering(294., 359., 256., 34.) {
                    0xffd4e9df
                } else {
                    0xffe5efe9
                },
            );
            c.icon(paint::Icon::File, 315., 376., 17., GREEN);
            c.left("Transcripts", 333., 376., 15., INK, true);
            c.text("Open  →", 501., 376., 13., GREEN, true, false);
        } else {
            c.rounded(
                24.,
                359.,
                526.,
                34.,
                9.,
                if hovering(24., 359., 526., 34.) {
                    0xffe4eeea
                } else {
                    0xffedf1ed
                },
            );
            c.icon(paint::Icon::File, 44., 376., 17., GREEN);
            c.left("Transcripts", 62., 376., 15., INK, true);
            c.left("Bookmarks and sessions", 163., 376., 13., DIM, false);
            c.text("Open library  →", 479., 376., 13., GREEN, true, false);
        }
        c.left("Keep audio clips", 25., 418., 15., INK, true);
        c.left(
            "Optional · saved only on this PC",
            25.,
            443.,
            12.,
            DIM,
            false,
        );
        c.text(
            &format!("{} clips", self.archive.clips.len()),
            395.,
            425.,
            13.,
            DIM,
            false,
            false,
        );
        c.pill(
            457.,
            408.,
            72.,
            30.,
            if self.record { GREEN } else { 0xffdde4df },
        );
        c.pill(
            if self.record { 503. } else { 461. },
            412.,
            22.,
            22.,
            0xffffffff,
        );
        c.text(
            if self.record { "On" } else { "Off" },
            if self.record { 479. } else { 507. },
            424.,
            11.,
            if self.record { 0xffffffff } else { DIM },
            true,
            false,
        );
        c
    }
    // After removing a whole phrase, advance to the next phrase or
    // return to the start of the last remaining one.
    fn after_removal(&mut self, first: usize) {
        self.book.page = self
            .links
            .get(first)
            .or_else(|| self.links.last())
            .map_or(0, |link| link.first);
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
    fn load_schedule(&mut self) {
        match crate::transcripts::Bookmarks::schedule() {
            Ok(plan) => self.book.schedule = Some(plan),
            Err(e) => unsafe {
                crate::ui::error(&format!("Could not read flashcard progress. {e}"))
            },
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
        let button =
            |s: &str, key: &str, x: f32, w: f32, col| shortcut_button(c, s, key, x, 411., w, col);
        if b.schedule.is_some() {
            let label = if b.due == 0 {
                "All caught up".to_owned()
            } else {
                format!("{} to review", b.due)
            };
            c.text(&label, 277., 84., 13., GREEN, true, false);
        }
        if let Some((_, w)) = self.card() {
            text(
                &format!("Card {} of {}", b.pos + 1, b.deck.len()),
                450.,
                84.,
                16.,
                DIM,
            );
            c.rounded(30., 127., 514., 260., 16., 0xffe0e7e2);
            c.rounded(30., 124., 514., 260., 16., 0xffffffff);
            let status = b
                .schedule
                .as_ref()
                .map_or("RECALL", |p| p.status(w, crate::schedule::now()));
            c.left(
                status,
                53.,
                151.,
                11.,
                if b.schedule.is_some() { GREEN } else { DIM },
                true,
            );
            c.pill(53., 177., 468., 3., 0xffe7ece8);
            c.pill(
                53.,
                177.,
                (468. * (b.pos + 1) as f32 / b.deck.len() as f32).max(5.),
                3.,
                GREEN,
            );
            text(
                &w[0],
                287.,
                if self.revealed { 213. } else { 233. },
                44.,
                INK,
            );
            if self.revealed {
                text(&format!("{}    {}", w[1], w[2]), 287., 257., 22., GREEN);
                text(&w[3], 287., 321., 22., CORAL);
                button("Study again", "1", 24., 166., BUTTON);
                button("Read phrase", "2", 204., 166., BUTTON);
                let next = b
                    .schedule
                    .as_ref()
                    .and_then(|plan| plan.next_interval(w, crate::schedule::now()));
                let label = match next {
                    None => "Got it".to_owned(),
                    Some(1) => "Got it · 1 day".into(),
                    Some(days) => format!("Got it · {days} days"),
                };
                button(&label, "3", 384., 166., GREEN);
            } else {
                text("Recall the reading and meaning", 287., 322., 17., DIM);
                button("Show answer", "Space", 175., 224., GREEN);
            }
        } else if b.deck.is_empty() {
            text("No words with meanings yet", 287., 224., 25., INK);
            button("Use samples", "Space", 175., 224., GREEN);
        } else {
            text(
                &format!("{} of {} remembered", b.pos - b.missed.len(), b.pos),
                287.,
                232.,
                32.,
                GREEN,
            );
            if b.schedule.is_some() {
                text("Bookmark progress saved on this PC", 287., 284., 15., DIM);
            }
            button("New deck", "N", 24., 210., BUTTON);
            if !b.missed.is_empty() {
                button("Retry missed", "R", 310., 240., GREEN)
            }
        }
    }
    // Route keys to the same controls as the pointer so each rating is saved once.
    fn card_key(&self, key: usize) -> Option<(i32, i32)> {
        let b = &self.book;
        let confirm = matches!(key, 13 | 32);
        let x = if b.deck.is_empty() || (self.card().is_some() && !self.revealed) {
            confirm.then_some(280)
        } else if self.card().is_none() {
            match key {
                0x4e => Some(110),
                0x52 if !b.missed.is_empty() => Some(430),
                _ if confirm => Some(if b.missed.is_empty() { 110 } else { 430 }),
                _ => None,
            }
        } else {
            match key {
                0x31 => Some(100),
                0x32 => Some(280),
                0x33 | 13 | 32 => Some(470),
                _ => None,
            }
        };
        x.map(|x| (x, 434))
    }
    fn return_to_card(&mut self) {
        self.book.card_context = false;
        self.book.quiz_context = false;
        self.cards_view = true;
        self.book.practice = false;
    }
    fn card_click(&mut self, r: &Reader, x: i32, y: i32) {
        let b = &mut self.book;
        if b.pos == b.deck.len() {
            if (411..461).contains(&y) {
                if b.deck.is_empty() {
                    if (175..399).contains(&x) {
                        self.load(r, &[], true)
                    }
                } else if (24..234).contains(&x) {
                    self.revealed = false;
                    b.restart_cards(false)
                } else if (310..550).contains(&x) && !b.missed.is_empty() {
                    self.revealed = false;
                    b.restart_cards(true)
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
                b.card_context = true;
                self.cards_view = false
            } else if (24..190).contains(&x) || (384..550).contains(&x) {
                if self.bookmarks && !self.sample && b.schedule.is_some() {
                    let word = &b.deck[b.pos].1;
                    let remembered = x >= 384;
                    let was_due = b
                        .schedule
                        .as_ref()
                        .is_some_and(|plan| plan.due(word, crate::schedule::now()));
                    match crate::transcripts::Bookmarks::rate(r, word, remembered) {
                        Ok(plan) => {
                            if remembered && was_due {
                                b.due = b.due.saturating_sub(1)
                            }
                            if !remembered && !was_due {
                                b.due += 1
                            }
                            b.schedule = Some(plan);
                        }
                        Err(e) => {
                            unsafe { crate::ui::error(&format!("Could not save progress. {e}")) }
                            return;
                        }
                    }
                }
                if x < 190 {
                    b.missed.push(b.deck[b.pos].clone())
                }
                b.pos += 1;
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
        wc.hIcon = crate::paint::app_icon();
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
            tour: None,
            home_view: false,
            home_focus: None,
            cards_view: false,
            revealed: false,
            library: false,
            transcript: false,
            reading_progress: None,
            bookmarks: false,
            ready_bookmarks: None,
            links: vec![],
            book: Book::default(),
            sample: false,
            source: vec![],
        })
    }
    fn load(&mut self, r: &Reader, history: &[Row], sample: bool) {
        self.library = false;
        self.transcript = false;
        self.reading_progress = None;
        self.bookmarks = false;
        self.links.clear();
        self.revealed = false;
        self.source = history.to_vec();
        self.sample = sample || history.is_empty();
        let mut lines = vec![];
        if !self.sample {
            let mut phrase = 0;
            for (index, (jp, en)) in history.iter().enumerate().rev() {
                let ws = r.words(jp);
                if ws.is_empty() {
                    continue;
                }
                phrase += 1;
                let groups = ws.chunks(6);
                let link = PageLink {
                    source: index,
                    phrase,
                    first: lines.len(),
                    parts: groups.len(),
                };
                for group in groups {
                    self.links.push(link);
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
            practice: self.book.practice && !self.cards_view,
            ..Default::default()
        };
        self.book.build_deck(false, self.cards_view)
    }
    pub unsafe fn open(&mut self, r: &Reader, history: &[Row], practice: bool, area: RECT) {
        self.home_view = false;
        self.cards_view = false;
        if !self.archive.clips.is_empty() {
            self.saved(r)
        } else if self.transcript
            || self.library
            || self.book.lines.is_empty()
            || self.source != history
        {
            self.load(r, history, false)
        }
        self.book.card_context = false;
        self.book.quiz_context = false;
        if practice {
            self.book.enter_quiz();
        } else {
            self.book.practice = false;
        }
        let x = area.left + (area.right - area.left - W).max(0) / 2;
        let y = area.top + (area.bottom - area.top - H).max(0) / 2;
        self.draw().show(self.hwnd, x, y);
        SetForegroundWindow(self.hwnd);
    }
    pub unsafe fn poll(&mut self, r: &Reader, history: &[Row]) -> Action {
        let key = KEY.replace(0);
        let keys = HOME_KEYS.with_borrow_mut(std::mem::take);
        let previous = self.home_focus;
        if HIT.get().is_some() || !self.home_view || self.tour.is_some() {
            self.home_focus = None;
        } else if !keys.is_empty() && IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 {
            let bookmarks = self.ready_bookmarks.is_some();
            for action in keys {
                match action {
                    HomeKey::Move(reverse) => {
                        self.home_focus =
                            Some(HomeControl::step(self.home_focus, reverse, bookmarks))
                    }
                    HomeKey::Activate => {
                        if let Some(button) = self.home_focus {
                            let (x, y, w, h) = button.bounds(bookmarks);
                            HIT.set(Some(((x + w / 2.) as i32, (y + h / 2.) as i32)));
                            if !matches!(button, HomeControl::Audio | HomeControl::Minimize) {
                                self.home_focus = None;
                            }
                            break;
                        }
                    }
                }
            }
        }
        if self.tour.is_some() {
            match key {
                0x25 => HIT.set(Some((65, 426))),
                0x27 | 13 | 32 => HIT.set(Some((475, 426))),
                _ => {}
            }
        } else if key != 0 && !self.home_view && HIT.get().is_none() {
            match key {
                0x48 => return Action::Home,
                _ if self.cards_view => HIT.set(self.card_key(key)),
                0x32 if self.book.card_context => HIT.set(Some((285, 434))),
                0x50 if self.book.quiz_context => HIT.set(Some((285, 434))),
                _ if self.book.practice => HIT.set(self.book.quiz_key(key)),
                0x25 => HIT.set(Some((80, 434))),
                0x27 => HIT.set(Some((470, 434))),
                _ => {}
            }
        }
        let Some((x, y)) = HIT.take() else {
            if IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 {
                let mut point = std::mem::zeroed();
                let mut rect = std::mem::zeroed();
                GetCursorPos(&mut point);
                GetWindowRect(self.hwnd, &mut rect);
                let next = if WindowFromPoint(point) == self.hwnd {
                    (point.x - rect.left, point.y - rect.top)
                } else {
                    (-1, -1)
                };
                if move_hover(next) || previous != self.home_focus {
                    self.draw().show(self.hwnd, rect.left, rect.top);
                }
            }
            return Action::None;
        };
        if IsWindowVisible(self.hwnd) == 0 {
            return Action::None;
        }
        if let Some(page) = self.tour {
            if y < 57 && x >= 446 {
                self.finish_tour()
            } else if (403..449).contains(&y) {
                if (26..121).contains(&x) {
                    self.tour = Some(page.saturating_sub(1))
                }
                if (402..548).contains(&x) {
                    if page == 2 {
                        self.finish_tour()
                    } else {
                        self.tour = Some(page + 1)
                    }
                }
            }
            let mut rect = zeroed();
            GetWindowRect(self.hwnd, &mut rect);
            self.draw().show(self.hwnd, rect.left, rect.top);
            return Action::None;
        }
        if y < 55 && x >= 520 {
            return if self.home_view {
                Action::Quit
            } else {
                Action::Home
            };
        }
        let prior_page = self.book.page;
        let was_reading = self.reading();
        if self.home_view {
            if (18..52).contains(&y) && (352..457).contains(&x) {
                self.tour = Some(0);
            }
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
                if (359..393).contains(&y) {
                    if self.ready_bookmarks.is_some() && x < 280 {
                        if let Err(e) = self.bookmarked_cards(r) {
                            crate::ui::error(&format!("Could not open bookmark cards. {e}"))
                        }
                    } else if self.ready_bookmarks.is_none() || x >= 294 {
                        self.hide_window();
                        return Action::Transcripts;
                    }
                }
                if (457..529).contains(&x) && (408..438).contains(&y) {
                    self.record = !self.record
                }
                if (234..350).contains(&y) && !(280..294).contains(&x) {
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
                if !self.cards_view && !self.book.card_context {
                    self.book.kana = false;
                    self.book.restart_cards(false);
                    self.revealed = false
                }
                self.return_to_card()
            }
            if (373..480).contains(&x) {
                self.cards_view = false;
                self.book.enter_quiz()
            }
        } else if self.book.card_context && (411..461).contains(&y) && (200..374).contains(&x) {
            self.return_to_card()
        } else if self.transcript && (65..104).contains(&y) && (22..182).contains(&x) {
            self.hide_window();
            return Action::Transcripts;
        } else if self.reading()
            && self.book.page > 0
            && (65..103).contains(&y)
            && (190..385).contains(&x)
        {
            self.book.page = 0;
        } else if self.bookmarks
            && !self.cards_view
            && !self.book.practice
            && (65..104).contains(&y)
            && (190..385).contains(&x)
            && !self.sample
        {
            if MessageBoxW(
                self.hwnd,
                wide("Remove this phrase from Bookmarks?").as_ptr(),
                wide("Kiku").as_ptr(),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            ) == IDYES
            {
                let jp = &self.source[self.links[self.book.page].source].0;
                match crate::transcripts::Bookmarks::remove(jp, r) {
                    Ok(rows) if rows.is_empty() => {
                        self.hide_window();
                        return Action::Transcripts;
                    }
                    Ok(mut rows) => {
                        let page = self.links[self.book.page].first;
                        rows.reverse();
                        self.load(r, &rows, false);
                        self.bookmarks = true;
                        if !self.sample {
                            self.load_schedule();
                        }
                        self.transcript = true;
                        self.after_removal(page);
                    }
                    Err(e) => crate::ui::error(&format!("Could not remove the phrase. {e}")),
                }
            }
        } else if !self.library
            && !self.transcript
            && !self.cards_view
            && !self.book.practice
            && (65..104).contains(&y)
            && (190..385).contains(&x)
        {
            self.hide_window();
            return Action::Transcripts;
        } else if (65..104).contains(&y) && (22..181).contains(&x) {
            if history.is_empty() && self.archive.clips.is_empty() {
                MessageBoxW(self.hwnd,wide("Launch the bar and click Listen to collect captions. Enable Keep audio clips on Home to keep clips.").as_ptr(),wide("Sample phrases").as_ptr(),MB_OK|MB_ICONINFORMATION);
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
            let index = self.links[self.book.page].source;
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
                let old = self.links[self.book.page].first;
                match self.archive.delete(index) {
                    Ok(()) => {
                        self.saved(r);
                        self.after_removal(old)
                    }
                    Err(e) => crate::ui::error(&e.to_string()),
                }
            }
        } else if self.book.practice
            && self.book.deck.is_empty()
            && (411..461).contains(&y)
            && (22..235).contains(&x)
        {
            let kana = self.book.kana;
            self.load(r, history, true);
            if kana {
                self.book.kana = true;
                self.book.restart(false);
            }
        } else {
            self.book.click(x, y)
        }
        if was_reading && self.reading() && prior_page != self.book.page {
            if let Some(link) = self.links.get(self.book.page) {
                self.reading_progress = Some((
                    self.source.len() - 1 - link.source,
                    self.book.page - link.first,
                ));
            }
        }
        let mut rect = zeroed();
        GetWindowRect(self.hwnd, &mut rect);
        self.draw().show(self.hwnd, rect.left, rect.top);
        Action::None
    }

    unsafe fn draw(&self) -> Canvas {
        REGIONS.with_borrow_mut(|regions| regions.clear());
        HOME.set(self.home_view);
        DASHBOARD.set(self.home_view && self.tour.is_none());
        if self.home_view {
            if let Some(page) = self.tour {
                return self.guide(page);
            }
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
                GREEN
            } else if y == 65. && color == BUTTON {
                0xffe4efea
            } else {
                color
            };
            let fill = if color == BUTTON && hovering(x, y, w, h) {
                0xffdce8e2
            } else {
                fill
            };
            c.rounded(x, y, w, h, if y < 55. { 9. } else { 12. }, fill);
            let width = c.text(s, -5000., -100., 16., 0, true, true);
            let mut offset = 0.;
            if y == 12. {
                use paint::Icon::*;
                let icon = match s {
                    "Home" => Home,
                    "Flashcards" => Cards,
                    "Quiz" => Quiz,
                    _ => Book,
                };
                c.icon(
                    icon,
                    x + 18.,
                    y + h / 2.,
                    17.,
                    if color == BUTTON { GREEN } else { BG },
                );
                offset = 10.;
            }
            let size = (if offset > 0. { 14.5 } else { 16. })
                * ((w - 19. - 2. * offset) / width.max(1.)).min(1.);
            c.text(
                s,
                x + w / 2. + offset,
                y + h / 2.,
                size,
                if color == BUTTON { INK } else { BG },
                true,
                false,
            );
        };
        btn("Home", 12., 12., 102., 39., BUTTON);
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
            if self.transcript {
                "‹ Transcripts"
            } else if self.library {
                "Audio clips  ⇄"
            } else if self.sample {
                "Samples  ⇄"
            } else {
                "Recent captions  ⇄"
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
            if self.reading() && b.page > 0 {
                btn("Start over", 190., 65., 195., 38., BUTTON);
            }
            if self.bookmarks && !self.sample {
                btn("Remove bookmark", 190., 65., 195., 38., BUTTON);
            }
            if !self.library && !self.transcript {
                btn("Transcripts  →", 190., 65., 195., 38., BUTTON);
            }
            if self.library {
                btn("Replay", 190., 65., 98., 38., GREEN);
                btn("Delete", 297., 65., 88., 38., BUTTON);
            }
            let link = self.links.get(b.page);
            let (phrase, total) = match (link, self.links.last()) {
                (Some(current), Some(last)) => (current.phrase, last.phrase),
                _ => (b.page + 1, b.lines.len()),
            };
            let split = link.filter(|l| l.parts > 1);
            label(
                &format!("Phrase {phrase} of {total}"),
                474.,
                if split.is_some() { 74. } else { 84. },
                16.,
                DIM,
                156.,
            );
            if let Some(l) = split {
                label(
                    &format!("Part {} of {}", b.page - l.first + 1, l.parts),
                    474.,
                    95.,
                    14.,
                    GREEN,
                    156.,
                );
            }
            let (ws, en) = &b.lines[b.page];
            let full;
            let english = if split.is_some() && !en.trim().is_empty() {
                full = format!("Full phrase  ·  {en}");
                &full
            } else {
                en
            };
            let (card, _) = paint::themed_captions(ws, english, 520, 22., true);
            c.rounded(18., 116., 538., 282., 16., 0xffdfe6e0);
            c.rounded(19., 117., 536., 280., 15., 0xffffffff);
            c.study_card(&card);
            btn(
                if split.is_some_and(|l| b.page > l.first) {
                    "Previous part"
                } else {
                    "Previous"
                },
                22.,
                411.,
                145.,
                50.,
                BUTTON,
            );
            btn(
                if b.card_context {
                    "Back to card   ·   2"
                } else if b.quiz_context {
                    "Back to quiz   ·   P"
                } else {
                    "Quiz"
                },
                200.,
                411.,
                174.,
                50.,
                GREEN,
            );
            btn(
                if split.is_some_and(|l| b.page + 1 < l.first + l.parts) {
                    "Next part"
                } else {
                    "Next"
                },
                407.,
                411.,
                145.,
                50.,
                BUTTON,
            );
        } else {
            btn(
                if b.kana {
                    "Hiragana  ⇄  M"
                } else {
                    "Meaning  ⇄  M"
                },
                392.,
                65.,
                160.,
                38.,
                BUTTON,
            );
            c.rounded(18., 116., 538., 282., 16., 0xffffffff);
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
                        0xffb33d31
                    } else {
                        BUTTON
                    };
                    shortcut_button(
                        &c,
                        s,
                        &(i + 1).to_string(),
                        24. + 268. * (i % 2) as f32,
                        213. + 60. * (i / 2) as f32,
                        258.,
                        color,
                    );
                }
                if let Some(n) = b.pick {
                    let ok = &b.choices[n] == answer;
                    let correct = b.choices.iter().position(|value| value == answer).unwrap() + 1;
                    let feedback = if ok {
                        format!("Correct  ·  Answer {correct}")
                    } else {
                        format!("You chose {}  ·  Correct answer is {correct}", n + 1)
                    };
                    label(
                        &feedback,
                        287.,
                        348.,
                        16.,
                        if ok { GREEN } else { 0xffb33d31 },
                        518.,
                    );
                    let detail = [&word[1], &word[2], &word[3]]
                        .into_iter()
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("    ·    ");
                    label(&detail, 287., 378., 18., INK, 516.);
                } else {
                    label(
                        "Choose an answer with 1–4 or click a choice",
                        287.,
                        359.,
                        14.,
                        DIM,
                        510.,
                    );
                }
                shortcut_button(&c, "Read phrase", "P", 22., 411., 191., BUTTON);
                if b.pick.is_some() {
                    shortcut_button(
                        &c,
                        if b.pos + 1 == total {
                            "See results"
                        } else {
                            "Next word"
                        },
                        "Enter",
                        367.,
                        411.,
                        185.,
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
                shortcut_button(&c, "Use samples", "Enter", 22., 411., 213., BUTTON)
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
                shortcut_button(&c, "New round", "N", 22., 411., 213., BUTTON);
                if !b.missed.is_empty() {
                    shortcut_button(&c, "Retry missed words", "R", 310., 411., 242., GREEN)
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
    fn home_count_tracks_distinct_words_before_card_limit() {
        let reader =
            Reader::open(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
        let mut rows:Vec<Row>="駅 電車 海 空 水 山 川 猫 犬 明日 時間 日本語 音楽 映画 仕事 朝 昼 夜 食事 学校 先生 学生 家族 友達".split_whitespace().map(|jp|(jp.into(),String::new())).collect();
        let mut plan = crate::schedule::Schedule::default();
        assert_eq!(bookmark_count(&reader, &[], &plan), None);
        let original = bookmark_count(&reader, &rows, &plan).unwrap();
        assert!(original > 15);
        rows.push(rows[0].clone());
        assert_eq!(bookmark_count(&reader, &rows, &plan), Some(original));
        let station = reader.words("駅");
        plan.rate(&station[0], true, crate::schedule::now());
        assert_eq!(bookmark_count(&reader, &rows, &plan), Some(original - 1));
        assert_eq!(bookmark_count(&reader, &rows[..1], &plan), Some(0));
    }
    #[test]
    #[ignore = "Measures first Home render and engine initialization locally without audio capture"]
    fn startup_probe() {
        use crate::live::{Event, Live};
        use std::time::{Duration, Instant};
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            size: u32,
            faults: u32,
            peak_ws: usize,
            ws: usize,
            other: [usize; 6],
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32GetProcessMemoryInfo(h: isize, info: *mut Counters, size: u32) -> i32;
        }
        fn mib() -> usize {
            let mut c = Counters::default();
            let size = std::mem::size_of::<Counters>() as u32;
            assert_ne!(
                unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size) },
                0
            );
            c.ws / (1024 * 1024)
        }
        let dir = std::env::var_os("KIKU_TEST_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app"));
        let profile = std::env::temp_dir().join(format!("kiku-probe-{}", std::process::id()));
        std::fs::create_dir(&profile).unwrap();
        std::env::set_var("LOCALAPPDATA", &profile);
        let started = Instant::now();
        unsafe {
            paint::init();
        }
        let reader = Reader::open(&dir).unwrap();
        let idle = Live::idle();
        let mut study = unsafe { Study::new().unwrap() };
        study.home_view = true;
        study.ready_bookmarks = None;
        let _frame = unsafe { study.draw() };
        let home = started.elapsed();
        assert_eq!(idle.id(), 0);
        std::thread::sleep(Duration::from_millis(350));
        let study_ws = mib();
        assert!(idle.events.try_recv().is_err());
        let launch = Instant::now();
        let engine = Live::new(dir.clone(), 0);
        unsafe {
            paint::LiveCaption::warm(&reader);
        }
        match engine.events.recv_timeout(Duration::from_secs(45)).unwrap() {
            Event::Ready => {}
            Event::Error(_, err) => panic!("{err}"),
            _ => panic!("Unexpected startup event"),
        }
        let ready = launch.elapsed();
        assert_eq!(engine.id(), 0);
        std::thread::sleep(Duration::from_millis(350));
        println!(
            "KIKU_PROBE home={home:?} study_ws={study_ws}MiB ready={ready:?} engine_ws={}MiB",
            mib()
        );
        drop(engine);
        std::fs::remove_dir(&profile).unwrap();
    }
    #[test]
    fn home_focus_cycle() {
        use HomeControl::*;
        for bookmarks in [false, true] {
            let mut current = None;
            for expected in [
                Launch,
                Cards,
                Revision,
                Bookmarks,
                Transcripts,
                Audio,
                Tour,
                Minimize,
                Close,
            ] {
                if expected == Bookmarks && !bookmarks {
                    continue;
                }
                let next = HomeControl::step(current, false, bookmarks);
                assert_eq!(next, expected);
                assert_eq!(
                    HomeControl::step(Some(next), true, bookmarks),
                    current.unwrap_or(Close)
                );
                current = Some(next);
            }
            assert_eq!(HomeControl::step(current, false, bookmarks), Launch);
            assert_eq!(HomeControl::step(None, true, bookmarks), Close);
        }
    }
    #[test]
    fn quiz_shortcuts_keep_context_and_score() {
        let mut b = Book {
            lines: samples(),
            practice: true,
            ..Default::default()
        };
        b.restart(false);
        b.deck.truncate(1);
        let entry = b.deck[0].clone();
        let choices = b.choices.clone();
        let tap = |b: &mut Book, k| {
            let (x, y) = b.quiz_key(k).unwrap();
            b.click(x, y)
        };
        assert!(b.quiz_key(13).is_none());
        for answered in [false, true] {
            if answered {
                let wrong = choices.iter().position(|s| *s != entry.1[3]).unwrap();
                tap(&mut b, 0x31 + wrong);
                assert!(b.quiz_key(0x31).is_none());
            }
            let pick = b.pick;
            tap(&mut b, 0x50);
            assert!(b.quiz_context && !b.practice);
            b.click(460, 430);
            b.click(290, 430);
            assert!(b.practice && !b.quiz_context);
            assert_eq!(b.deck[0], entry);
            assert_eq!(b.choices, choices);
            assert_eq!(b.pick, pick);
            assert_eq!(b.missed.len(), usize::from(answered));
        }
        tap(&mut b, 13);
        tap(&mut b, 0x52);
        assert_eq!(b.deck, vec![entry.clone()]);
        let right = b.choices.iter().position(|s| *s == entry.1[3]).unwrap();
        tap(&mut b, 0x31 + right);
        tap(&mut b, 32);
        assert!(b.quiz_key(0x52).is_none());
        tap(&mut b, 0x4e);
        assert_eq!(b.deck.len(), 15);
    }
    #[test]
    #[ignore = "Synthetic large-session quiz timing"]
    fn quiz_throughput() {
        let mut b = Book {
            lines: samples().into_iter().cycle().take(12000).collect(),
            practice: true,
            ..Default::default()
        };
        let mut build = vec![];
        let mut question = vec![];
        for _ in 0..9 {
            b.pools = Default::default();
            let start = std::time::Instant::now();
            b.restart(false);
            build.push(start.elapsed().as_micros());
            let start = std::time::Instant::now();
            for i in 1..15 {
                b.pos = i;
                b.prepare();
                std::hint::black_box(&b.choices);
                assert_eq!(b.choices.len(), 4);
            }
            question.push(start.elapsed().as_nanos() / 14);
        }
        build.sort_unstable();
        question.sort_unstable();
        println!(
            "QUIZ 12000 phrases first question {}us subsequent {}ns",
            build[4], question[4]
        );
    }
    #[test]
    fn quiz_pool_reuses_unique_answers_across_modes() {
        let mut b = Book {
            lines: samples().into_iter().cycle().take(300).collect(),
            ..Default::default()
        };
        b.restart_cards(false);
        assert!(b.choices.is_empty() && b.pools.iter().all(Vec::is_empty));
        b.missed.push(b.deck[0].clone());
        b.pos = 1;
        b.click(287, 435);
        assert!(b.practice && !b.card_deck && b.missed.is_empty());
        assert_eq!(b.pos, 0);
        for kana in [false, true, false] {
            b.kana = kana;
            b.restart(false);
            let f = b.field();
            let unique: HashSet<_> = b
                .lines
                .iter()
                .flat_map(|(ws, _)| ws)
                .map(|w| w[f].as_str())
                .collect();
            let count = unique.len();
            assert_eq!(b.pools[usize::from(kana)].len(), count);
            for i in 0..b.deck.len() {
                b.pos = i;
                b.prepare();
                assert_eq!(b.choices.iter().collect::<HashSet<_>>().len(), 4);
                assert!(b.choices.contains(&b.deck[i].1[f]));
                assert!(b
                    .choices
                    .iter()
                    .all(|s| b.lines.iter().any(|(ws, _)| ws.iter().any(|w| w[f] == *s))));
            }
        }
        let mut single = Book {
            lines: vec![(vec![samples()[0].0[0].clone(); 6], String::new())],
            practice: true,
            ..Default::default()
        };
        for kana in [false, true] {
            single.kana = kana;
            single.restart(false);
            assert_eq!(single.choices.iter().collect::<HashSet<_>>().len(), 4);
            assert!(single.choices.contains(&single.deck[0].1[single.field()]));
        }
    }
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
            let x = 90 + 268 * (n as i32 % 2);
            let y = 235 + 60 * (n as i32 / 2);
            b.click(x, y);
            assert_eq!(b.pick, Some(n));
            b.answer(n);
            b.click(55, 429);
            assert!(!b.practice);
            assert_eq!(b.page, b.deck[i].0);
            b.click(287, 435);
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
            let long: Row = (
                "今日は友達と一緒に電車に乗って海を見に行きました".into(),
                "Today I took the train with my friends to see the sea.".into(),
            );
            let short: Row = ("駅".into(), "Station".into());
            let rows = vec![long.clone(), short.clone(), long.clone(), long.clone()];
            study.load(&r, &rows, false);
            let n = study.links[0].parts;
            assert!(n >= 3);
            assert_eq!(study.links[n].phrase, 2);
            assert_eq!(study.links[n].source, 2);
            assert_eq!(study.links[n * 2].parts, 1);
            assert_eq!(study.links.last().unwrap().phrase, 4);
            study.book.page = 1;
            if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("multi.raw"))
                    .unwrap();
            }
            for (index, expected) in [(3, 0), (2, n), (0, n * 2)] {
                study.load(&r, &rows, false);
                let first = study
                    .links
                    .iter()
                    .rev()
                    .find(|l| l.source == index)
                    .unwrap()
                    .first;
                let mut remaining = rows.clone();
                remaining.remove(index);
                study.load(&r, &remaining, false);
                study.after_removal(first);
                assert_eq!(study.book.page, expected);
            }
            study.load(&r, &[long.clone(), long], false);
            study.after_removal(n * 2);
            assert_eq!(study.book.page, n);
            study.load(&r, &[], true);
            study.after_removal(0);
            assert_eq!(study.book.page, 0);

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
            assert_eq!(study.links[0].source, 0);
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
            study.home(bounds, &r);
            assert!(!study.record);
            SendMessageW(study.hwnd, WM_KEYDOWN, 27, 1 << 30);
            assert!(matches!(study.poll(&r, &[]), Action::None));
            SendMessageW(study.hwnd, WM_LBUTTONDOWN, 1, (30 << 16) + 542);
            assert!(matches!(study.poll(&r, &[]), Action::Quit));
            for (name, button) in [
                ("focus-launch", HomeControl::Launch),
                ("focus-tour", HomeControl::Tour),
                ("focus-audio", HomeControl::Audio),
            ] {
                study.home_focus = Some(button);
                if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                    study
                        .draw()
                        .export(std::path::Path::new(&path).join(format!("{name}.raw")))
                        .unwrap();
                }
            }
            HIT.set(Some((406, 35)));
            study.poll(&r, &[]);
            for i in 0..3 {
                assert_eq!(study.tour, Some(i));
                if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                    study
                        .draw()
                        .export(std::path::Path::new(&path).join(format!("tour-{i}.raw")))
                        .unwrap();
                }
                KEY.set(13);
                study.poll(&r, &[]);
            }
            assert_eq!(study.tour, None);
            HIT.set(Some((406, 35)));
            study.poll(&r, &[]);
            KEY.set(39);
            study.poll(&r, &[]);
            KEY.set(37);
            study.poll(&r, &[]);
            assert_eq!(study.tour, Some(0));
            HIT.set(Some((505, 30)));
            study.poll(&r, &[]);
            assert_eq!(study.tour, None);
            HIT.set(Some((499, 424)));
            study.poll(&r, &[]);
            assert!(study.record);
            HIT.set(Some((115, 175)));
            assert!(matches!(study.poll(&r, &[]), Action::Launch));
            assert_eq!(IsWindowVisible(study.hwnd), 0);
            study.home(bounds, &r);
            assert!(!study.record);
            HIT.set(Some((95, 280)));
            study.poll(&r, &[]);
            assert!(study.cards_view);
            study.card_click(&r, 210, 434);
            assert!(study.revealed);
            study.card_click(&r, 77, 434);
            assert_eq!(study.book.missed.len(), 1);
            assert_eq!(study.book.pos, 1);
            let original = study.book.deck.clone();
            let missed = study.book.missed.clone();
            for key in [32, 0x32, 39] {
                KEY.set(key);
                study.poll(&r, &[]);
            }
            assert!(study.book.card_context && !study.cards_view);
            if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("card-context.raw"))
                    .unwrap();
            }
            KEY.set(0x32);
            study.poll(&r, &[]);
            assert!(study.cards_view && study.revealed && !study.book.card_context);
            assert_eq!(study.book.pos, 1);
            assert_eq!(study.book.deck, original);
            assert_eq!(study.book.missed, missed);
            KEY.set(0x32);
            study.poll(&r, &[]);
            assert_eq!(study.book.page, original[1].0);
            HIT.set(Some((306, 30)));
            study.poll(&r, &[]);
            assert_eq!(study.book.deck, original);
            assert_eq!(study.book.missed, missed);
            assert!(study.revealed);
            KEY.set(0x33);
            study.poll(&r, &[]);
            assert_eq!(study.book.pos, 2);
            assert!(!study.revealed);
            study.book.pos = study.book.deck.len();
            KEY.set(0x52);
            study.poll(&r, &[]);
            assert_eq!(study.book.deck, missed);
            assert!(!study.revealed);
            for key in [32, 13, 13] {
                KEY.set(key);
                study.poll(&r, &[]);
            }
            assert_eq!(study.book.deck.len(), 15);
            assert_eq!(study.book.pos, 0);
            study.book.deck.clear();
            study.card_click(&r, 100, 434);
            assert!(study.book.deck.is_empty());
            KEY.set(32);
            study.poll(&r, &[]);
            assert!(!study.book.deck.is_empty());
            for key in [32, 0x32] {
                KEY.set(key);
                study.poll(&r, &[]);
            }
            assert!(study.book.card_context);
            HIT.set(Some((423, 30)));
            study.poll(&r, &[]);
            assert!(study.book.practice && !study.book.card_context && !study.cards_view);
            assert_eq!(study.book.pos, 0);
            study.open_transcript(
                &r,
                &[("海".into(), "sea".into()), ("駅".into(), "station".into())],
                bounds,
                false,
                (0, 0),
            );
            assert!(study.transcript);
            assert_eq!(study.book.lines[0].0[0][0], "海");
            assert_eq!(study.book.lines[1].0[0][0], "駅");
            HIT.set(Some((99, 84)));
            assert!(matches!(study.poll(&r, &[]), Action::Transcripts));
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
            study.cards_view = false;
            study.book.practice = true;
            let wrong = study
                .book
                .choices
                .iter()
                .position(|s| *s != study.book.deck[0].1[3])
                .unwrap();
            study.book.answer(wrong);
            if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("quiz-wrong.raw"))
                    .unwrap();
            }
            study.book.practice = false;
            study.cards_view = true;
            study.home_view = true;
            study.ready_bookmarks = Some(12);
            if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("home-ready.raw"))
                    .unwrap();
            }
            study.home_view = false;
            study.load(&r, &[("駅".into(), "station".into())], false);
            study.transcript = true;
            study.bookmarks = true;
            study.revealed = true;
            study.book.schedule = Some(crate::schedule::Schedule::default());
            study.book.restart_cards(false);
            assert_eq!(study.book.due, 1);
            if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("review-plan.raw"))
                    .unwrap();
            }
        }
    }
}
