use anyhow::{ensure, Result};
use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
};

pub struct Translator(Child);
pub fn immediate(reader: &crate::reading::Reader, line: &str) -> Option<String> {
    if line.is_empty() || line.len() > 120 {
        return None;
    }
    let bare = line.trim_end_matches(['?', '？', '!', '！', '。']);
    for suffix in [
        "何してるの",
        "何をしているの",
        "なにしてるの",
        "何してるんですか",
        "何をしているんですか",
        "何してんの",
        "何をしてるの",
    ] {
        if let Some(subject) = bare.strip_suffix(suffix) {
            return match subject.trim_end_matches('は') {
                "" | "あなた" | "あんた" | "お前" | "君" | "あなたたち" | "あんたたち"
                | "君たち" | "お前たち" | "君達" | "お前達" | "あんた達" | "あなた達" => {
                    Some("What are you doing?".into())
                }
                "彼" => Some("What is he doing?".into()),
                "彼女" => Some("What is she doing?".into()),
                "彼ら" => Some("What are they doing?".into()),
                _ => None,
            };
        }
    }
    let parts = crate::dialogue::translate(&reader.words(line), line)?;
    Some(
        parts
            .into_iter()
            .map(|(s, _)| s)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

#[test]
fn immediate_dialogue() {
    let reader =
        crate::reading::Reader::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
    for (line, en) in [
        ("おはようございます。", "Good morning."),
        ("彼女は何してるの？", "What is she doing?"),
        ("ちょっと待って！", "Wait a moment!"),
        ("あんたたちなにしてるの", "What are you doing?"),
        ("あんた達何してるの", "What are you doing?"),
    ] {
        assert_eq!(immediate(&reader, line).as_deref(), Some(en));
    }
    assert!(immediate(&reader, "何してるのか分からない").is_none());
}
impl Translator {
    pub fn open(dir: &Path) -> Result<Self> {
        let exe = dir.parent().unwrap().join("translator/kiku_pool.exe");
        Ok(Self(
            Command::new(exe)
                .creation_flags(0x08000000)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        ))
    }
    pub fn line(&mut self, id: usize, text: &str) -> Result<String> {
        // An isolated topic followed by a pause is often translated as
        // a greeting. Keep the same reading as the Japanese column.
        if let Some(topic) = text.strip_suffix('は') {
            let meaning = match topic {
                "今日" => Some("Today"),
                "明日" => Some("Tomorrow"),
                "昨日" => Some("Yesterday"),
                "今夜" => Some("Tonight"),
                "今朝" => Some("This morning"),
                "今年" => Some("This year"),
                _ => None,
            };
            if let Some(en) = meaning {
                return Ok(format!("{en}…"));
            }
        }
        let msg = serde_json::to_vec(&serde_json::json!({"id":id,"words":[text]}))?;
        let input = self.0.stdin.as_mut().unwrap();
        input.write_all(&(msg.len() as u32).to_le_bytes())?;
        input.write_all(&msg)?;
        input.flush()?;
        let output = self.0.stdout.as_mut().unwrap();
        let mut header = [0; 4];
        output.read_exact(&mut header)?;
        let len = u32::from_le_bytes(header) as usize;
        ensure!(len <= 65536);
        let mut body = vec![0; len];
        output.read_exact(&mut body)?;
        let result: serde_json::Value = serde_json::from_slice(&body)?;
        ensure!(result["id"] == id);
        let parts = result["parts"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("No translation"))?;
        let sentence = parts
            .iter()
            .filter_map(|p| p[0].as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Ok(sentence.strip_prefix("- ").unwrap_or(&sentence).to_owned())
    }
}
impl Drop for Translator {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}
#[test]
fn offline_translation() {
    let mut t = Translator::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
    for (id, line) in [
        "今日はいい天気ですね。",
        "あんたたち何してるの？",
        "明日学校に行きます。",
    ]
    .iter()
    .enumerate()
    {
        let start = std::time::Instant::now();
        let en = t.line(id, line).unwrap();
        println!("{en} {:?}", start.elapsed());
        assert!(!en.is_empty());
        if id == 1 {
            assert!(en.contains("doing"))
        }
    }
}
