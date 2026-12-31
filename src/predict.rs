//! Predictive Japanese caption completion and episode-level phrase memory.
//! Predicts high-confidence continuations mid-utterance so speculative English
//! translation can finish before the speaker completes the line.
use std::collections::VecDeque;

const MAX_HISTORY: usize = 256;

/// Set phrases whose ending is right at least 90% of the time in subtitle
/// dialogue. Check changes with scripts/sweep/predict_check.py.
const COMMON_PREFIXES: &[(&str, &str)] = &[
    ("おはようござ", "おはようございます"),
    ("申し訳ありま", "申し訳ありません"),
    ("申し訳ござい", "申し訳ございません"),
    ("ちょっと待っ", "ちょっと待って"),
    ("お待ちくださ", "お待ちください"),
    ("おかえりな", "おかえりなさい"),
    ("行ってきま", "行ってきます"),
    ("いってきま", "いってきます"),
    ("行ってらっ", "行ってらっしゃい"),
    ("いってらっ", "いってらっしゃい"),
    ("おやすみな", "おやすみなさい"),
    ("ごめんなさ", "ごめんなさい"),
    ("すみませ", "すみません"),
    ("お願いしま", "お願いします"),
    ("信じられな", "信じられない"),
    ("分かりまし", "分かりました"),
    ("わかりまし", "わかりました"),
    ("分かりませ", "分かりません"),
    ("わかりませ", "わかりません"),
    ("初めまし", "初めまして"),
    ("しょうがな", "しょうがない"),
    ("ありがとうございまし", "ありがとうございました"),
    ("ごめんな", "ごめんなさい"),
    ("すみま", "すみません"),
    ("すいま", "すいません"),
    ("分からな", "分からない"),
    ("わからな", "わからない"),
    ("なんてこっ", "なんてこった"),
    ("何てこっ", "何てこった"),
    ("どういうこ", "どういうこと"),
    ("どういう意", "どういう意味"),
    ("おめで", "おめでとう"),
    ("こんに", "こんにちは"),
    ("どういた", "どういたしまして"),
    ("申し訳あ", "申し訳ありません"),
    ("さような", "さようなら"),
    ("どうしよ", "どうしよう"),
    ("何でもな", "何でもない"),
    ("心配しない", "心配しないで"),
    ("そのとお", "そのとおり"),
    ("その通", "その通り"),
    ("行かなき", "行かなきゃ"),
    ("どうもあり", "どうもありがとう"),
    ("ありえな", "ありえない"),
    ("あり得な", "あり得ない"),
    ("かしこまり", "かしこまりました"),
    ("とんでもな", "とんでもない"),
    ("了解しま", "了解しました"),
    ("どうすればい", "どうすればいい"),
    ("調子はど", "調子はどう"),
    ("やめなさ", "やめなさい"),
];

#[derive(Default)]
pub struct Predictor {
    /// Most-recent-first confirmed Japanese utterances observed in this session.
    history: VecDeque<String>,
}

impl Predictor {
    pub fn clear(&mut self) {
        self.history.clear();
    }

    /// Remember a confirmed line, so it can be predicted when it recurs.
    pub fn observe(&mut self, line: &str) {
        let clean = line.trim();
        if clean.chars().count() < 3 {
            return;
        }
        if let Some(pos) = self.history.iter().position(|s| s == clean) {
            self.history.remove(pos);
        }
        self.history.push_front(clean.to_owned());
        self.history.truncate(MAX_HISTORY);
    }

    /// Given a partial draft, predict the full line. The guess is shown to the
    /// viewer, so stay quiet unless every known continuation agrees:
    /// 1) lines confirmed this session that begin the same way, once at least
    ///    a third of the line has been heard, or
    /// 2) set phrases with only one usual ending.
    pub fn predict_completion(&self, draft: &str) -> Option<String> {
        let draft = draft.trim();
        let heard = draft.chars().count();
        if heard < 3 {
            return None;
        }
        if heard >= 4 {
            let mut known = self
                .history
                .iter()
                .filter(|past| past.len() > draft.len() && past.starts_with(draft));
            if let Some(line) = known.next() {
                let agreed = known.all(|other| bare(other) == bare(line));
                return (agreed && heard * 3 >= line.chars().count()).then(|| line.clone());
            }
        }
        COMMON_PREFIXES
            .iter()
            .find(|(prefix, full)| {
                draft.starts_with(prefix) && full.len() > draft.len() && full.starts_with(draft)
            })
            .map(|(_, full)| (*full).to_owned())
    }
}

fn bare(line: &str) -> &str {
    line.trim_end_matches(['。', '！', '？', '!', '?', '…'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predicts_common_japanese_prefixes_before_line_finishes() {
        let p = Predictor::default();
        assert_eq!(
            p.predict_completion("おはようござ").as_deref(),
            Some("おはようございます")
        );
        assert_eq!(
            p.predict_completion("ちょっと待っ").as_deref(),
            Some("ちょっと待って")
        );
        assert_eq!(
            p.predict_completion("申し訳あ").as_deref(),
            Some("申し訳ありません")
        );
        // Already complete -> no redundant prediction.
        assert_eq!(p.predict_completion("おはようございます"), None);
    }

    #[test]
    fn stays_quiet_when_the_ending_is_not_certain() {
        let mut p = Predictor::default();
        assert_eq!(p.predict_completion("大丈夫です"), None);
        p.observe("今日は学校に行きます。");
        assert_eq!(p.predict_completion("今日は学校").as_deref(), Some("今日は学校に行きます。"));
        p.observe("今日は学校を休みます。");
        assert_eq!(p.predict_completion("今日は学校"), None);
        // Four characters say little about a long line.
        p.observe("それからみんなで山の上にある古い神社まで歩いた。");
        assert_eq!(p.predict_completion("それから"), None);
    }

    #[test]
    fn learns_and_predicts_recurring_episode_lines() {
        let mut p = Predictor::default();
        p.observe("毒殺騒ぎの黒幕は誰だ？");
        assert_eq!(
            p.predict_completion("毒殺騒ぎの").as_deref(),
            Some("毒殺騒ぎの黒幕は誰だ？")
        );
        // Too short (< 4 chars) does not over-trigger session memory.
        assert_eq!(p.predict_completion("毒殺騒"), None);
    }
}
