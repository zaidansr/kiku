use crate::{
    paint::{self, wide, Canvas},
    reading::{Reader, Word},
};
use std::{cell::Cell, collections::HashSet, mem::zeroed};
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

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
fn finish_key(key: usize, has_deck: bool, has_missed: bool) -> Option<i32> {
    match key {
        0x4e if has_deck => Some(110),
        0x52 if has_missed => Some(430),
        13 | 32 => Some(if has_missed { 430 } else { 110 }),
        _ => None,
    }
}
impl Book {
    fn field(&self) -> usize {
        if self.kana { 1 } else { 3 }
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
            return finish_key(key, !self.deck.is_empty(), !self.missed.is_empty())
                .map(|x| (x, 434));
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
    Pro,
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
            Pro,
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
            Self::Pro => (205.,18.,137.,34.),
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
            if (y < 56 && x < 205 && HOME.get()) || y < 9 || x < 8 || x > 566 {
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
unsafe fn hover_rect(c: &Canvas, x: f32, y: f32, w: f32, h: f32, r: f32, normal: u32, hot: u32) {
    c.rounded(x, y, w, h, r, if hovering(x, y, w, h) { hot } else { normal });
}
unsafe fn shortcut_button(c: &Canvas, s: &str, key: &str, x: f32, y: f32, w: f32, col: u32) {
    let bg = if col != BUTTON {
        col
    } else if hovering(x, y, w, 50.) {
        0xffdce8e2
    } else {
        BUTTON
    };
    c.rounded(x, y, w, 50., 12., bg);
    let key_width = if key.len() > 1 { 54. } else { 23. };
    let foreground = if col == BUTTON { INK } else { BG };
    let key_bg = match col {
        GREEN => 0xff267e6c,
        BUTTON => 0xfffbfcfb,
        _ => 0xff903831,
    };
    c.rounded(x + 11., y + 13., key_width, 24., 6., key_bg);
    c.text(key, x + 11. + key_width / 2., y + 25., 12., foreground, true, false);
    let span = w - key_width - 30.;
    let width = paint::measure_text(s, 15., true, true);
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
    unsafe fn show_centered(&self, area: RECT) {
        let x = area.left + (area.right - area.left - W).max(0) / 2;
        let y = area.top + (area.bottom - area.top - H).max(0) / 2;
        self.draw().show(self.hwnd, x, y);
        SetForegroundWindow(self.hwnd);
    }
    unsafe fn repaint(&self) {
        let mut rect = zeroed();
        GetWindowRect(self.hwnd, &mut rect);
        self.draw().show(self.hwnd, rect.left, rect.top);
    }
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
        self.show_centered(area);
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
        self.show_centered(area);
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
        c.left("KotoBar", 69., 35., 24., INK, true);
        c.left(
            &format!("Quick tour   /   {} of 3", page + 1),
            185.,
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
                "Drag the KotoBar logo to move captions. Use − and + to resize.",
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
            hover_rect(&c, 26., 403., 95., 46., 13., BUTTON, 0xffdce8e2);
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
        hover_rect(&c, 402., 403., 146., 46., 13., GREEN, 0xff094c40);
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
            c.text("Tab to move   ·   Enter to select", 237., 35., 12., DIM, true, false);
        }
        c.brand(24., 18., 34., 0.);
        c.left("KotoBar", 69., 35., 25., INK, true);
        hover_rect(&c, 205.,18.,137.,34.,10.,BUTTON,0xffdce8e2);
        c.text(if crate::pro::active() {"Pro active"} else {"Activate Pro"},273.,35.,13.,GREEN,true,false);
        hover_rect(&c, 352., 18., 105., 34., 10., BUTTON, 0xffdce8e2);
        c.icon(paint::Icon::Guide, 370., 35., 17., GREEN);
        c.text("Quick tour", 416., 35., 13., INK, true, false);
        c.text("−", 493., 33., 23., DIM, false, false);
        c.text("×", 541., 33., 24., INK, false, false);
        hover_rect(&c, 24., 76., 526., 144., 17., INK, 0xff213e47);
        c.left("Live Japanese captions", 44., 110., 25., 0xffffffff, true);
        c.left("Use Record on the bar to save a transcript.", 44., 141., 14., 0xffd1dedc, false);
        c.rounded(44., 167., 151., 34., 9., 0xfff5f8f3);
        c.text("Launch bar  →", 119., 184., 14., INK, true, false);
        for (i, h) in [9., 19., 34., 45., 24., 17., 31., 13., 8.].iter().enumerate() {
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
            let card_bg = if hovering(x, 234., 256., 116.) { 0xffeef4f0 } else { 0xffffffff };
            c.rounded(x + 1., 235., 254., 114., 14., card_bg);
            c.rounded(x + 17., 250., 31., 31., 8., 0xffe5f0eb);
            if x < 100. {
                c.rounded(x + 27., 257., 14., 16., 3., GREEN);
                c.rounded(x + 22., 262., 15., 13., 3., 0xffe5f0eb);
                c.rounded(x + 23., 263., 13., 11., 2., GREEN);
                c.rounded(x + 25., 265., 9., 7., 1., 0xffe5f0eb);
            } else {
                for i in 0..3 {
                    c.rounded(x + 24., 258. + i as f32 * 6., 17. - i as f32 * 3., 2., 1., GREEN);
                }
            }
            c.text(count, x + 224., 263., 12., 0xff7a8b8a, false, false);
            c.left(title, x + 17., 299., 21., INK, true);
            c.left(desc, x + 17., 328., 13., DIM, false);
        }
        if let Some(due) = self.ready_bookmarks {
            hover_rect(&c, 24., 359., 256., 34., 9., 0xffffedcd, 0xffffdf9f);
            c.star(44., 376., 0xffae620a, true);
            c.left("Bookmarks", 62., 376., 15., INK, true);
            let hint = if due == 0 { "Extra practice".to_string() } else { format!("{due} ready") };
            c.text(&hint, 217., 376., 13., 0xff855011, true, false);
            hover_rect(&c, 294., 359., 256., 34., 9., 0xffe5efe9, 0xffd4e9df);
            c.icon(paint::Icon::File, 315., 376., 17., GREEN);
            c.left("Transcripts", 333., 376., 15., INK, true);
            c.text("Open  →", 501., 376., 13., GREEN, true, false);
        } else {
            hover_rect(&c, 24., 359., 526., 34., 9., 0xffedf1ed, 0xffe4eeea);
            c.icon(paint::Icon::File, 44., 376., 17., GREEN);
            c.left("Transcripts", 62., 376., 15., INK, true);
            c.left("Bookmarks and sessions", 163., 376., 13., DIM, false);
            c.text("Open library  →", 479., 376., 13., GREEN, true, false);
        }
        c.left("Keep audio clips", 25., 418., 15., INK, true);
        c.left("Optional · saved only on this PC", 25., 443., 12., DIM, false);
        c.text(&format!("{} clips", self.archive.clips.len()), 395., 425., 13., DIM, false, false);
        c.pill(457., 408., 72., 30., if self.record { GREEN } else { 0xffdde4df });
        c.pill(if self.record { 503. } else { 461. }, 412., 22., 22., 0xffffffff);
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
            c.fitted(s, x, y, z, 484., col, true, true);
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
        let x = if b.deck.is_empty() || (self.card().is_some() && !self.revealed) {
            matches!(key, 13 | 32).then_some(280)
        } else if self.card().is_none() {
            finish_key(key, true, !b.missed.is_empty())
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
        let hwnd = crate::paint::create_window(
            "KotoBarStudyWindow",
            "KotoBar",
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            W,
            H,
            Some(handler),
            true,
        );
        anyhow::ensure!(!hwnd.is_null(), "Could not open KotoBar Study");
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
        self.show_centered(area);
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
            self.repaint();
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
            if (18..52).contains(&y) && (205..342).contains(&x) {
                if !crate::pro::active() && MessageBoxW(self.hwnd,wide("Copy your lifetime key from your email. Read the key from your clipboard now?").as_ptr(),wide("Activate Pro").as_ptr(),MB_YESNO)==IDYES {
                    let text = String::from_utf16_lossy(&crate::transcripts::pasted_text(self.hwnd));
                    if let Err(e)=crate::pro::activate(text.trim()){crate::ui::error(&e.to_string());}
                }
                if crate::pro::active(){
                    MessageBoxW(self.hwnd,wide("Lifetime Pro active. Export flashcards in Transcripts to include matching Revision audio. Restart the CUDA build to enable GPU acceleration on supported hardware.").as_ptr(),wide("KotoBar Pro").as_ptr(),MB_OK);
                }
            }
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
                wide("KotoBar").as_ptr(),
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
                    wide("KotoBar revision").as_ptr(),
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
        self.repaint();
        Action::None
    }

    unsafe fn draw(&self) -> Canvas {
        REGIONS.with_borrow_mut(|regions| regions.clear());
        HOME.set(self.home_view);
        DASHBOARD.set(self.home_view && self.tour.is_none());
        if self.home_view {
            return match self.tour {
                Some(page) => self.guide(page),
                None => self.dashboard(),
            };
        }
        let b = &self.book;
        let c = Canvas::paper(W, H);
        c.background(BG);
        let label = |s: &str, x: f32, y: f32, size: f32, color, max: f32| {
            c.fitted(s, x, y, size, max, color, true, true);
        };
        let btn = |s: &str, x: f32, y: f32, w: f32, h: f32, color| {
            let fill = if color == BUTTON && hovering(x, y, w, h) {
                0xffdce8e2
            } else if y < 55. && color == GREEN {
                INK
            } else if y == 65. && color == BUTTON {
                0xffe4efea
            } else {
                color
            };
            c.rounded(x, y, w, h, if y < 55. { 9. } else { 12. }, fill);
            let width = paint::measure_text(s, 16., true, true);
            let mut offset = 0.;
            if y == 12. {
                use paint::Icon::*;
                let icon = match s {
                    "Home" => Home,
                    "Flashcards" => Cards,
                    "Quiz" => Quiz,
                    _ => Book,
                };
                c.icon(icon, x + 18., y + h / 2., 17., if color == BUTTON { GREEN } else { BG });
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
        for (name, x, w, active) in [
            ("Home", 12., 102., false),
            ("Revision", 125., 116., !self.cards_view && !b.practice),
            ("Flashcards", 248., 117., self.cards_view),
            ("Quiz", 373., 107., b.practice),
        ] {
            btn(name, x, 12., w, 39., if active { GREEN } else { BUTTON });
        }
        label("×", 545., 31., 24., INK, 30.);
        let source_label = if self.transcript {
            "‹ Transcripts"
        } else if self.library {
            "Audio clips  ⇄"
        } else if self.sample {
            "Samples  ⇄"
        } else {
            "Recent captions  ⇄"
        };
        btn(source_label, 22., 65., 159., 38., BUTTON);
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
#[path = "../tests/unit/study.rs"]
mod tests;
