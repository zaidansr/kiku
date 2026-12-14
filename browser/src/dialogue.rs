//! Whole-utterance patterns only. Return None for incomplete or unmatched
//! sentences so the normal neural translation can handle the entire cue.
use crate::reading::Word;
type Parts = Vec<(String, i32)>;

pub fn translate(words: &[Word], source: &str) -> Option<Parts> {
    if words.is_empty() || words.len() > 18 || source.len() > 120 {
        return None;
    }
    let text: String = source.chars().filter(|c| !c.is_whitespace()).collect();
    let bare = text.trim_end_matches(['。', '！', '!', '?', '？', '.']);
    if bare.is_empty() || bare.contains(['。', '！', '!', '?', '？', '、', ',', '…']) {
        return None;
    }
    let question = text[bare.len()..].contains(['?', '？']);
    let emphatic = text[bare.len()..].contains(['!', '！']);
    let jp = words.iter().map(|w| w[0].as_str()).collect::<String>();
    if !jp.starts_with(bare) {
        return None;
    }
    // Map anchors by UTF-8 offset so joined inflections and split kana
    // select the same column as the displayed Japanese.
    let mut out = Parts::new();
    let mut add = |en: &str, anchor: &str| -> Option<()> {
        let index = if anchor.is_empty() {
            -1
        } else {
            let pos = bare.find(anchor)?;
            let mut end = 0;
            words.iter().position(|w| {
                end += w[0].len();
                end > pos
            })? as i32
        };
        out.push((en.to_owned(), index));
        Some(())
    };
    let mut ask = question;
    match bare {
        "はい" => add("Yes", "はい")?,
        "いいえ" => add("No", "いいえ")?,
        "うん" => add("Yeah", "うん")?,
        "もちろん" => add("Of course", "もちろん")?,
        "なるほど" => add("I see", "なるほど")?,
        "まさか" => add("No way", "まさか")?,
        "本当" | "本当に" | "ほんと" | "ほんとに" | "マジ" | "マジで" if question || emphatic => {
            add("Really", bare)?
        }
        "そうだね" | "そうですね" => add("That's right", "そう")?,
        "そうか" | "そうですか" if !question => add("I see", "そう")?,
        "わかった" | "分かった" | "分かりました" | "わかりました" | "わかったよ" | "分かったよ"
            if !question =>
        {
            add("Got it", bare)?
        }
        "こんにちは" => add("Hello", "こんにちは")?,
        "こんばんは" => add("Good evening", "こんばんは")?,
        "おはよう" | "おはようございます" => add("Good morning", "おはよう")?,
        "おやすみ" | "おやすみなさい" => add("Good night", "やすみ")?,
        "おかえり" | "おかえりなさい" => add("Welcome home", "かえり")?,
        "ただいま" if emphatic => add("I'm home", "ただいま")?,
        "さようなら" | "さよなら" => add("Goodbye", bare)?,
        "またね" => add("See you", "また")?,
        "ありがとう" | "ありがとうございます" | "ありがとうございました" => {
            add("Thank you", "ありがとう")?
        }
        "どうもありがとう" | "どうもありがとうございます" => {
            add("Thank you", "ありがとう")?;
            add("very much", "どうも")?;
        }
        "ごめん" | "ごめんね" | "ごめんなさい" | "ごめんなさいね" => {
            add("Sorry", "ごめん")?
        }
        "申し訳ありません" | "申し訳ございません" => {
            add("I'm very sorry", "申し訳")?
        }
        "お願いします" => add("Please", "願い")?,
        "もう一度お願いします" => {
            add("One more time", "一度")?;
            add("please", "願い")?;
        }
        "待って" | "待て" | "待ってくれ" => add("Wait", "待")?,
        "待ってください" | "ちょっと待って" | "ちょっと待ってください" | "ちょっと待て" =>
        {
            if bare.ends_with("ください") {
                add("Please", "ください")?;
                add("wait", "待")?
            } else {
                add("Wait", "待")?
            }
            if bare.starts_with("ちょっと") {
                add("a moment", "ちょっと")?
            }
        }
        "やめて" | "やめろ" | "やめてくれ" => add("Stop", "やめ")?,
        "やめてください" => {
            add("Please", "ください")?;
            add("stop", "やめ")?;
        }
        "助けて" | "助けてくれ" => add("Help", "助け")?,
        "逃げて" | "逃げろ" => add("Run", "逃げ")?,
        "黙れ" => add("Shut up", "黙")?,
        "気をつけて" | "気をつけろ" => add("Be careful", "気")?,
        "危ない" if emphatic => add("Watch out", "危ない")?,
        "行こう" | "行きましょう" => add("Let's go", "行")?,
        "大丈夫" | "大丈夫ですか" | "大丈夫か" | "大丈夫なの"
            if question || bare.ends_with('か') =>
        {
            ask = true;
            add("Are you", "")?;
            add("okay", "大丈夫")?;
        }
        "なぜ" | "何故" | "どうして" | "なんで" if question => add("Why", bare)?,
        "なんだって" | "何だって" | "何だと" => {
            ask = true;
            add("What", bare)?;
        }
        "何があった" | "何があったの" | "何があったんだ" | "何があったんですか" =>
        {
            ask = true;
            add("What", "何")?;
            add("happened", "あった")?;
        }
        "どうしたの" | "どうしたんだ" | "どうしましたか" | "どうしたんですか" =>
        {
            ask = true;
            add("What's wrong", "どう")?;
        }
        _ => {
            let (topic, rest) = bare.split_once('は').unwrap_or(("", bare));
            if topic.is_empty() && rest != bare {
                return None;
            }
            let (subject, plural) = match topic {
                "" => ("", false),
                "あなた" | "君" | "お前" | "あんた" => ("you", true),
                "彼" => ("he", false),
                "彼女" => ("she", false),
                "彼ら" => ("they", true),
                "これ" => ("this", false),
                "それ" | "あれ" => ("that", false),
                "あの人" | "その人" => ("that person", false),
                "この人" => ("this person", false),
                "お母さん" | "母さん" => ("Mom", false),
                "お父さん" | "父さん" => ("Dad", false),
                "先生" => ("the teacher", false),
                "みんな" => ("everyone", false),
                "学校" => ("the school", false),
                "駅" => ("the station", false),
                "トイレ" => ("the restroom", false),
                _ => return None,
            };
            let anchor = match topic {
                "お母さん" => "母",
                "お父さん" => "父",
                _ => topic,
            };
            ask = true;
            let copula = if plural { "are" } else { "is" };
            let tail = |s: &str| {
                matches!(
                    s,
                    "" | "だ" | "ですか" | "なの" | "なんだ" | "なんですか" | "だよ"
                )
            };
            if let Some(s) = rest.strip_prefix("どこ") {
                if !tail(s)
                    && !matches!(
                        s,
                        "にいる"
                            | "にいるの"
                            | "にいるんだ"
                            | "にいますか"
                            | "にある"
                            | "にありますか"
                    )
                {
                    return None;
                }
                if topic.is_empty() && !s.starts_with("にい") {
                    return None;
                }
                add("Where", "どこ")?;
                let verb = if s.starts_with("にいる") {
                    "いる"
                } else if s.starts_with("にある") {
                    "ある"
                } else if s == "ですか" {
                    "です"
                } else if s == "だ" {
                    "だ"
                } else {
                    ""
                };
                add(if topic.is_empty() { "are" } else { copula }, verb)?;
                add(if topic.is_empty() { "you" } else { subject }, anchor)?;
            } else if !topic.is_empty()
                && (matches!(rest.strip_prefix("誰"),Some(s) if tail(s))
                    || matches!(rest.strip_prefix("何"),Some(s) if tail(s))
                        && matches!(topic, "これ" | "それ" | "あれ"))
            {
                let who = rest.starts_with('誰');
                if who && matches!(topic, "学校" | "駅" | "トイレ") {
                    return None;
                }
                add(
                    if who { "Who" } else { "What" },
                    if who { "誰" } else { "何" },
                )?;
                add(
                    copula,
                    if rest.ends_with("ですか") {
                        "です"
                    } else if rest.ends_with('だ') {
                        "だ"
                    } else {
                        ""
                    },
                )?;
                if let Some(d) = topic.strip_suffix('人') {
                    add(if d == "この" { "this" } else { "that" }, d)?;
                    add("person", "人")?;
                } else {
                    add(subject, anchor)?
                }
            } else {
                return None;
            }
        }
    }
    out.last_mut()?.0.push(if ask {
        '?'
    } else if emphatic {
        '!'
    } else {
        '.'
    });
    Some(out)
}
