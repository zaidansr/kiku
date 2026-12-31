//! Subtitle lookahead. Lines up a subtitle file with what KotoBar hears, so the
//! next line is known before it is spoken, in any player.
//!
//! Platform neutral on purpose: callers pass text and a millisecond clock.

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start: i64,
    pub end: i64,
    pub text: String,
}

fn timestamp(s: &str) -> Option<i64> {
    let s = s.trim().replace(',', ".");
    let (clock, fraction) = s.split_once('.').unwrap_or((&s, "0"));
    let mut seconds = 0i64;
    let parts: Vec<_> = clock.split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    for part in parts {
        let n: i64 = part.trim().parse().ok()?;
        if !(0..=999).contains(&n) {
            return None;
        }
        seconds = seconds * 60 + n;
    }
    let digits: String = fraction.chars().take_while(char::is_ascii_digit).take(3).collect();
    let scale = 10i64.pow(3 - digits.len() as u32);
    Some(seconds * 1000 + digits.parse::<i64>().unwrap_or(0) * scale)
}

/// Keep only what is spoken: no markup, speaker names, readings or music notes.
fn spoken(raw: &str) -> String {
    let mut out = String::new();
    let mut closing: Vec<char> = Vec::new();
    for c in raw.chars() {
        if closing.last() == Some(&c) {
            closing.pop();
            continue;
        }
        let close = match c {
            '<' => Some('>'),
            '{' => Some('}'),
            '（' => Some('）'),
            '(' => Some(')'),
            '［' => Some('］'),
            '[' => Some(']'),
            _ => None,
        };
        if let Some(close) = close {
            closing.push(close);
        } else if closing.is_empty() && !matches!(c, '♪' | '♬' | '≪' | '≫' | '\u{200e}' | '\u{202a}' | '\u{202c}') {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Read SRT, WebVTT or ASS text. Unreadable blocks are skipped.
pub fn parse(text: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut add = |start: Option<i64>, end: Option<i64>, body: &str| {
        let (Some(start), Some(end)) = (start, end) else { return };
        let text = spoken(body);
        if end > start && !text.is_empty() {
            cues.push(Cue { start, end, text });
        }
    };
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(event) = line.strip_prefix("Dialogue:") {
            let fields: Vec<_> = event.splitn(10, ',').collect();
            if fields.len() == 10 {
                let body = fields[9].replace("\\N", " ").replace("\\n", " ").replace("\\h", " ");
                add(timestamp(fields[1]), timestamp(fields[2]), &body);
            }
        } else if let Some((from, to)) = line.split_once("-->") {
            let to = to.split_whitespace().next().unwrap_or("");
            let mut body = String::new();
            while let Some(next) = lines.next_if(|l| !l.trim().is_empty() && !l.contains("-->")) {
                body.push_str(next);
                body.push(' ');
            }
            add(timestamp(from), timestamp(to), &body);
        }
    }
    cues.sort_by_key(|c| (c.start, c.end));
    cues.dedup();
    cues
}

/// Characters worth comparing, each with its byte range end in the source.
fn letters(s: &str) -> Vec<(char, usize)> {
    s.char_indices()
        .filter(|(_, c)| c.is_alphanumeric())
        .map(|(i, c)| {
            // Speech recognition and subtitles disagree on katakana for emphasis.
            let folded = match c {
                'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
                'Ａ'..='ｚ' | '０'..='９' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
                _ => c,
            };
            (folded.to_ascii_lowercase(), i + c.len_utf8())
        })
        .collect()
}

/// Longest common subsequence length, and how much of `b` it reaches.
fn common(a: &[(char, usize)], b: &[(char, usize)]) -> (usize, usize) {
    let mut row = vec![0usize; b.len() + 1];
    for x in a {
        let mut diagonal = 0;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if x.0 == y.0 { diagonal + 1 } else { above.max(row[j]) };
            diagonal = above;
        }
    }
    let best = row[b.len()];
    (best, row.iter().position(|&n| n == best).unwrap_or(0))
}

fn similarity(a: &[(char, usize)], b: &[(char, usize)]) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.;
    }
    2. * common(a, b).0 as f32 / (a.len() + b.len()) as f32
}

const NEAR_MS: i64 = 1500;
const LEAD_MS: i64 = 1500;
const MATCH: f32 = 0.6;

pub struct Lookahead {
    cues: Vec<Cue>,
    keys: Vec<Vec<(char, usize)>>,
    /// Clock time of subtitle time zero.
    offset: Option<i64>,
    /// Where the offset would be if the player was paused during a silence.
    resumed: Option<i64>,
    vote: Option<i64>,
    misses: u32,
}
impl Lookahead {
    pub fn new(cues: Vec<Cue>) -> Self {
        let keys = cues.iter().map(|c| letters(&c.text)).collect();
        Self { cues, keys, offset: None, resumed: None, vote: None, misses: 0 }
    }
    pub fn synced(&self) -> bool {
        self.offset.is_some() && self.resumed.is_none()
    }
    /// Forget the position, for example when listening restarts.
    pub fn reset(&mut self) {
        self.offset = None;
        self.resumed = None;
        self.vote = None;
        self.misses = 0;
    }
    /// Total digital silence usually means the player was paused. Trust
    /// neither position until a line confirms one of them.
    pub fn silence(&mut self, ms: i64) {
        if let Some(offset) = self.offset {
            self.resumed = Some(self.resumed.unwrap_or(offset) + ms);
        }
    }
    fn near(&self, offset: i64, start: i64) -> impl Iterator<Item = usize> + '_ {
        let at = start - offset;
        let from = self.cues.partition_point(|c| c.start < at - NEAR_MS);
        (from..self.cues.len()).take_while(move |&i| self.cues[i].start <= at + NEAR_MS)
    }
    /// A confirmed line began at `start`. Returns the subtitle's wording when
    /// the line covers one whole cue, or a few in a row.
    pub fn confirm(&mut self, heard: &str, start: i64) -> Option<String> {
        let key = letters(heard);
        if key.len() < 3 {
            return None;
        }
        for offset in [self.offset, self.resumed].into_iter().flatten() {
            let mut best = (MATCH, 0, 0);
            for i in self.near(offset, start) {
                let mut joined = Vec::new();
                for j in i..self.cues.len().min(i + 3) {
                    joined.extend_from_slice(&self.keys[j]);
                    let score = similarity(&key, &joined);
                    if score > best.0 {
                        best = (score, i, j + 1);
                    }
                }
            }
            if best.2 > 0 {
                let (_, from, to) = best;
                self.offset = Some(start - self.cues[from].start);
                self.resumed = None;
                self.vote = None;
                self.misses = 0;
                let length: usize = self.keys[from..to].iter().map(Vec::len).sum();
                // A phrase cut at a pause covers part of a cue. Keep what was
                // heard rather than showing the whole cue twice.
                let whole = key.len() * 10 >= length * 7 && length * 10 >= key.len() * 7;
                return whole.then(|| {
                    self.cues[from..to].iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ")
                });
            }
        }
        self.search(&key, start);
        None
    }
    fn search(&mut self, key: &[(char, usize)], start: i64) {
        self.misses += 1;
        if self.misses >= 3 {
            self.offset = None;
            self.resumed = None;
        }
        if key.len() < 4 {
            return;
        }
        let mut scores: Vec<_> = self
            .keys
            .iter()
            .enumerate()
            // Skip lines whose length alone rules out a match.
            .filter(|(_, k)| k.len() * 2 >= key.len() && key.len() * 2 >= k.len())
            .map(|(i, k)| (similarity(key, k), i))
            .filter(|s| s.0 >= MATCH)
            .collect();
        scores.sort_by(|a, b| b.0.total_cmp(&a.0));
        let offset = |i: usize| start - self.cues[i].start;
        // Two lines in a row that agree on the position are convincing, even
        // when each one alone could be said elsewhere in the episode.
        if let Some(vote) = self.vote {
            if let Some(&(_, i)) = scores.iter().find(|s| (offset(s.1) - vote).abs() <= NEAR_MS) {
                self.offset = Some(offset(i));
                self.resumed = None;
                self.vote = None;
                self.misses = 0;
                return;
            }
        }
        let Some(&(score, i)) = scores.first() else { return };
        let unique = scores.get(1).is_none_or(|next| next.0 + 0.2 < score);
        if unique && score >= 0.8 && key.len() >= 8 {
            self.offset = Some(offset(i));
            self.resumed = None;
            self.vote = None;
            self.misses = 0;
        } else if unique {
            self.vote = Some(offset(i));
        }
    }
    /// Split the current cue into the part already heard and the part to come.
    pub fn complete(&self, heard: &str, start: i64) -> Option<(String, String)> {
        let offset = self.offset.filter(|_| self.resumed.is_none())?;
        let key = letters(heard);
        if key.len() < 2 {
            return None;
        }
        let mut best: Option<(f32, usize, usize)> = None;
        for i in self.near(offset, start) {
            let cue = &self.keys[i];
            // Compare with only as much of the cue as could have been said.
            let reach = cue.len().min(key.len() + 2);
            let (shared, end) = common(&key, &cue[..reach]);
            // Recognition may spell out a word the subtitle writes in kanji, so
            // weigh both lengths instead of only what was heard.
            let score = 2. * shared as f32 / (key.len() + end) as f32;
            if score >= MATCH && best.is_none_or(|(s, ..)| score > s) {
                best = Some((score, i, end));
            }
        }
        let (_, i, end) = best?;
        let (text, split) = (&self.cues[i].text, self.keys[i][end - 1].1);
        let rest = &text[split..];
        if !rest.chars().any(char::is_alphanumeric) {
            return None;
        }
        Some((text[..split].to_owned(), rest.to_owned()))
    }
    /// The line about to be spoken, shown until its first words are heard.
    pub fn upcoming(&self, now: i64) -> Option<&str> {
        let offset = self.offset.filter(|_| self.resumed.is_none() && self.misses == 0)?;
        let at = now - offset;
        let i = self.cues.partition_point(|c| c.start + 600 <= at);
        let cue = self.cues.get(i)?;
        (cue.start - at <= LEAD_MS).then_some(cue.text.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRT: &str = "\u{feff}1\r\n00:00:01,000 --> 00:00:03,000\r\n（猫猫）毒殺騒ぎの\r\n<i>黒幕は誰だ？</i>\r\n\r\n2\r\n00:00:05,500 --> 00:00:07,000\r\n薬(くすり)を持ってきてください\r\n\r\n3\r\n00:00:09,000 --> 00:00:10,000\r\n♪〜\r\n\r\n4\r\n00:00:12,000 --> 00:00:14,000\r\n今日はもう帰りましょう\r\n";

    #[test]
    fn reads_common_subtitle_formats() {
        let cues = parse(SRT);
        assert_eq!(cues[0], Cue { start: 1000, end: 3000, text: "毒殺騒ぎの 黒幕は誰だ？".into() });
        assert_eq!(cues[1].text, "薬を持ってきてください");
        let vtt = parse("WEBVTT\n\n01:02.5 --> 01:04.000 align:start\nはい\n");
        assert_eq!(vtt, [Cue { start: 62500, end: 64000, text: "はい".into() }]);
        let ass = parse("Dialogue: 0,0:00:01.50,0:00:02.00,Default,,0,0,0,,{\\an8}待って、\\Nお願い");
        assert_eq!(ass, [Cue { start: 1500, end: 2000, text: "待って、 お願い".into() }]);
        assert!(parse("not subtitles\n99:99 --> nonsense\n").is_empty());
    }

    #[test]
    fn finds_the_position_by_ear_and_looks_ahead() {
        let mut l = Lookahead::new(parse(SRT));
        assert_eq!(l.upcoming(101_000), None);
        // Recognition mishears one word, 100 seconds into the clock.
        assert_eq!(l.confirm("毒殺騒ぎの黒幕は誰か", 101_000), None);
        assert!(l.synced());
        assert_eq!(l.upcoming(103_000), None);
        assert_eq!(l.upcoming(104_200), Some("薬を持ってきてください"));
        let (said, rest) = l.complete("薬を持って", 105_450).unwrap();
        assert_eq!((said.as_str(), rest.as_str()), ("薬を持って", "きてください"));
        assert_eq!(l.confirm("クスリを持ってきて下さい", 105_450).as_deref(), Some("薬を持ってきてください"));
    }

    #[test]
    fn does_not_repeat_a_cue_that_was_heard_in_two_parts() {
        let mut l = Lookahead::new(parse(SRT));
        l.confirm("毒殺騒ぎの黒幕は誰だ", 1000);
        assert_eq!(l.confirm("薬を持って", 5500), None);
        assert!(l.synced());
    }

    #[test]
    fn hides_predictions_after_a_pause_until_a_line_confirms_it() {
        let mut l = Lookahead::new(parse(SRT));
        l.confirm("毒殺騒ぎの黒幕は誰だ", 1000);
        l.silence(60_000);
        assert_eq!(l.upcoming(5000), None);
        l.confirm("薬を持ってきてください", 65_500);
        assert_eq!(l.upcoming(71_000), Some("今日はもう帰りましょう"));
    }

    #[test]
    fn gives_up_when_the_file_does_not_match() {
        let mut l = Lookahead::new(parse(SRT));
        l.confirm("毒殺騒ぎの黒幕は誰だ", 1000);
        for at in [5500, 7000, 9000] {
            assert_eq!(l.confirm("全然違う番組を見ています", at), None);
        }
        assert!(!l.synced());
        assert_eq!(l.upcoming(11_000), None);
    }

    #[test]
    fn a_common_short_line_needs_a_second_match() {
        let mut l = Lookahead::new(parse(
            "00:01.000 --> 00:02.000\nそうですね\n\n00:05.000 --> 00:06.000\n行きましょう\n\n00:30.000 --> 00:31.000\nそうですね\n",
        ));
        l.confirm("行きましょう", 105_000);
        assert!(!l.synced());
        l.confirm("そうですね", 130_000);
        assert!(l.synced());
    }
}
