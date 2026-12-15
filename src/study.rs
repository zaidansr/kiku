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
const WHITE: u32 = 0xfff7f9ff;
const MINT: u32 = 0xff78efd0;
const DIM: u32 = 0xffbac4d4;
const BG: u32 = 0xff181b24;
const BUTTON: u32 = 0xff303644;
const PEACH: u32 = 0xffffad99;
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
thread_local! {static HIT:Cell<Option<(i32,i32)>>=const{Cell::new(None)};}
unsafe extern "system" fn handler(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_CLOSE => {
            ShowWindow(h, SW_HIDE);
            0
        }
        WM_KEYDOWN if w == 27 => {
            ShowWindow(h, SW_HIDE);
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (l as i16 as i32, (l >> 16) as i16 as i32);
            if y < 56 && x < 180 {
                SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            } else if y < 54 && x >= 520 {
                ShowWindow(h, SW_HIDE);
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
    book: Book,
    sample: bool,
    source: Vec<Row>,
}
impl Study {
    pub unsafe fn new() -> anyhow::Result<Self> {
        let name = wide("KikuStudyWindow");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(handler);
        wc.lpszClassName = name.as_ptr();
        wc.hInstance = GetModuleHandleW(null());
        wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            name.as_ptr(),
            wide("Kiku Study").as_ptr(),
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
            book: Book::default(),
            sample: false,
            source: vec![],
        })
    }
    fn load(&mut self, r: &Reader, history: &[Row], sample: bool) {
        self.source = history.to_vec();
        self.sample = sample || history.is_empty();
        let mut lines = vec![];
        if !self.sample {
            for (jp, en) in history.iter().rev() {
                let ws = r.words(jp);
                for group in ws.chunks(6) {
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
        if self.book.lines.is_empty() || self.source != history {
            self.load(r, history, false)
        }
        self.book.practice = practice;
        let x = area.left + (area.right - area.left - W).max(0) / 2;
        let y = area.top + (area.bottom - area.top - H).max(0) / 2;
        self.draw().show(self.hwnd, x, y);
        SetForegroundWindow(self.hwnd);
    }
    pub unsafe fn poll(&mut self, r: &Reader, history: &[Row]) {
        if let Some((x, y)) = HIT.take() {
            if IsWindowVisible(self.hwnd) == 0 {
                return;
            }
            if self.book.practice
                && self.book.deck.is_empty()
                && (411..461).contains(&y)
                && (22..235).contains(&x)
            {
                self.load(r, history, true);
            } else if (65..104).contains(&y) && (22..181).contains(&x) {
                if history.is_empty() {
                    MessageBoxW(self.hwnd,wide("Click Listen and play Japanese audio to collect captions. Then choose this switch again.").as_ptr(),wide("No captions yet").as_ptr(),MB_OK|MB_ICONINFORMATION);
                    return;
                }
                self.load(r, history, !self.sample)
            } else {
                self.book.click(x, y)
            }
            let mut rect = zeroed();
            GetWindowRect(self.hwnd, &mut rect);
            self.draw().show(self.hwnd, rect.left, rect.top)
        }
    }
    unsafe fn draw(&self) -> Canvas {
        let b = &self.book;
        let c = Canvas::new(W, H);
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
            c.pill(x, y, w, h, color);
            let width = c.text(s, -5000., -100., 16., 0, true, true);
            let size = 16. * ((w - 22.) / width.max(1.)).min(1.);
            c.text(
                s,
                x + w / 2.,
                y + h / 2.,
                size,
                if color == BUTTON { WHITE } else { BG },
                true,
                false,
            );
        };
        label("Kiku   /   Study", 89., 31., 18., WHITE, 150.);
        btn(
            "Read",
            186.,
            12.,
            94.,
            39.,
            if b.practice { BUTTON } else { MINT },
        );
        btn(
            "Practice",
            286.,
            12.,
            116.,
            39.,
            if b.practice { MINT } else { BUTTON },
        );
        label("×", 545., 31., 24., WHITE, 30.);
        btn(
            if self.sample {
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
        if !b.practice {
            label(
                &format!("Phrase {} of {}", b.page + 1, b.lines.len()),
                454.,
                84.,
                16.,
                DIM,
                200.,
            );
            let (ws, en) = &b.lines[b.page];
            let (card, _) = paint::captions(ws, en, 546, 23.);
            c.study_card(&card);
            btn("Previous", 22., 411., 145., 50., BUTTON);
            btn("Practice", 200., 411., 174., 50., MINT);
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
                label(&word[0], 287., 173., 36., WHITE, 510.);
                let answer = &word[b.field()];
                for (i, s) in b.choices.iter().enumerate() {
                    let color = if b.pick.is_some() && s == answer {
                        MINT
                    } else if b.pick == Some(i) {
                        PEACH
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
                        if ok { MINT } else { PEACH },
                        518.,
                    );
                    label(
                        &format!("{}    ·    {}    ·    {}", word[1], word[2], word[3]),
                        287.,
                        380.,
                        18.,
                        WHITE,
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
                        MINT,
                    )
                }
            } else if total == 0 {
                label("No words for this quiz yet", 287., 187., 26., WHITE, 515.);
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
                    MINT,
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
                    WHITE,
                    520.,
                );
                btn("New round", 22., 411., 213., 50., BUTTON);
                if !b.missed.is_empty() {
                    btn("Retry missed words", 310., 411., 242., 50., MINT)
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
            study.load(
                &r,
                &[("日本語を勉強します".into(), "I study Japanese.".into())],
                false,
            );
            assert!(!study.sample);
            assert!(!study.book.deck.is_empty());
            study.draw().show(study.hwnd, -10000, -10000);
            assert_ne!(IsWindowVisible(study.hwnd), 0);
            SendMessageW(study.hwnd, WM_LBUTTONDOWN, 0, (30 << 16) + 310);
            study.poll(&r, &[]);
            assert!(study.book.practice);
            study.load(&r, &[], true);
            for (i, name) in ["read", "practice"].iter().enumerate() {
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
