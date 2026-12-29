//! Local revision clips. One self-contained file per confirmed utterance.
use anyhow::{ensure, Result};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
type Row = (String, String);
#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(data: *const u16, module: isize, flags: u32) -> i32;
}
#[derive(Default)]
pub struct Archive {
    pub clips: Vec<(PathBuf, Row)>,
    playing: Vec<u8>,
}
fn folder() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| anyhow::anyhow!("Local app storage unavailable"))?,
    )
    .join("Kiku")
    .join("Revision"))
}
fn save(root: &Path, row: &Row, x: &[f32]) -> Result<PathBuf> {
    fs::create_dir_all(root)?;
    let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = root.join(format!("{id}.kotobar"));
    let mut bytes = serde_json::to_vec(row)?;
    bytes.push(b'\n');
    for s in x {
        bytes.extend_from_slice(&((s.clamp(-1., 1.) * 32767.) as i16).to_le_bytes())
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    if let Err(error) = f.write_all(&bytes) {
        drop(f);
        let _ = fs::remove_file(&path);
        return Err(error.into());
    }
    Ok(path)
}
fn read(path: &Path, audio: bool) -> Result<(Row, Vec<u8>)> {
    let mut file = BufReader::new(File::open(path)?);
    let mut meta = Vec::new();
    file.by_ref().take(16384).read_until(b'\n', &mut meta)?;
    ensure!(meta.last() == Some(&b'\n'), "Invalid clip header");
    let mut row: Row = serde_json::from_slice(&meta)?;
    let mut pcm = Vec::new();
    if audio {
        file.take(200001).read_to_end(&mut pcm)?;
        ensure!(
            !pcm.is_empty() && pcm.len() <= 200000 && pcm.len() % 2 == 0,
            "Invalid clip length"
        )
    }
    if let Ok(en) = fs::read_to_string(path.with_extension("en")) {
        row.1 = en
    }
    Ok((row, pcm))
}
fn wav(pcm: &[u8]) -> Vec<u8> {
    let len = pcm.len() as u32;
    let mut data = b"RIFF".to_vec();
    data.extend((36 + len).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend([1, 0, 1, 0]);
    data.extend(16000u32.to_le_bytes());
    data.extend(32000u32.to_le_bytes());
    data.extend([2, 0, 16, 0]);
    data.extend(b"data");
    data.extend(len.to_le_bytes());
    data.extend(pcm);
    data
}
impl Archive {
    pub fn open() -> Result<Self> {
        let root = folder()?;
        if !root.exists() {
            return Ok(Self::default());
        }
        Self::scan(&root)
    }
    fn scan(root: &Path) -> Result<Self> {
        let mut a = Self::default();
        for entry in fs::read_dir(root)? {
            let p = entry?.path();
            if p.extension().and_then(|v| v.to_str()) == Some("kotobar") || p.extension().and_then(|v| v.to_str()) == Some("kiku") {
                if let Ok((row, _)) = read(&p, false) {
                    a.clips.push((p, row))
                }
            }
        }
        a.clips.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(a)
    }
    pub fn record(&mut self, row: &Row, x: &[f32]) -> Result<usize> {
        ensure!(
            self.clips.len() < 1000,
            "1,000 saved clips. Delete some clips before saving more."
        );
        let path = save(&folder()?, row, x)?;
        self.clips.push((path, row.clone()));
        Ok(self.clips.len() - 1)
    }
    pub fn translate(&mut self, index: usize, en: &str) -> Result<()> {
        let (path, row) = self
            .clips
            .get_mut(index)
            .ok_or_else(|| anyhow::anyhow!("Audio clip is unavailable"))?;
        if !en.is_empty() && row.1 != en {
            fs::write(path.with_extension("en"), en)?;
            row.1 = en.to_string();
        }
        Ok(())
    }
    pub fn stop(&mut self) {
        if !self.playing.is_empty() {
            unsafe {
                PlaySoundW(std::ptr::null(), 0, 0);
            }
            self.playing.clear()
        }
    }
    pub fn wave(path: &Path) -> Result<Vec<u8>> {
        Ok(wav(&read(path, true)?.1))
    }
    pub fn play(&mut self, index: usize) -> Result<()> {
        self.stop();
        let pcm = read(&self.clips[index].0, true)?.1;
        self.playing = wav(&pcm);
        // SND_MEMORY | SND_ASYNC | SND_NODEFAULT. Keep the bytes alive until stop.
        ensure!(
            unsafe { PlaySoundW(self.playing.as_ptr().cast(), 0, 7) } != 0,
            "Cannot play this recording."
        );
        Ok(())
    }
    pub fn delete(&mut self, index: usize) -> Result<()> {
        self.stop();
        let p = &self.clips[index].0;
        let en = p.with_extension("en");
        if en.exists() {
            fs::remove_file(en)?
        }
        fs::remove_file(p)?;
        self.clips.remove(index);
        Ok(())
    }
}
impl Drop for Archive {
    fn drop(&mut self) {
        self.stop()
    }
}
#[test]
fn clip_round_trip() {
    let root = std::env::temp_dir().join(format!(
        "kotobar-test-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = save(&root, &("海".into(), String::new()), &[0., 0.5, -0.5]).unwrap();
    let mut a = Archive::scan(&root).unwrap();
    assert_eq!(a.clips[0].1 .0, "海");
    assert_eq!(
        read(&a.clips[0].0, true).unwrap().1,
        [0, 0, 255, 63, 1, 192]
    );
    let duplicate = save(&root, &("海".into(), String::new()), &[0.1]).unwrap();
    a.clips
        .push((duplicate.clone(), ("海".into(), String::new())));
    a.translate(1, "ocean").unwrap();
    a.translate(0, "sea").unwrap();
    assert_eq!(read(&duplicate, true).unwrap().0 .1, "ocean");
    a.delete(1).unwrap();
    let (row, pcm) = read(&path, true).unwrap();
    assert_eq!(row.1, "sea");
    assert_eq!(pcm.len(), 6);
    assert_eq!(wav(&pcm).len(), 50);
    a.delete(0).unwrap();
    assert!(Archive::scan(&root).unwrap().clips.is_empty());
    fs::remove_dir(root).unwrap();
}
