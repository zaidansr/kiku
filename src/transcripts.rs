use crate::{
    paint::{self, wide, Canvas},
    reading::Reader,
};
use anyhow::{ensure, Context, Result};
use std::{
    cell::Cell,
    fs::{self, OpenOptions},
    io::Write,
    mem::zeroed,
    path::{Path, PathBuf},
    ptr::null,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
type Row = (String, String);
const W: i32 = 650;
const H: i32 = 570;
const PAPER: u32 = 0xfff8f8f5;
const INK: u32 = 0xff172d38;
const TEAL: u32 = 0xff126857;
const DIM: u32 = 0xff62747a;
const LINE: u32 = 0xffe2e7e3;
#[repr(C)]
#[derive(Default)]
struct LocalTime {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millis: u16,
}
#[link(name = "kernel32")]
extern "system" {
    fn GetLocalTime(time: *mut LocalTime);
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        h: HWND,
        op: *const u16,
        file: *const u16,
        args: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}
fn folder() -> Result<PathBuf> {
    Ok(PathBuf::from(
        std::env::var_os("LOCALAPPDATA").context("Windows local storage is unavailable")?,
    )
    .join("Kiku")
    .join("Transcripts"))
}
fn local_name() -> String {
    let mut t = LocalTime::default();
    unsafe { GetLocalTime(&mut t) }
    format!(
        "{:04}-{:02}-{:02}  {:02}.{:02}.{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}
fn clean(s: &str) -> String {
    s.replace(['\r', '\n', '\t'], " ")
}
#[derive(Clone)]
struct Entry {
    at: u64,
    jp: String,
    en: String,
    hira: String,
    romaji: String,
    gloss: String,
}
fn elapsed(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}
fn serialize(title: &str, entries: &[Entry]) -> String {
    let mut out=format!("KotoBar transcript\nSession\t{}\nSaved locally on this PC. Captions may contain recognition or translation errors.\n",title);
    for e in entries {
        append_entry(&mut out, e);
    }
    out
}
fn append_entry(out: &mut String, e: &Entry) {
    out.push_str(&format!(
        "\n[{}]\nJapanese\t{}\nHiragana\t{}\nRomaji\t{}\nWord meanings\t{}\nEnglish\t{}\n",
        elapsed(e.at),
        clean(&e.jp),
        clean(&e.hira),
        clean(&e.romaji),
        clean(&e.gloss),
        clean(&e.en)
    ));
}
fn reading_columns(reader: &Reader, jp: &str) -> [String; 3] {
    let words = reader.words(jp);
    let col = |j: usize| {
        words
            .iter()
            .map(|w| w[j].as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };
    [col(1), col(2), col(3)]
}
fn parse_records(bytes: &[u8]) -> Result<(String, Vec<(Row, [String; 3])>)> {
    // Only decode complete records. An interrupted write can split a UTF-8 character.
    let end = bytes
        .iter()
        .rposition(|&b| b == b'\n')
        .context("Missing transcript header")?;
    let text = std::str::from_utf8(&bytes[..=end])?;
    ensure!(
        text.starts_with("KotoBar transcript\n") || text.starts_with("Kiku transcript\n"),
        "This file is not a KotoBar transcript"
    );
    let mut title = String::new();
    let mut records: Vec<(Row, [String; 3])> = vec![];
    let mut pending = None;
    let mut reading = [String::new(), String::new(), String::new()];
    // A row is complete only after its newline-terminated English field.
    for line in text
        .split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
    {
        let line = line.trim_end_matches(['\n', '\r']);
        let Some((field, value)) = line.split_once('\t') else {
            continue;
        };
        match field {
            "Session" => title = value.to_owned(),
            "Japanese" => {
                pending = Some(value.to_owned());
                reading = [String::new(), String::new(), String::new()];
            }
            "Hiragana" => reading[0] = value.to_owned(),
            "Romaji" => reading[1] = value.to_owned(),
            "Word meanings" => reading[2] = value.to_owned(),
            "English" => {
                if let Some(jp) = pending.take() {
                    let cols = std::mem::take(&mut reading);
                    records.push(((jp, value.to_owned()), cols));
                }
            }
            "English update" => {
                if let Some((index, en)) = value.split_once('\t') {
                    if let Ok(i) = index.parse::<usize>() {
                        if let Some((row, _)) = records.get_mut(i) {
                            row.1 = en.to_owned();
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok((title, records))
}
fn parse(bytes: &[u8]) -> Result<(String, Vec<Row>)> {
    let (title, records) = parse_records(bytes)?;
    Ok((title, records.into_iter().map(|(row, _)| row).collect()))
}
// Lock a stable sibling rather than a file that is replaced during publication.
// Windows releases the lock even if an instance exits unexpectedly.
const STUDY_LOCK: &str = ".kiku-study.lock";
fn study_lock(root: &Path) -> Result<fs::File> {
    fs::create_dir_all(root)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(STUDY_LOCK))?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock)
                if start.elapsed() < std::time::Duration::from_millis(250) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(3))
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                anyhow::bail!("Another KotoBar window is saving. Try again.")
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

fn atomic_write(path: &Path, text: &str) -> Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = path.with_file_name(format!(
        ".kotobar-{}-{}-{}.tmp",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = (|| -> Result<()> {
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        ensure!(
            unsafe {
                MoveFileExW(
                    wide(&temp.to_string_lossy()).as_ptr(),
                    wide(&path.to_string_lossy()).as_ptr(),
                    1 | 8,
                )
            } != 0,
            "Could not save transcript: {}",
            std::io::Error::last_os_error()
        );
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
enum Update {
    Caption(Entry),
    English(usize, String),
}

struct Writer {
    tx: std::sync::mpsc::Sender<Update>,
    thread: std::thread::JoinHandle<Result<()>>,
}

// Append complete records while listening. A late translation references its
// original row. On normal close, fold corrections into the portable text file.
fn write_session(
    path: PathBuf,
    title: String,
    rx: std::sync::mpsc::Receiver<Update>,
) -> Result<()> {
    let mut file = OpenOptions::new().append(true).open(&path)?;
    let mut entries = Vec::<Entry>::new();
    let mut corrected = false;
    while let Ok(first) = rx.recv() {
        let mut batch = String::new();
        for update in std::iter::once(first).chain(rx.try_iter().take(127)) {
            match update {
                Update::Caption(entry) => {
                    append_entry(&mut batch, &entry);
                    entries.push(entry);
                }
                Update::English(index, en) => {
                    let row = entries.get_mut(index).context("Unknown transcript line")?;
                    if row.en != en {
                        batch.push_str(&format!("English update\t{index}\t{}\n", clean(&en)));
                        row.en = en;
                        corrected = true;
                    }
                }
            }
        }
        if !batch.is_empty() {
            file.write_all(batch.as_bytes())?;
            file.sync_data()?;
        }
    }
    drop(file);
    if entries.is_empty() {
        fs::remove_file(path)?;
    } else if corrected {
        atomic_write(&path, &serialize(&title, &entries))?;
    }
    Ok(())
}

#[derive(Default)]
pub struct Recorder {
    started: Option<Instant>,
    writer: Option<Writer>,
    // A repeated sentence can have more than one pending translation.
    indices: std::collections::HashMap<Instant, usize>,
}
impl Recorder {
    fn start_at(&mut self, root: &Path) -> Result<()> {
        fs::create_dir_all(root)?;
        let title = local_name();
        let id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path = root.join(format!(
            "{}-{id}.txt",
            title.replace("  ", "_").replace(' ', "")
        ));
        atomic_write(&path, &serialize(&title, &[]))?;
        let (tx, rx) = std::sync::mpsc::channel();
        let target = path.clone();
        let thread = std::thread::Builder::new()
            .name("KotoBar transcript".into())
            .spawn(move || write_session(target, title, rx))
            .inspect_err(|_| {
                let _ = fs::remove_file(path);
            })?;
        self.writer = Some(Writer { tx, thread });
        self.indices.clear();
        self.started = Some(Instant::now());
        Ok(())
    }
    pub fn start(&mut self) -> Result<()> {
        if self.active() {
            return Ok(());
        }
        self.start_at(&folder()?)
    }
    pub fn stop(&mut self) -> Result<()> {
        self.started = None;
        if let Some(Writer { tx, thread }) = self.writer.take() {
            drop(tx);
            thread
                .join()
                .map_err(|_| anyhow::anyhow!("Transcript writer exited unexpectedly"))??;
        }
        Ok(())
    }
    pub fn check(&mut self) -> Result<()> {
        if self.writer.as_ref().is_some_and(|w| w.thread.is_finished()) {
            self.stop()?;
        }
        Ok(())
    }
    pub fn active(&self) -> bool {
        self.started.is_some()
    }
    pub fn count(&self) -> usize {
        self.indices.len()
    }
    fn send(&mut self, update: Update) -> Result<()> {
        if let Some(w) = &self.writer {
            if w.tx.send(update).is_err() {
                self.stop()?;
                anyhow::bail!("Transcript writer is unavailable");
            }
        }
        Ok(())
    }
    pub fn push(&mut self, due: Instant, jp: &str, en: &str, reader: &Reader) -> Result<()> {
        let Some(start) = self.started else {
            return Ok(());
        };
        if due < start || jp.trim().is_empty() || self.indices.contains_key(&due) {
            return Ok(());
        }
        let [hira, romaji, gloss] = reading_columns(reader, jp);
        self.send(Update::Caption(Entry {
            at: due.duration_since(start).as_millis() as u64,
            jp: jp.into(),
            en: en.into(),
            hira,
            romaji,
            gloss,
        }))?;
        self.indices.insert(due, self.count());
        Ok(())
    }
    pub fn translate(&mut self, due: Instant, en: &str) -> Result<()> {
        if self.active() && !en.trim().is_empty() {
            if let Some(&index) = self.indices.get(&due) {
                self.send(Update::English(index, en.to_owned()))?;
            }
        }
        Ok(())
    }
}
impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}
const BOOKMARKS: &str = "Bookmarks.txt";
#[derive(Default)]
pub struct Bookmarks {
    schedule: crate::schedule::Schedule,
    rows: Vec<Row>,
    readings: std::collections::HashMap<String, String>,
}
impl Bookmarks {
    fn load(root: &Path) -> Result<Self> {
        let contents = match fs::read(root.join(BOOKMARKS)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let (title, rows) = parse(&contents)?;
        ensure!(
            title == "Bookmarks" && contents.ends_with(b"\n"),
            "Check Bookmarks.txt before making changes"
        );
        // Preserve existing readings so adding a phrase only segments that phrase.
        let mut readings = std::collections::HashMap::new();
        for block in std::str::from_utf8(&contents)?.split("\n[Phrase ").skip(1) {
            if let Some((_, tail)) = block.split_once("\nJapanese\t") {
                if let Some((jp, tail)) = tail.split_once('\n') {
                    if let Some((fields, _)) = tail.split_once("English\t") {
                        readings.insert(jp.to_owned(), fields.to_owned());
                    }
                }
            }
        }
        let schedule = crate::schedule::Schedule::read(std::str::from_utf8(&contents)?);
        Ok(Self {
            rows,
            readings,
            schedule,
        })
    }
    pub fn refresh(&mut self) -> Result<()> {
        *self = Self::load(&folder()?)?;
        Ok(())
    }
    pub fn contains(&self, jp: &str) -> bool {
        self.rows.iter().any(|row| row.0 == jp)
    }
    fn save(&mut self, root: &Path, reader: &Reader) -> Result<()> {
        let rows = &self.rows;
        let path = root.join(BOOKMARKS);
        if rows.is_empty() {
            fs::remove_file(path)?;
            return Ok(());
        }
        fs::create_dir_all(root)?;
        let mut out = serialize("Bookmarks", &[]);
        self.schedule.write(&mut out);
        for (i, (jp, en)) in rows.iter().enumerate() {
            let fields = self.readings.entry(jp.clone()).or_insert_with(|| {
                let [hira, romaji, gloss] = reading_columns(reader, jp);
                format!(
                    "Hiragana\t{}\nRomaji\t{}\nWord meanings\t{}\n",
                    clean(&hira),
                    clean(&romaji),
                    clean(&gloss)
                )
            });
            out.push_str(&format!(
                "\n[Phrase {}]\nJapanese\t{}\n{}English\t{}\n",
                i + 1,
                clean(jp),
                fields,
                clean(en)
            ));
        }
        atomic_write(&path, &out)
    }
    fn toggle_at(&mut self, root: &Path, row: &Row, reader: &Reader) -> Result<bool> {
        ensure!(!row.0.trim().is_empty(), "No caption to save");
        let _lock = study_lock(root)?;
        let mut current = Self::load(root)?;
        let add = !current.contains(&row.0);
        if add {
            current.rows.insert(0, row.clone());
        } else {
            current.rows.retain(|v| v.0 != row.0);
            current.schedule.prune(reader, &current.rows);
        }
        current.save(root, reader)?;
        *self = current;
        Ok(add)
    }
    pub fn study_set() -> Result<(Vec<Row>, crate::schedule::Schedule)> {
        let b = Self::load(&folder()?)?;
        Ok((b.rows, b.schedule))
    }
    pub fn schedule() -> Result<crate::schedule::Schedule> {
        Ok(Self::load(&folder()?)?.schedule)
    }
    fn rate_at(
        root: &Path,
        reader: &Reader,
        word: &crate::reading::Word,
        remembered: bool,
    ) -> Result<crate::schedule::Schedule> {
        let _lock = study_lock(root)?;
        let mut current = Self::load(root)?;
        ensure!(
            !current.rows.is_empty(),
            "The bookmark collection has been removed"
        );
        current
            .schedule
            .rate(word, remembered, crate::schedule::now());
        current.save(root, reader)?;
        Ok(current.schedule)
    }
    pub fn rate(
        reader: &Reader,
        word: &crate::reading::Word,
        remembered: bool,
    ) -> Result<crate::schedule::Schedule> {
        Self::rate_at(&folder()?, reader, word, remembered)
    }
    pub fn remove(jp: &str, reader: &Reader) -> Result<Vec<Row>> {
        let root = folder()?;
        let _lock = study_lock(&root)?;
        let mut current = Self::load(&root)?;
        if current.contains(jp) {
            current.rows.retain(|r| r.0 != jp);
            current.schedule.prune(reader, &current.rows);
            current.save(&root, reader)?;
        }
        Ok(current.rows)
    }
    pub fn toggle(&mut self, row: &Row, reader: &Reader) -> Result<bool> {
        self.toggle_at(&folder()?, row, reader)
    }
    pub fn fill_english(&mut self, jp: &str, en: &str, reader: &Reader) -> Result<()> {
        if en.is_empty() || !self.rows.iter().any(|r| r.0 == jp && r.1.is_empty()) {
            return Ok(());
        }
        let root = folder()?;
        let _lock = study_lock(&root)?;
        let mut current = Self::load(&root)?;
        if let Some(row) = current
            .rows
            .iter_mut()
            .find(|r| r.0 == jp && r.1.is_empty())
        {
            row.1 = en.into();
            current.save(&root, reader)?;
        }
        *self = current;
        Ok(())
    }
}

// Query text is local to the library. Only read the clipboard after Ctrl+V.
pub(crate) unsafe fn pasted_text(hwnd: HWND) -> Vec<u16> {
    use windows_sys::Win32::System::{DataExchange::*, Memory::*};
    if OpenClipboard(hwnd) == 0 {
        return vec![];
    }
    let mut out = vec![];
    let handle = GetClipboardData(13);
    if !handle.is_null() {
        let n = (GlobalSize(handle) / 2).min(256);
        let p = GlobalLock(handle);
        if !p.is_null() {
            out.extend(
                std::slice::from_raw_parts(p.cast::<u16>(), n)
                    .iter()
                    .copied()
                    .take_while(|v| *v != 0),
            );
            GlobalUnlock(handle);
        }
    }
    CloseClipboard();
    out
}
fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    append_normalized(&mut out, s);
    out
}
fn append_normalized(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            c if c.is_ascii() => {
                if !c.is_ascii_whitespace() && c != '\u{b}' {
                    out.push(c.to_ascii_lowercase());
                }
            }
            'ァ'..='ヶ' => out.push(char::from_u32(ch as u32 - 96).unwrap()),
            'ぁ'..='ゟ' | '一'..='鿿' => out.push(ch),
            c if c.is_whitespace() => (),
            c => out.extend(c.to_lowercase().map(|c| match c {
                'ō' => 'o',
                'ū' => 'u',
                'ā' => 'a',
                'ē' => 'e',
                'ī' => 'i',
                _ => c,
            })),
        }
    }
}
fn search_index(bytes: &[u8], rows: &[Row]) -> Vec<String> {
    let mut index = rows
        .iter()
        .map(|(jp, en)| {
            let mut line = String::with_capacity(jp.len() * 3 + en.len() * 2 + 8);
            append_normalized(&mut line, jp);
            line.push('\t');
            append_normalized(&mut line, en);
            line
        })
        .collect::<Vec<_>>();
    let mut current = 0;
    for line in String::from_utf8_lossy(bytes).lines() {
        if line.starts_with("English\t") {
            current += 1;
            continue;
        }
        if let Some((field, text)) = line.split_once('\t') {
            if matches!(field, "Hiragana" | "Romaji" | "Word meanings") {
                if let Some(row) = index.get_mut(current) {
                    row.push('\t');
                    append_normalized(row, text)
                }
            }
        }
    }
    index
}
// Use the saved readings so exporting a full episode doesn't require tokenizing it again.
fn phrase_cards(bytes: &[u8]) -> Result<String> {
    cards_with_audio(bytes, &mut |_| Ok(None))
}
fn cards_with_audio(bytes: &[u8], audio: &mut impl FnMut(&str)->Result<Option<String>>) -> Result<String> {
    let (_, records) = parse_records(bytes)?;
    let mut output = String::new();
    let mut seen = std::collections::HashSet::new();
    for ((jp, en), mut reading) in records {
        let front = clean(jp.trim());
        if front.is_empty() || seen.contains(&front) {
            continue;
        }
        if !en.trim().is_empty() {
            reading[2] = en;
        }
        let mut back = reading
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        if let Some(name) = audio(&front)? {
            back.push_str(&format!(" [sound:{name}]"));
        }
        if back.is_empty() {
            continue;
        }
        for (field, separator) in [(&front, '\t'), (&back, '\n')] {
            // Keep formula-like text inert if opened in a spreadsheet.
            if field.starts_with(['=', '+', '-', '@', '#']) {
                output.push('\'');
            }
            if field.contains('"') {
                output.push('"');
                output.push_str(&clean(field).replace('"', "\"\""));
                output.push('"');
            } else {
                output.push_str(&clean(field));
            }
            output.push(separator);
        }
        seen.insert(front);
    }
    ensure!(!output.is_empty(), "No complete phrases to export yet.");
    Ok(output)
}

unsafe fn choose_export(hwnd: HWND) -> Result<Option<PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut name = wide(&format!("KotoBar cards {}.tsv", local_name()));
    name.resize(32768, 0);
    let filter = wide("Tab-separated flashcards (*.tsv)\0*.tsv\0");
    let ext = wide("tsv");
    let title = wide("Save all phrases as flashcards");
    let mut dlg: OPENFILENAMEW = zeroed();
    dlg.lStructSize = std::mem::size_of_val(&dlg) as u32;
    dlg.hwndOwner = hwnd;
    dlg.lpstrFile = name.as_mut_ptr();
    dlg.nMaxFile = name.len() as u32;
    dlg.lpstrFilter = filter.as_ptr();
    dlg.nFilterIndex = 1;
    dlg.lpstrTitle = title.as_ptr();
    dlg.lpstrDefExt = ext.as_ptr();
    dlg.Flags =
        OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_EXPLORER | OFN_HIDEREADONLY;
    if GetSaveFileNameW(&mut dlg) == 0 {
        let code = CommDlgExtendedError();
        ensure!(code == 0, "Could not open Save As ({code}).");
        return Ok(None);
    }
    let end = name
        .iter()
        .position(|&c| c == 0)
        .context("Invalid file name")?;
    Ok(Some(std::ffi::OsString::from_wide(&name[..end]).into()))
}

fn save_cards(path: &Path, contents: &str) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("tsv")),
        "Choose a file ending in .tsv"
    );
    atomic_write(path, contents).context("Could not save flashcards")
}

unsafe fn export_cards(hwnd: HWND, source: &Path) -> Result<()> {
    let Some(path) = choose_export(hwnd)? else {
        return Ok(());
    };
    let include = crate::pro::active() && MessageBoxW(hwnd,wide("Include audio from the latest saved Revision clip with identical Japanese text? This creates a separate media folder beside your TSV.").as_ptr(),wide("Anki audio").as_ptr(),MB_YESNO)==IDYES;
    let mut clips = std::collections::HashMap::new();
    if include {
        for (p,(jp,_)) in crate::archive::Archive::open()?.clips.drain(..) {
            clips.insert(clean(jp.trim()),p);
        }
    }
    let media = path.with_extension("media");
    let mut count_audio = 0;
    let cards = if include {
        cards_with_audio(&fs::read(source)?, &mut |jp| {
            let Some(p) = clips.get(jp) else {return Ok(None)};
            let data = crate::archive::Archive::wave(p)?;
            if count_audio == 0 {fs::create_dir(&media).context("Choose a new file name for the media folder")?;}
            count_audio += 1;
            let name = format!("kotobar-{}-{count_audio}.wav",std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_nanos());
            fs::write(media.join(&name),data)?;
            Ok(Some(name))
        })?
    } else {phrase_cards(
        &fs::read(source).context("Could not read this session. Refresh and try again.")?,
    )?};
    save_cards(&path, &cards)?;
    let count = cards.lines().count();
    let unit = if count == 1 { "phrase" } else { "phrases" };
    let extra = if count_audio > 0 {format!(" Copy the {count_audio} WAV files from {} into your Anki profile's collection.media folder before importing.",media.display())} else if include {" No matching clips found.".into()} else {String::new()};
    let message = format!("Saved {count} {unit}.\n\nTo study in Anki, import the file as Basic cards with Tab as the separator. Use column 1 for Front and column 2 for Back.{extra}");
    MessageBoxW(
        hwnd,
        wide(&message).as_ptr(),
        wide("Flashcards saved").as_ptr(),
        MB_OK | MB_ICONINFORMATION,
    );
    Ok(())
}

struct Session {
    fingerprint: u64,
    search: Vec<String>,
    path: PathBuf,
    title: String,
    rows: Vec<Row>,
}
impl Session {
    fn update_position(&self, row: usize, part: usize) -> Result<Positions> {
        let name = self
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .context("Invalid session name")?;
        let root = self.path.parent().context("Missing transcript folder")?;
        let _lock = study_lock(root)?;
        let path = root.join(POSITIONS);
        // Re-read after acquiring the lock. Other windows may have saved
        // unrelated reading positions since this library was opened.
        let mut positions: Positions = match fs::read(&path) {
            Ok(data) => serde_json::from_slice(&data).context(
                "The reading history could not be read. The existing file was preserved.",
            )?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Positions::default(),
            Err(e) => return Err(e.into()),
        };
        let reset = (row, part) == (0, 0);
        match fs::read(&self.path) {
            Ok(data) => ensure!(
                fingerprint(&data) == self.fingerprint,
                "This transcript has changed. Refresh the library."
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && reset => (),
            Err(e) => return Err(e.into()),
        }
        let changed = if reset {
            if positions
                .get(name)
                .is_some_and(|&(hash, _, _)| hash == self.fingerprint)
            {
                positions.remove(name);
                true
            } else {
                false
            }
        } else {
            let next = (self.fingerprint, row, part);
            positions.insert(name.to_owned(), next) != Some(next)
        };
        if changed {
            atomic_write(&path, &serde_json::to_string(&positions)?)?;
        }
        Ok(positions)
    }
    fn remove_if_unchanged(&self) -> Result<()> {
        let _lock = study_lock(self.path.parent().context("Missing transcript folder")?)?;
        ensure!(
            fingerprint(&fs::read(&self.path)?) == self.fingerprint,
            "The file changed. Refresh and check the session before deleting it."
        );
        fs::remove_file(&self.path)?;
        Ok(())
    }
}
fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut hash = DefaultHasher::new();
    hash.write(bytes);
    hash.finish()
}
#[cfg(test)]
fn scan(root: &Path) -> Result<Vec<Session>> {
    reload(root, &mut vec![], false)
}
fn reload(root: &Path, previous: &mut Vec<Session>, force: bool) -> Result<Vec<Session>> {
    // Finish enumeration before moving any cached rows. A folder error
    // must not leave the library with partially updated search indices.
    let mut paths = vec![];
    if root.try_exists()? {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|v| v.to_str()) != Some("txt") {
                continue;
            }
            let meta = entry.metadata()?;
            if meta.is_file() && meta.len() <= 30_000_000 {
                paths.push(path);
            }
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    if force {
        previous.clear();
    }
    let mut cached = previous
        .drain(..)
        .map(|s| (s.path.clone(), s))
        .collect::<std::collections::HashMap<_, _>>();
    let mut sessions = Vec::with_capacity(paths.len());
    for path in paths {
        // Check the actual bytes, including same-length edits and late
        // translations, even when Windows hasn't changed the timestamp.
        let Ok(text) = fs::read(&path) else {
            continue;
        };
        let fingerprint = fingerprint(&text);
        if let Some(old) = cached
            .remove(&path)
            .filter(|s| s.fingerprint == fingerprint)
        {
            sessions.push(old);
            continue;
        }
        if let Ok((title, rows)) = parse(&text) {
            let search = search_index(&text, &rows);
            sessions.push(Session {
                fingerprint,
                path,
                title,
                rows,
                search,
            })
        }
    }
    Ok(sessions)
}
thread_local! {
 static HIT:Cell<Option<(i32,i32)>>=const{Cell::new(None)};
 static KEY:Cell<u32>=const{Cell::new(0)};
 static INPUT:std::cell::RefCell<Vec<u16>>=const{std::cell::RefCell::new(Vec::new())};

}
fn export_hit((x, y): (i32, i32)) -> bool {
    (389..576).contains(&x) && (12..50).contains(&y)
}
unsafe extern "system" fn handler(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let x = l as i16 as i32;
    let y = (l >> 16) as i16 as i32;
    match m {
        WM_CLOSE => {
            HIT.set(Some((35, 30)));
            0
        }
        WM_CHAR => {
            INPUT.with_borrow_mut(|buf| buf.push(w as u16));
            0
        }
        WM_KEYDOWN => {
            KEY.set(w as u32);
            0
        }
        WM_MOUSEWHEEL => {
            KEY.set(if ((w >> 16) as i16) > 0 { 0x21 } else { 0x22 });
            0
        }
        WM_MOUSEMOVE => {
            crate::ui::track_exit(h);
            0
        }
        WM_LBUTTONDOWN => {
            if y < 64 && x > 105 && x < 590 && !export_hit((x, y)) {
                SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            } else {
                HIT.set(Some((x, y)))
            }
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}
// Only filenames, file fingerprints and zero-based row/part offsets live here.
type Positions = std::collections::BTreeMap<String, (u64, usize, usize)>;
const POSITIONS: &str = "reading-v1.json";
pub struct Library {
    positions: Positions,
    hwnd: HWND,
    sessions: Vec<Session>,
    query: String,
    editing: bool,
    visible: Vec<(usize, usize)>,
    page: usize,
    selected: usize,
    error: String,
    hover: Option<usize>,
}
impl Library {
    pub unsafe fn new() -> Result<Self> {
        let hwnd = paint::create_window(
            "KotoBarTranscriptLibrary",
            "KotoBar transcripts",
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            W,
            H,
            Some(handler),
            true,
        );
        ensure!(!hwnd.is_null(), "Could not create transcript library");
        Ok(Self {
            hwnd,
            positions: Positions::default(),
            sessions: vec![],
            query: String::new(),
            editing: false,
            visible: vec![],
            page: 0,
            selected: 0,
            error: String::new(),
            hover: None,
        })
    }
    fn refilter(&mut self) {
        self.visible.clear();
        let q = normalize(&self.query);
        for (i, session) in self.sessions.iter().enumerate() {
            if q.is_empty() {
                self.visible.push((i, 0));
                continue;
            }
            for (j, line) in session.search.iter().enumerate() {
                if line.contains(&q) {
                    self.visible.push((i, j));
                }
            }
        }
        self.selected = self.selected.min(self.visible.len().saturating_sub(1));
        self.page = self.selected / 4;
        self.hover = None;
    }
    pub fn matched_line(&self) -> usize {
        self.visible.get(self.selected).map(|v| v.1).unwrap_or(0)
    }
    fn selected_session(&self) -> Option<&Session> {
        self.visible
            .get(self.selected)
            .and_then(|v| self.sessions.get(v.0))
    }
    fn set_query(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
        self.refilter();
    }
    pub fn is_bookmarks(&self) -> bool {
        self.selected_session()
            .is_some_and(|s| s.path.file_name().is_some_and(|name| name == BOOKMARKS))
    }
    fn resume(&self) -> Option<(usize, usize)> {
        if !self.query.is_empty() || self.is_bookmarks() {
            return None;
        }
        let session = self.selected_session()?;
        let &(hash, row, part) = self.positions.get(session.path.file_name()?.to_str()?)?;
        (hash == session.fingerprint && row < session.rows.len() && (row, part) != (0, 0))
            .then_some((row, part))
    }
    pub fn revision_start(&self) -> (usize, usize) {
        self.resume().unwrap_or_else(|| (self.matched_line(), 0))
    }
    pub fn save_progress(&mut self, row: usize, part: usize) -> Result<()> {
        // Searching is a temporary lookup and must leave normal reading untouched.
        if !self.query.is_empty() || self.is_bookmarks() {
            return Ok(());
        }
        let Some(session) = self.selected_session() else {
            return Ok(());
        };
        if row >= session.rows.len() {
            return Ok(());
        }
        self.positions = session.update_position(row, part)?;
        Ok(())
    }
    fn refresh(&mut self, force: bool) {
        if let Err(err) = folder().and_then(|root| self.refresh_from(&root, force)) {
            self.error = err.to_string();
        }
    }
    fn refresh_from(&mut self, root: &Path, force: bool) -> Result<()> {
        let anchor = self
            .selected_session()
            .filter(|_| force || !self.query.is_empty())
            .map(|s| (s.path.clone(), self.matched_line()));
        self.sessions = reload(root, &mut self.sessions, force)?;
        let mut saved: Positions = fs::read(root.join(POSITIONS))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        self.positions.clear();
        if !saved.is_empty() {
            for session in &self.sessions {
                let Some(name) = session.path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if let Some((hash, row, part)) = saved.remove(name) {
                    if hash == session.fingerprint
                        && row < session.rows.len()
                        && part <= session.rows[row].0.len()
                    {
                        self.positions.insert(name.to_owned(), (hash, row, part));
                    }
                }
            }
        }
        self.error.clear();
        self.refilter();
        if let Some((path, line)) = anchor {
            if let Some(index) = self.sessions.iter().position(|s| s.path == path) {
                if let Some(pos) = self.visible.iter().position(|&item| item == (index, line)) {
                    self.selected = pos;
                    self.page = pos / 4;
                }
            }
        }
        Ok(())
    }
    fn step_page(&mut self, delta: isize) {
        self.page = (self.page as isize + delta).clamp(0, self.pages() as isize - 1) as usize;
        self.selected = self.page * 4;
    }
    fn pages(&self) -> usize {
        self.visible.len().div_ceil(4).max(1)
    }
    fn hovered_row(&self, x: i32, y: i32) -> Option<usize> {
        if !(24..626).contains(&x) || !(126..446).contains(&y) || (y - 126) % 80 >= 72 {
            return None;
        }
        let index = self.page * 4 + ((y - 126) / 80) as usize;
        (index < self.visible.len() && index != self.selected).then_some(index)
    }
    pub unsafe fn open(&mut self, area: RECT) {
        self.hover = None;
        self.editing = false;
        INPUT.with_borrow_mut(|v| v.clear());
        self.refresh(false);
        self.draw().show(
            self.hwnd,
            area.left + (area.right - area.left - W).max(0) / 2,
            area.top + (area.bottom - area.top - H).max(0) / 2,
        );
        SetForegroundWindow(self.hwnd);
    }
    pub unsafe fn poll(&mut self) -> Option<Vec<Row>> {
        if IsWindowVisible(self.hwnd) == 0 {
            HIT.take();
            KEY.take();
            return None;
        }
        let mut cursor = zeroed();
        let mut bounds = zeroed();
        GetCursorPos(&mut cursor);
        GetWindowRect(self.hwnd, &mut bounds);
        let hover = if WindowFromPoint(cursor) == self.hwnd {
            self.hovered_row(cursor.x - bounds.left, cursor.y - bounds.top)
        } else {
            None
        };
        let mut changed = self.hover != hover;
        self.hover = hover;
        let mut key = KEY.replace(0);
        let hit = HIT.take();
        let before = self.query.clone();
        let input = INPUT.with_borrow_mut(std::mem::take);
        for decoded in char::decode_utf16(input).flatten() {
            match decoded {
                '\u{6}' => self.editing = true,
                '\u{8}' => {
                    self.query.pop();
                    self.editing = true;
                }
                '\u{16}' => {
                    self.editing = true;
                    for ch in char::decode_utf16(pasted_text(self.hwnd))
                        .flatten()
                        .filter(|ch| !ch.is_control())
                    {
                        if self.query.chars().count() >= 96 {
                            break;
                        }
                        self.query.push(ch);
                    }
                }
                c if !c.is_control() && self.query.chars().count() < 96 => {
                    self.editing = true;
                    self.query.push(c);
                }
                _ => {}
            }
            changed = true;
        }
        if let Some((x, y)) = hit {
            self.editing = (205..521).contains(&x) && (69..110).contains(&y);
            if self.editing && x >= 485 {
                self.query.clear();
            }
            changed = true;
        }
        if key == 27 && (self.editing || !self.query.is_empty()) {
            self.editing = false;
            self.query.clear();
            key = 0;
            changed = true;
        }
        if self.query != before {
            let query = std::mem::take(&mut self.query);
            self.set_query(query);
            changed = true;
        }

        if key == 27 || hit.is_some_and(|(x, y)| y < 61 && (x < 105 || x > 590)) {
            self.set_query(String::new());
            self.editing = false;
            ShowWindow(self.hwnd, SW_HIDE);
            return Some(vec![]);
        }
        if matches!(key, 0x21 | 0x22) {
            self.step_page(if key == 0x21 { -1 } else { 1 });
            changed = true;
        }
        if key == 38 && self.selected > 0 {
            self.selected -= 1;
            self.page = self.selected / 4;
            changed = true;
        }
        if key == 40 && self.selected + 1 < self.visible.len() {
            self.selected += 1;
            self.page = self.selected / 4;
            changed = true;
        }
        if let Some((x, y)) = hit {
            if (77..111).contains(&y) && (535..626).contains(&x) {
                self.refresh(true);
                changed = true;
            }
            if let Some(n) = self.hovered_row(x, y) {
                self.selected = n;
                changed = true;
            }
            if (516..555).contains(&y) && (x < 130 || x > 520) {
                self.step_page(if x < 130 { -1 } else { 1 });
                changed = true;
            }
        }
        let open = key == 13
            || hit.is_some_and(|(x, y)| (468..508).contains(&y) && (24..264).contains(&x));
        let view = hit.is_some_and(|(x, y)| (468..508).contains(&y) && (280..450).contains(&x));
        let right = hit.is_some_and(|(x, y)| (468..508).contains(&y) && (467..626).contains(&x));
        let delete = self.query.is_empty() && ((key == 46 && !self.editing) || right);
        if right && !self.query.is_empty() {
            self.set_query(String::new());
            changed = true;
        }
        if let Some(session) = self
            .visible
            .get(self.selected)
            .and_then(|v| self.sessions.get(v.0))
        {
            if open && !session.rows.is_empty() {
                let rows = session.rows.clone();
                ShowWindow(self.hwnd, SW_HIDE);
                return Some(rows);
            }
            if !session.rows.is_empty() && hit.is_some_and(export_hit) {
                if let Err(err) = export_cards(self.hwnd, &session.path) {
                    crate::ui::error(&format!("Could not export flashcards. {err:#}"));
                }
            }
            if view {
                if ShellExecuteW(
                    self.hwnd,
                    wide("open").as_ptr(),
                    wide(&session.path.to_string_lossy()).as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                ) <= 32
                {
                    self.error="Could not open the text file. Find it in LocalAppData / Kiku / Transcripts.".into();
                    changed = true
                }
            }
            if delete
                && MessageBoxW(
                    self.hwnd,
                    wide(
                        if session.path.file_name().is_some_and(|f| f == BOOKMARKS) {
                            "Delete all your bookmarked phrases? This cannot be undone."
                        } else {
                            "Delete this saved transcript from this PC? This cannot be undone."
                        },
                    )
                    .as_ptr(),
                    wide("Delete transcript").as_ptr(),
                    MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                ) == IDYES
            {
                match session.remove_if_unchanged() {
                    Ok(()) => {
                        if let Err(err) = self.save_progress(0, 0) {
                            crate::ui::error(&format!(
                                "Transcript deleted. Could not clear the reading position. {err}"
                            ));
                        }
                        self.refresh(false)
                    }
                    Err(e) => crate::ui::error(&format!("Could not delete this session. {e}")),
                }
                changed = true
            }
        }
        if changed {
            let mut r = zeroed();
            GetWindowRect(self.hwnd, &mut r);
            self.draw().show(self.hwnd, r.left, r.top);
        }
        None
    }
    unsafe fn draw(&self) -> Canvas {
        let c = Canvas::paper(W, H);
        c.background(PAPER);
        c.left("‹ Home", 25., 31., 15., INK, true);
        c.left("KotoBar", 115., 31., 20., INK, true);
        if self.selected_session().is_some_and(|s| !s.rows.is_empty()) {
            button(&c, "Export flashcards", 389., 12., 187., 38., 0xffe4efea, TEAL);
        }
        c.text("×", 615., 31., 22., INK, false, false);
        c.rounded(24., 61., 602., 1., 0.5, LINE);
        c.left("Transcripts", 24., 94., 29., INK, true);
        c.text("Refresh", 579., 95., 13., TEAL, true, false);
        c.rounded(205., 70., 315., 38., 11., if self.editing { TEAL } else { 0xffdce5e1 });
        c.rounded(206., 71., 313., 36., 10., 0xffffffff);
        c.icon(paint::Icon::Search, 224., 89., 17., TEAL);
        if self.query.is_empty() {
            let hint = if self.editing { "Type or paste a phrase" } else { "Search captions     Ctrl + F" };
            c.left(hint, 242., 89., 13., DIM, false);
        } else {
            let mut text = self.query.as_str();
            while !text.is_empty() && paint::measure_text(text, 14., false, true) > 235. {
                text = &text[text.chars().next().unwrap().len_utf8()..];
            }
            let w = paint::measure_text(text, 14., false, true);
            c.text(text, 242. + w / 2., 89., 14., INK, false, true);
            if self.editing {
                c.rounded(245. + w, 80., 1.5, 18., 0.5, TEAL);
            }
            c.text("×", 502., 89., 19., DIM, false, false);
        }
        let status = if !self.error.is_empty() {
            "Unable to update the library. Check your storage permissions.".into()
        } else if !self.query.is_empty() {
            let n = self.visible.len();
            format!("{n} match{}", if n == 1 { "" } else { "es" })
        } else {
            let n = self.sessions.len();
            format!("{n} saved session{} · Stored only on this PC", if n == 1 { "" } else { "s" })
        };
        c.left(&status, 25., 114., 12., DIM, false);
        if self.visible.is_empty() && !self.query.is_empty() {
            c.text("No matching captions", 325., 260., 24., INK, true, false);
            c.text("Try a shorter word or clear the search with Esc.", 325., 302., 15., DIM, false, false);
        } else if self.sessions.is_empty() {
            c.rounded(248., 191., 154., 117., 23., 0xffe8eeeb);
            for i in 0..4 {
                c.rounded(277., 214. + i as f32 * 17., if i == 3 { 65. } else { 96. }, 4., 2., 0xff9aada5);
            }
            c.text("Your next session starts on the bar", 325., 349., 22., INK, true, false);
            c.text("Use Record for a session or the star for one phrase.", 325., 382., 15., DIM, false, false);
        } else {
            for (i, &(session, line)) in self.visible.iter().skip(self.page * 4).take(4).enumerate() {
                let s = &self.sessions[session];
                let y = 126. + 80. * i as f32;
                let idx = self.page * 4 + i;
                let selected = idx == self.selected;
                let bg = if selected { 0xffdcece5 } else if self.hover == Some(idx) { 0xffeef1ed } else { 0xffffffff };
                c.rounded(24., y, 602., 72., 12., bg);
                c.rounded(39., y + 17., 35., 38., 7., if selected { TEAL } else { 0xffe7eeea });
                if s.path.file_name().is_some_and(|f| f == BOOKMARKS) {
                    c.star(56., y + 36., 0xffefad32, true);
                } else {
                    for line in 0..3 {
                        c.rounded(47., y + 28. + line as f32 * 6., 19., 2., 1., if selected { 0xffffffff } else { TEAL });
                    }
                }
                c.left(&s.title.replace('.', ":"), 89., y + 26., 16., INK, true);
                let preview = if !self.query.is_empty() {
                    let row = &s.rows[line];
                    format!(
                        "#{}  ·  {}    {}",
                        line + 1,
                        row.0.chars().take(21).collect::<String>(),
                        row.1.chars().take(35).collect::<String>()
                    )
                } else if s.rows.is_empty() {
                    "No confirmed captions captured".into()
                } else {
                    format!(
                        "{} caption{}  ·  {}",
                        s.rows.len(),
                        if s.rows.len() == 1 { "" } else { "s" },
                        s.rows[0].0.chars().take(37).collect::<String>()
                    )
                };
                c.fitted_left(&preview, 89., y + 51., 13., 485., DIM, false, true);
            }
            let ready = self.selected_session().is_some_and(|s| !s.rows.is_empty());
            let open_label = match self.resume() {
                Some((row, 0)) => format!("Resume at caption {}", row + 1),
                Some((row, part)) => format!("Resume caption {} · Part {}", row + 1, part.saturating_add(1)),
                None if !self.query.is_empty() => "Open matching caption".into(),
                None => "Open for revision".into(),
            };
            button(&c, &open_label, 24., 468., 240., 40., if ready { TEAL } else { LINE }, if ready { 0xffffffff } else { DIM });
            button(&c, "View text file ↗", 280., 468., 170., 40., 0xffe8eeea, INK);
            if self.query.is_empty() {
                button(&c, "Delete", 467., 468., 159., 40., 0xfff1e7e4, 0xffb33d31);
            } else {
                button(&c, "Clear search", 467., 468., 159., 40., 0xffe8eeea, INK);
            }
        }
        if self.page > 0 {
            c.left("← Previous", 26., 535., 14., INK, true)
        }
        c.text(&format!("{} / {}", self.page + 1, self.pages()), 325., 535., 13., DIM, false, false);
        if self.page + 1 < self.pages() {
            c.text("Next →", 579., 535., 14., INK, true, false);
        }
        c
    }
}
unsafe fn button(c: &Canvas, s: &str, x: f32, y: f32, w: f32, h: f32, bg: u32, fg: u32) {
    c.rounded(x, y, w, h, 12., bg);
    c.text(s, x + w / 2., y + h / 2., 14., fg, true, false);
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
#[cfg(test)]
#[path = "../tests/unit/transcripts.rs"]
mod tests;
