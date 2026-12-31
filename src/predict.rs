//! Predictive Japanese caption completion and episode-level phrase memory.
//! Predicts high-confidence continuations mid-utterance so speculative English
//! translation can finish before the speaker completes the line.
use std::collections::VecDeque;

const MAX_HISTORY: usize = 256;

/// High-frequency spoken Japanese prefixes whose endings are strongly predictable
/// before the speaker finishes the final syllables.
const COMMON_PREFIXES: &[(&str, &str)] = &[
    ("おはようござ", "おはようございます"),
    ("ありがとうござ", "ありがとうございます"),
    ("よろしくお願", "よろしくお願いします"),
    ("よろしくお願い", "よろしくお願いします"),
    ("申し訳ありま", "申し訳ありません"),
    ("申し訳ござい", "申し訳ございません"),
    ("ちょっと待っ", "ちょっと待って"),
    ("お待ちくださ", "お待ちください"),
    ("おかえりな", "おかえりなさい"),
    ("行ってきま", "行ってきます"),
    ("いってきま", "いってきます"),
    ("行ってらっ", "行ってらっしゃい"),
    ("いってらっ", "いってらっしゃい"),
    ("いただきま", "いただきます"),
    ("ごちそうさ", "ごちそうさまでした"),
    ("おやすみな", "おやすみなさい"),
    ("ごめんなさ", "ごめんなさい"),
    ("すみませ", "すみません"),
    ("お願いい", "お願いいたします"),
    ("お願いしま", "お願いします"),
    ("大丈夫です", "大丈夫ですか？"),
    ("どうしたん", "どうしたの？"),
    ("何があった", "何があったの？"),
    ("何してる", "何してるの？"),
    ("なにしてる", "なにしてるの？"),
    ("どういうこ", "どういうこと？"),
    ("信じられな", "信じられない"),
    ("分かりまし", "分かりました"),
    ("わかりまし", "わかりました"),
    ("分かりませ", "分かりません"),
    ("わかりませ", "わかりません"),
    ("そうかもしれ", "そうかもしれない"),
    ("お疲れ様で", "お疲れ様です"),
    ("失礼しま", "失礼します"),
    ("初めまし", "初めまして"),
    ("お久しぶ", "お久しぶりです"),
    ("お待たせし", "お待たせしました"),
    ("お邪魔しま", "お邪魔します"),
    ("気をつけ", "気をつけて"),
    ("しょうがな", "しょうがない"),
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

    /// Record a confirmed Japanese line for both rolling Whisper context
    /// and recurring episode/character phrase prediction.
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

    /// Build a compact rolling context string (most recent confirmed line)
    /// to prime Whisper's decoder for homophones and character names.
    #[allow(dead_code)]
    pub fn whisper_context(&self) -> Option<&str> {
        self.history.front().map(String::as_str)
    }

    /// Given a partial mid-utterance draft, predict the full line if either:
    /// 1) The same prefix (>= 4 chars) was already confirmed in this session, or
    /// 2) It matches a high-confidence spoken Japanese dialogue prefix.
    pub fn predict_completion(&self, draft: &str) -> Option<String> {
        let trimmed = draft.trim();
        let char_len = trimmed.chars().count();
        if char_len < 3 {
            return None;
        }
        // 1. Check episode-local memory first (handles character names, catchphrases, repeated lines).
        if char_len >= 4 {
            for past in &self.history {
                if past.len() > trimmed.len() && past.starts_with(trimmed) {
                    return Some(past.clone());
                }
            }
        }
        // 2. Check high-confidence spoken Japanese prefix completions.
        for &(prefix, full) in COMMON_PREFIXES {
            if trimmed.starts_with(prefix) && full.len() > trimmed.len() && full.starts_with(trimmed)
            {
                return Some(full.to_owned());
            }
        }
        None
    }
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
            p.predict_completion("ありがとうござい").as_deref(),
            Some("ありがとうございます")
        );
        // Already complete -> no redundant prediction.
        assert_eq!(p.predict_completion("おはようございます"), None);
    }

    #[test]
    fn learns_and_predicts_recurring_episode_lines() {
        let mut p = Predictor::default();
        p.observe("毒殺騒ぎの黒幕は誰だ？");
        assert_eq!(p.whisper_context(), Some("毒殺騒ぎの黒幕は誰だ？"));
        assert_eq!(
            p.predict_completion("毒殺騒ぎの").as_deref(),
            Some("毒殺騒ぎの黒幕は誰だ？")
        );
        // Too short (< 4 chars) does not over-trigger session memory.
        assert_eq!(p.predict_completion("毒殺騒"), None);
    }
}
