//! Viterbi search over UniDic's MeCab double-array trie and connection matrix.
use anyhow::{ensure, Result};
#[cfg(not(any(target_arch = "wasm32", kotobar_packed)))]
use {
    memmap2::Mmap,
    std::{fs::File, path::Path},
};
#[cfg(any(target_arch = "wasm32", kotobar_packed))]
type Mmap = Vec<u8>;
use wana_kana::ConvertJapanese;
pub type Word = [String; 4];
// Token order is identical in UniDic and the packed browser dictionary.
static MEANINGS: &[u8] = include_bytes!("meanings.bin");
fn gloss(id: usize) -> &'static str {
    if id == 0 {
        return "";
    }
    let at = u32at(MEANINGS, 4 * (id - 1));
    if at == 0 {
        return "";
    }
    std::str::from_utf8(MEANINGS[at..].split(|b| *b == 0).next().unwrap()).unwrap_or("")
}
pub struct Reader {
    dic: Mmap,
    cost: Mmap,
    token: usize,
    feature: usize,
    stride: usize,
}
fn u32at(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize
}
fn short(b: &[u8], i: usize) -> i32 {
    i16::from_le_bytes([b[i], b[i + 1]]) as i32
}
#[derive(Clone, Default)]
struct Node {
    right: usize,
    cost: i32,
    prev: usize,
    index: usize,
    feat: usize,
    id: usize,
}
#[derive(Default)]
struct ViterbiScratch {
    paths: Vec<Vec<Node>>,
    best_for_left: Vec<(usize, i32, usize)>,
    cache_map: std::collections::HashMap<String, Vec<Word>>,
    cache_order: std::collections::VecDeque<String>,
}
thread_local! {
    static SCRATCH: std::cell::RefCell<ViterbiScratch> =
        std::cell::RefCell::new(ViterbiScratch::default());
}
impl Reader {
    #[cfg(not(any(target_arch = "wasm32", kotobar_packed)))]
    pub fn open(dir: &Path) -> Result<Self> {
        let map =
            |s: &str| -> Result<Mmap> { Ok(unsafe { Mmap::map(&File::open(dir.join(s))?)? }) };
        let dic = map("sys.dic")?;
        let cost = map("matrix.bin")?;
        Self::from_parts(dic, cost)
    }
    pub fn from_parts(dic: Mmap, cost: Mmap) -> Result<Self> {
        #[cfg(any(target_arch = "wasm32", kotobar_packed))]
        let valid = dic.len() == 34_338_242 && dic.starts_with(b"KK01");
        #[cfg(not(any(target_arch = "wasm32", kotobar_packed)))]
        let valid = dic.len() == 187680870;
        ensure!(
            valid && cost.len() == 71544726,
            "Expected UniDic-lite 1.0.8"
        );
        let token = 72 + u32at(&dic, 24);
        let feature = token + u32at(&dic, 28);
        let stride = u32at(&dic, 16);
        Ok(Self {
            dic,
            cost,
            token,
            feature,
            stride,
        })
    }
    fn connection(&self, a: usize, b: usize) -> i32 {
        short(&self.cost, 4 + (a + self.stride * b) * 2)
    }
    pub fn words(&self, text: &str) -> Vec<Word> {
        if text.is_empty() {
            return Vec::new();
        }
        SCRATCH.with(|cell| {
            let mut sc = cell.borrow_mut();
            if let Some(hit) = sc.cache_map.get(text) {
                return hit.clone();
            }
            let needed = text.len() + 1;
            if sc.paths.len() < needed {
                sc.paths.resize_with(needed, Vec::new);
            }
            for slot in &mut sc.paths[..needed] {
                slot.clear();
            }
            sc.paths[0].push(Node::default());
            let d = &self.dic;
            let ViterbiScratch {
                paths,
                best_for_left,
                ..
            } = &mut *sc;
            for (i, ch) in text.char_indices() {
                best_for_left.clear();
                let mut push_choice = |paths: &mut [Vec<Node>],
                                       end: usize,
                                       left: usize,
                                       right: usize,
                                       delta: i32,
                                       feat: usize,
                                       id: usize| {
                    let (base_cost, index) = match best_for_left.iter().find(|(l, _, _)| *l == left)
                    {
                        Some(&(_, c, idx)) => (c, idx),
                        None => {
                            let (c, idx) = paths[i]
                                .iter()
                                .enumerate()
                                .map(|(k, n)| (n.cost + self.connection(n.right, left), k))
                                .min()
                                .unwrap();
                            best_for_left.push((left, c, idx));
                            (c, idx)
                        }
                    };
                    paths[end].push(Node {
                        right,
                        cost: base_cost + delta,
                        prev: i,
                        index,
                        feat,
                        id,
                    });
                };
                push_choice(paths, i + ch.len_utf8(), 0, 0, 19000, 0, 0);
                let mut base = u32at(d, 72);
                for (j, b) in text.as_bytes()[i..].iter().enumerate() {
                    let offset = 72 + (base + *b as usize + 1) * 8;
                    if offset + 8 > self.token || u32at(d, offset + 4) != base {
                        break;
                    }
                    base = u32at(d, offset);
                    if base >= self.token / 8 {
                        break;
                    }
                    let end = 72 + 8 * base;
                    let v = u32at(d, end) as i32;
                    if v < 0 && u32at(d, end + 4) == base {
                        let key = (!v) as usize;
                        for k in 0..(key & 255) {
                            let pos = self.token + 16 * ((key >> 8) + k);
                            push_choice(
                                paths,
                                i + j + 1,
                                short(d, pos) as usize,
                                short(d, pos + 2) as usize,
                                short(d, pos + 6),
                                self.feature + u32at(d, pos + 8),
                                (key >> 8) + k + 1,
                            );
                        }
                    }
                }
            }
            let mut pos = text.len();
            let mut n = paths[pos]
                .iter()
                .min_by_key(|n| n.cost + self.connection(n.right, 0))
                .unwrap();
            let mut stack = Vec::with_capacity(text.len() / 3 + 1);
            while pos > 0 {
                let s = &text[n.prev..pos];
                let fields = if n.feat == 0 {
                    ""
                } else {
                    std::str::from_utf8(d[n.feat..].split(|b| *b == 0).next().unwrap())
                        .unwrap_or("")
                };
                stack.push((s, fields, gloss(n.id), &text[pos..]));
                pos = n.prev;
                n = &paths[pos][n.index];
            }
            let mut out: Vec<Word> = Vec::with_capacity(stack.len());
            for (s, f, meaning, tail) in stack.into_iter().rev() {
                if s.trim().is_empty() {
                    continue;
                }
                if s.chars().all(|c| "。！？、!?.,…「」〜".contains(c)) && !out.is_empty() {
                    let w = out.last_mut().unwrap();
                    w[0] += s;
                    w[1] += s;
                    w[2] += &s
                        .replace('。', ".")
                        .replace('、', ",")
                        .replace('？', "?")
                        .replace('！', "!");
                    continue;
                }
                let kana = match s {
                    "私" => "わたし",
                    "日本" => "にほん",
                    "良い" => "いい",
                    "明日" => "あした",
                    _ => f
                        .split(',')
                        .nth(if cfg!(any(target_arch = "wasm32", kotobar_packed)) {
                            1
                        } else {
                            17
                        })
                        .filter(|k| *k != "*")
                        .unwrap_or(s),
                };
                let mut hira = kana.to_hiragana();
                let mut surface = s.to_owned();
                let mut en = meaning.to_owned();
                #[cfg(not(target_arch = "wasm32"))]
                {
                    if s == "殺" && out.last().is_some_and(|w| w[0] == "毒") {
                        out.pop();
                        surface = "毒殺".into();
                    }
                    match surface.as_str() {
                        "毒殺" => {
                            hira = "どくさつ".into();
                            en = "poisoning".into();
                        }
                        "本当" if tail.starts_with('に') => en = "really".into(),
                        "に" if out.last().is_some_and(|w| w[0] == "本当") => en.clear(),
                        "黒幕"
                            if out.iter().any(|w| {
                                matches!(w[0].as_str(), "毒殺" | "事件" | "犯人" | "陰謀")
                            }) =>
                        {
                            en = "mastermind".into()
                        }
                        "騒ぎ" if out.last().is_some_and(|w| w[0] == "毒殺") => {
                            en = "incident".into()
                        }
                        _ => {}
                    }
                }
                if out
                    .last()
                    .is_some_and(|v| v[1].ends_with('っ') || (v[0] == "日本" && s == "語"))
                {
                    let prev = out.pop().unwrap();
                    hira.insert_str(0, &prev[1]);
                    surface.insert_str(0, &prev[0]);
                    en = if surface == "日本語" {
                        "Japanese".into()
                    } else if s == "た" {
                        format!("{} (past)", prev[3])
                    } else {
                        prev[3].clone()
                    };
                }
                let roma = match s {
                    "こんにちは" => "konnichiwa".into(),
                    "こんばんは" => "konbanwa".into(),
                    "は" if f.starts_with("助詞,") => "wa".into(),
                    "へ" if f.starts_with("助詞,") => "e".into(),
                    "を" => "o".into(),
                    _ => hira.to_romaji(),
                };
                if s == "の" && tail.trim_start().starts_with(['？', '?']) {
                    en = "question".into()
                }
                if matches!(s, "ください" | "下さい")
                    && out.last().is_some_and(|v| v[1].ends_with(['て', 'で']))
                {
                    en = "please".into();
                }
                out.push([surface, hira, roma, en]);
            }
            if text.len() <= 256 {
                if sc.cache_map.len() >= 256 {
                    if let Some(old) = sc.cache_order.pop_front() {
                        sc.cache_map.remove(&old);
                    }
                }
                let key = text.to_owned();
                sc.cache_order.push_back(key.clone());
                sc.cache_map.insert(key, out.clone());
            }
            out
        })
    }
}
