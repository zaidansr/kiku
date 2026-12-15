//! Local review intervals only for words the learner explicitly rates in Bookmarks.
use crate::reading::{Reader, Word};
use std::{
    collections::{BTreeMap, HashSet},
    time::{SystemTime, UNIX_EPOCH},
};

const DAY: u64 = 86_400;
const INTERVALS: [u64; 5] = [1, 3, 7, 14, 30];

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rating {
    level: usize,
    due: u64,
}
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Schedule(BTreeMap<(String, String), Rating>);

fn key(w: &Word) -> (String, String) {
    (w[0].clone(), w[1].clone())
}
impl Schedule {
    pub fn read(text: &str) -> Self {
        let mut plan = Self::default();
        for line in text.lines().filter_map(|s| s.strip_prefix("Review\t")) {
            let mut parts = line.split('\t');
            if let (Some(jp), Some(kana), Some(level), Some(due)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            {
                if let (Ok(level), Ok(due)) = (level.parse::<usize>(), due.parse::<u64>()) {
                    if level <= INTERVALS.len() && !jp.is_empty() {
                        plan.0
                            .insert((jp.into(), kana.into()), Rating { level, due });
                    }
                }
            }
        }
        plan
    }
    pub fn write(&self, out: &mut String) {
        for ((jp, reading), entry) in &self.0 {
            out.push_str(&format!(
                "Review\t{jp}\t{reading}\t{}\t{}\n",
                entry.level, entry.due
            ));
        }
    }
    pub fn prune(&mut self, reader: &Reader, rows: &[(String, String)]) {
        if self.0.is_empty() {
            return;
        }
        let remaining: HashSet<_> = rows
            .iter()
            .flat_map(|(jp, _)| reader.words(jp))
            .map(|w| key(&w))
            .collect();
        self.0.retain(|k, _| remaining.contains(k));
    }
    pub fn rate(&mut self, word: &Word, got_it: bool, at: u64) {
        let id = key(word);
        let old = self.0.get(&id).copied();
        if got_it && old.is_some_and(|r| r.due > at) {
            return;
        }
        let level = if got_it {
            (old.map_or(0, |r| r.level) + 1).min(INTERVALS.len())
        } else {
            0
        };
        let delay = if level == 0 {
            0
        } else {
            INTERVALS[level - 1] * DAY
        };
        self.0.insert(
            id,
            Rating {
                level,
                due: at.saturating_add(delay),
            },
        );
    }
    pub fn due(&self, w: &Word, at: u64) -> bool {
        self.0.get(&key(w)).is_none_or(|r| r.due <= at)
    }
    pub fn next_interval(&self, w: &Word, at: u64) -> Option<u64> {
        let r = self.0.get(&key(w));
        if r.is_some_and(|last| last.due > at) {
            return None;
        }
        Some(INTERVALS[r.map_or(0, |last| last.level).min(INTERVALS.len() - 1)])
    }
    pub fn status(&self, w: &Word, at: u64) -> &'static str {
        match self.0.get(&key(w)) {
            None => "NEW WORD",
            Some(r) if r.level == 0 => "STUDY AGAIN",
            Some(r) if r.due <= at => "DUE FOR REVIEW",
            Some(_) => "EXTRA PRACTICE",
        }
    }
    // Preserve random order among unseen words and ties. Rank before the deck limit.
    pub fn order(&self, deck: &mut Vec<(usize, Word)>, at: u64) -> usize {
        deck.sort_by_cached_key(|(_, w)| match self.0.get(&key(w)) {
            Some(r) if r.due <= at => (0, r.due),
            None => (1, 0),
            Some(r) => (2, r.due),
        });
        let due = deck.iter().take_while(|(_, w)| self.due(w, at)).count();
        if due > 0 {
            deck.truncate(due)
        }
        due
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn word(a: &str, b: &str) -> Word {
        [a.into(), b.into(), String::new(), String::new()]
    }
    #[test]
    fn intervals_survive_reopening_and_early_repetition() {
        let w = word("生", "なま");
        let mut plan = Schedule::default();
        plan.rate(&w, true, 20);
        plan.rate(&w, true, 21);
        assert_eq!(plan.0[&key(&w)].due, 20 + DAY);
        assert_eq!(plan.next_interval(&w, 21), None);
        assert_eq!(plan.next_interval(&w, 20 + DAY), Some(3));
        assert_eq!(plan.status(&word("生", "せい"), 25), "NEW WORD");
        plan.rate(&w, true, 20 + DAY);
        assert_eq!(plan.0[&key(&w)].due, 20 + 4 * DAY);
        let mut text = String::new();
        plan.write(&mut text);
        assert_eq!(Schedule::read(&text), plan);
        plan.rate(&w, false, 22 + DAY);
        assert_eq!(plan.status(&w, 22 + DAY), "STUDY AGAIN");
        plan.rate(&w, true, 23 + DAY);
        assert_eq!(plan.0[&key(&w)].due, 23 + 2 * DAY);
    }
    #[test]
    fn missed_first_and_extra_practice_when_caught_up() {
        let mut plan = Schedule::default();
        let mut deck: Vec<_> = (0..21)
            .map(|i| (i, word(&format!("語{i}"), "ご")))
            .collect();
        plan.rate(&deck[20].1, false, 50);
        plan.rate(&deck[1].1, true, 50);
        assert_eq!(plan.order(&mut deck, 60), 20);
        assert_eq!(deck[0].0, 20);
        assert!(!deck.iter().any(|(i, _)| *i == 1));
        for (_, w) in &deck {
            plan.rate(w, true, 60);
        }
        assert_eq!(plan.order(&mut deck, 70), 0);
        assert_eq!(deck.len(), 20);
    }
}
