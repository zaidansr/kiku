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
    ptr::{null, null_mut},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*, System::LibraryLoader::GetModuleHandleW, UI::WindowsAndMessaging::*,
};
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
    let mut out=format!("Kiku transcript\nSession\t{}\nSaved locally on this PC. Captions may contain recognition or translation errors.\n",title);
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
fn parse(bytes: &[u8]) -> Result<(String, Vec<Row>)> {
    // Only decode complete records. An interrupted write can split a UTF-8 character.
    let end = bytes
        .iter()
        .rposition(|&b| b == b'\n')
        .context("Missing transcript header")?;
    let text = std::str::from_utf8(&bytes[..=end])?;
    ensure!(
        text.starts_with("Kiku transcript\n"),
        "This file is not a Kiku transcript"
    );
    let mut title = String::new();
    let mut rows: Vec<Row> = vec![];
    let mut pending = None;
    // A row is complete only after its newline-terminated English field.
    for line in text
        .split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
    {
        let line = line.trim_end_matches(['\n', '\r']);
        if let Some(v) = line.strip_prefix("Session\t") {
            title = v.to_owned()
        }
        if let Some(v) = line.strip_prefix("Japanese\t") {
            pending = Some(v.to_owned())
        }
        if let Some(v) = line.strip_prefix("English\t") {
            if let Some(jp) = pending.take() {
                rows.push((jp, v.to_owned()));
            }
        }
        if let Some((index, en)) = line
            .strip_prefix("English update\t")
            .and_then(|v| v.split_once('\t'))
        {
            if let Ok(i) = index.parse::<usize>() {
                if let Some(row) = rows.get_mut(i) {
                    row.1 = en.to_owned();
                }
            }
        }
    }
    Ok((title, rows))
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
                anyhow::bail!("Another Kiku window is saving. Try again.")
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

fn atomic_write(path: &Path, text: &str) -> Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let temp = path.with_file_name(format!(
        ".kiku-{}-{}-{}.tmp",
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
            .name("Kiku transcript".into())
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
        let words = reader.words(jp);
        let line = |j: usize| {
            words
                .iter()
                .map(|w| w[j].as_str())
                .collect::<Vec<_>>()
                .join(" ")
        };
        self.send(Update::Caption(Entry {
            at: due.duration_since(start).as_millis() as u64,
            jp: jp.into(),
            en: en.into(),
            hira: line(1),
            romaji: line(2),
            gloss: line(3),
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
                let words = reader.words(jp);
                let line = |j: usize| {
                    clean(
                        &words
                            .iter()
                            .map(|w| w[j].as_str())
                            .collect::<Vec<_>>()
                            .join(" "),
                    )
                };
                format!(
                    "Hiragana\t{}\nRomaji\t{}\nWord meanings\t{}\n",
                    line(1),
                    line(2),
                    line(3)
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
unsafe fn pasted_text(hwnd: HWND) -> Vec<u16> {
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
    let (_, rows) = parse(bytes)?;
    let mut output = String::new();
    let mut seen = std::collections::HashSet::new();
    let mut rows = rows.iter();
    let mut reading = ["", "", ""];
    let mut pending = false;
    let text = String::from_utf8_lossy(bytes);
    for line in text.lines() {
        let Some((field, value)) = line.split_once('\t') else {
            continue;
        };
        match field {
            "Japanese" => {
                reading = ["", "", ""];
                pending = true;
            }
            "Hiragana" => reading[0] = value,
            "Romaji" => reading[1] = value,
            "Word meanings" => reading[2] = value,
            "English" if pending => {
                pending = false;
                let Some((jp, en)) = rows.next() else {
                    break;
                };
                let front = clean(jp.trim());
                if front.is_empty() || seen.contains(&front) {
                    continue;
                }
                if !en.trim().is_empty() {
                    reading[2] = en;
                }
                let back = reading
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("  ·  ");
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
            _ => {}
        }
    }
    ensure!(!output.is_empty(), "No complete phrases to export yet.");
    Ok(output)
}

unsafe fn choose_export(hwnd: HWND) -> Result<Option<PathBuf>> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut name = wide(&format!("Kiku cards {}.tsv", local_name()));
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
    let temp = path.with_file_name(format!(
        ".kiku-{}-{}.tmp",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = (|| {
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.context("Could not save flashcards")
}

unsafe fn export_cards(hwnd: HWND, source: &Path) -> Result<()> {
    let Some(path) = choose_export(hwnd)? else {
        return Ok(());
    };
    let cards = phrase_cards(
        &fs::read(source).context("Could not read this session. Refresh and try again.")?,
    )?;
    save_cards(&path, &cards)?;
    let count = cards.lines().count();
    let unit = if count == 1 { "phrase" } else { "phrases" };
    let message = format!("Saved {count} {unit}.\n\nTo study in Anki, import the file as Basic cards with Tab as the separator. Use column 1 for Front and column 2 for Back.");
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
        let name = wide("KikuTranscriptLibrary");
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(handler);
        wc.hInstance = GetModuleHandleW(null());
        wc.hCursor = LoadCursorW(null_mut(), IDC_HAND);
        wc.hIcon = paint::app_icon();
        wc.lpszClassName = name.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            name.as_ptr(),
            wide("Kiku transcripts").as_ptr(),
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
        if key == 0x21 {
            self.page = self.page.saturating_sub(1);
            self.selected = self.page * 4;
            changed = true
        }
        if key == 0x22 {
            self.page = (self.page + 1).min(self.pages() - 1);
            self.selected = self.page * 4;
            changed = true
        }
        if key == 38 && self.selected > 0 {
            self.selected -= 1;
            self.page = self.selected / 4;
            changed = true
        }
        if key == 40 && self.selected + 1 < self.visible.len() {
            self.selected += 1;
            self.page = self.selected / 4;
            changed = true
        }
        if let Some((x, y)) = hit {
            if (77..111).contains(&y) && (535..626).contains(&x) {
                self.refresh(true);
                changed = true
            }
            for i in 0..4 {
                let n = self.page * 4 + i;
                if n < self.visible.len()
                    && (24..626).contains(&x)
                    && (126 + i as i32 * 80..198 + i as i32 * 80).contains(&y)
                {
                    self.selected = n;
                    changed = true
                }
            }
            if (516..555).contains(&y) && x < 130 {
                self.page = self.page.saturating_sub(1);
                self.selected = self.page * 4;
                changed = true
            }
            if (516..555).contains(&y) && x > 520 {
                self.page = (self.page + 1).min(self.pages() - 1);
                self.selected = self.page * 4;
                changed = true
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
        c.left("Kiku", 115., 31., 20., INK, true);
        if self.selected_session().is_some_and(|s| !s.rows.is_empty()) {
            button(
                &c,
                "Export flashcards",
                389.,
                12.,
                187.,
                38.,
                0xffe4efea,
                TEAL,
            );
        }
        c.text("×", 615., 31., 22., INK, false, false);
        c.rounded(24., 61., 602., 1., 0.5, LINE);
        c.left("Transcripts", 24., 94., 29., INK, true);
        c.text("Refresh", 579., 95., 13., TEAL, true, false);
        c.rounded(
            205.,
            70.,
            315.,
            38.,
            11.,
            if self.editing { TEAL } else { 0xffdce5e1 },
        );
        c.rounded(206., 71., 313., 36., 10., 0xffffffff);
        c.icon(paint::Icon::Search, 224., 89., 17., TEAL);
        if self.query.is_empty() {
            c.left(
                if self.editing {
                    "Type or paste a phrase"
                } else {
                    "Search captions     Ctrl + F"
                },
                242.,
                89.,
                13.,
                DIM,
                false,
            );
        } else {
            let mut text = self.query.as_str();
            while !text.is_empty() && c.text(text, 0., 0., 14., 0, false, true) > 235. {
                text = &text[text.chars().next().unwrap().len_utf8()..];
            }
            let w = c.text(text, 0., 0., 14., 0, false, true);
            c.text(text, 242. + w / 2., 89., 14., INK, false, true);
            if self.editing {
                c.rounded(245. + w, 80., 1.5, 18., 0.5, TEAL)
            }
            c.text("×", 502., 89., 19., DIM, false, false);
        }
        let text = if self.error.is_empty() && !self.query.is_empty() {
            format!(
                "{} match{}",
                self.visible.len(),
                if self.visible.len() == 1 { "" } else { "es" }
            )
        } else if self.error.is_empty() {
            format!(
                "{} saved session{} · Stored only on this PC",
                self.sessions.len(),
                if self.sessions.len() == 1 { "" } else { "s" }
            )
        } else {
            "Unable to update the library. Check your storage permissions.".into()
        };
        c.left(&text, 25., 114., 12., DIM, false);
        if self.visible.is_empty() && !self.query.is_empty() {
            c.text("No matching captions", 325., 260., 24., INK, true, false);
            c.text(
                "Try a shorter word or clear the search with Esc.",
                325.,
                302.,
                15.,
                DIM,
                false,
                false,
            );
        } else if self.sessions.is_empty() {
            c.rounded(248., 191., 154., 117., 23., 0xffe8eeeb);
            for i in 0..4 {
                c.rounded(
                    277.,
                    214. + i as f32 * 17.,
                    if i == 3 { 65. } else { 96. },
                    4.,
                    2.,
                    0xff9aada5,
                );
            }
            c.text(
                "Your next session starts on the bar",
                325.,
                349.,
                22.,
                INK,
                true,
                false,
            );
            c.text(
                "Use Record for a session or the star for one phrase.",
                325.,
                382.,
                15.,
                DIM,
                false,
                false,
            );
        } else {
            for (i, &(session, line)) in self.visible.iter().skip(self.page * 4).take(4).enumerate()
            {
                let s = &self.sessions[session];
                let y = 126. + 80. * i as f32;
                let selected = self.page * 4 + i == self.selected;
                let hovered = self.hover == Some(self.page * 4 + i);
                c.rounded(
                    24.,
                    y,
                    602.,
                    72.,
                    12.,
                    if selected {
                        0xffdcece5
                    } else if hovered {
                        0xffeef1ed
                    } else {
                        0xffffffff
                    },
                );
                c.rounded(
                    39.,
                    y + 17.,
                    35.,
                    38.,
                    7.,
                    if selected { TEAL } else { 0xffe7eeea },
                );
                if s.path.file_name().is_some_and(|f| f == BOOKMARKS) {
                    c.star(56., y + 36., 0xffefad32, true);
                } else {
                    for line in 0..3 {
                        c.rounded(
                            47.,
                            y + 28. + line as f32 * 6.,
                            19.,
                            2.,
                            1.,
                            if selected { 0xffffffff } else { TEAL },
                        )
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
                let width = c.text(&preview, -1000., -1000., 13., 0, false, true);
                c.text(
                    &preview,
                    89. + width.min(485.) / 2.,
                    y + 51.,
                    13. * (485. / width.max(1.)).min(1.),
                    DIM,
                    false,
                    true,
                );
            }
            let ready = self.selected_session().is_some_and(|s| !s.rows.is_empty());
            let open_label = match self.resume() {
                Some((row, 0)) => format!("Resume at caption {}", row + 1),
                Some((row, part)) => {
                    format!(
                        "Resume caption {} · Part {}",
                        row + 1,
                        part.saturating_add(1)
                    )
                }
                None if !self.query.is_empty() => "Open matching caption".into(),
                None => "Open for revision".into(),
            };
            button(
                &c,
                &open_label,
                24.,
                468.,
                240.,
                40.,
                if ready { TEAL } else { LINE },
                if ready { 0xffffffff } else { DIM },
            );
            button(
                &c,
                "View text file ↗",
                280.,
                468.,
                170.,
                40.,
                0xffe8eeea,
                INK,
            );
            if self.query.is_empty() {
                button(&c, "Delete", 467., 468., 159., 40., 0xfff1e7e4, 0xffb33d31);
            } else {
                button(&c, "Clear search", 467., 468., 159., 40., 0xffe8eeea, INK);
            }
        }
        if self.page > 0 {
            c.left("← Previous", 26., 535., 14., INK, true)
        }
        c.text(
            &format!("{} / {}", self.page + 1, self.pages()),
            325.,
            535.,
            13.,
            DIM,
            false,
            false,
        );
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
mod tests {
    use super::*;
    #[test]
    fn recorded_session_roundtrip() {
        let root = std::env::temp_dir().join(format!(
            "kiku-transcripts-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let r = Reader::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
        let mut recorder = Recorder::default();
        recorder.start_at(&root).unwrap();
        recorder.stop().unwrap();
        assert!(scan(&root).unwrap().is_empty());
        let prior = Instant::now();
        recorder.start_at(&root).unwrap();
        assert!(recorder.active());
        recorder.push(prior, "海", "sea", &r).unwrap();
        assert_eq!(recorder.count(), 0);
        let due = Instant::now();
        recorder.push(due, "海がきれい", "", &r).unwrap();
        recorder.translate(due, "The sea is beautiful.").unwrap();
        recorder.stop().unwrap();
        recorder.push(Instant::now(), "日本", "Japan", &r).unwrap();
        assert_eq!(recorder.count(), 1);
        let sessions = scan(&root).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].rows[0],
            ("海がきれい".into(), "The sea is beautiful.".into())
        );
        let contents = fs::read_to_string(&sessions[0].path).unwrap();
        assert!(contents.contains("Hiragana\t"));
        assert!(contents.contains("Romaji\t"));
        assert!(contents.contains("[00:00:"));
        fs::remove_file(&sessions[0].path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    #[ignore = "Measures disk throughput on the current machine"]
    fn transcript_throughput() {
        let root = std::env::temp_dir().join(format!(
            "kiku-throughput-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let r = Reader::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
        let mut recorder = Recorder::default();
        let mut latencies = vec![];
        recorder.start_at(&root).unwrap();
        let start = Instant::now();
        for i in 0..300 {
            let t = Instant::now();
            recorder.push(t, "電車に乗ろう", "", &r).unwrap();
            recorder
                .translate(t, &format!("Let's take the train. {i}"))
                .unwrap();
            latencies.push(t.elapsed().as_micros());
        }
        let queued = start.elapsed();
        recorder.stop().unwrap();
        let total = start.elapsed();
        latencies.sort_unstable();
        println!("300 caption pairs: dispatch={queued:?}, total={total:?}, median={}us, p95={}us, max={}us",latencies[150],latencies[285],latencies[299]);
        let sessions = scan(&root).unwrap();
        assert_eq!(sessions[0].rows.len(), 300);
        for (i, row) in sessions[0].rows.iter().enumerate() {
            assert_eq!(row.1, format!("Let's take the train. {i}"));
        }
        fs::remove_file(&sessions[0].path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn interrupted_corrections_and_partial_line() {
        let text="Kiku transcript\nSession\tTest\nJapanese\t駅\nEnglish\t\nJapanese\t駅\nEnglish\tstation\nEnglish update\t0\tthe station\nJapanese\t海\nEnglish\tpartial";
        let mut broken = text.as_bytes().to_vec();
        broken.extend([0xe3, 0x81]);
        let (_, rows) = parse(&broken).unwrap();
        assert_eq!(
            rows,
            vec![
                ("駅".into(), "the station".into()),
                ("駅".into(), "station".into())
            ]
        );
    }
    #[test]
    fn repeated_sentences_with_delayed_english() {
        let root = std::env::temp_dir().join(format!(
            "kiku-delay-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reader = Reader::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
        let mut rec = Recorder::default();
        rec.start_at(&root).unwrap();
        let due = Instant::now();
        let stamp = |i| due + std::time::Duration::from_millis(i);
        for i in 0..1000 {
            rec.push(stamp(i), "駅", "", &reader).unwrap();
        }
        for i in (0..1000).rev() {
            rec.translate(stamp(i), &format!("Station {i}")).unwrap();
        }
        rec.stop().unwrap();
        let sessions = scan(&root).unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].rows.len(), 1000);
        for (i, row) in sessions[0].rows.iter().enumerate() {
            assert_eq!(row.1, format!("Station {i}"));
        }
        assert!(!fs::read_to_string(&sessions[0].path)
            .unwrap()
            .contains("English update\t"));
        fs::remove_file(&sessions[0].path).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn writer_failures_reach_stop() {
        let (tx, rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            drop(rx);
            anyhow::bail!("Disk error")
        });
        let mut rec = Recorder {
            writer: Some(Writer { tx, thread }),
            started: Some(Instant::now()),
            indices: Default::default(),
        };
        assert!(rec.stop().unwrap_err().to_string().contains("Disk error"));
        assert!(!rec.active());
    }
    #[test]
    fn bookmarks_persist_toggle_and_protect_existing_files() {
        let root = std::env::temp_dir().join(format!(
            "kiku-stars-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reader = Reader::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
        let mut marks = Bookmarks::default();
        let a = ("駅".into(), "station".into());
        let b = ("電車".into(), "train".into());
        assert!(marks.toggle_at(&root, &a, &reader).unwrap());
        assert!(marks.toggle_at(&root, &b, &reader).unwrap());
        assert_eq!(scan(&root).unwrap()[0].rows, vec![b.clone(), a.clone()]);
        let word = reader.words("駅").remove(0);
        Bookmarks::rate_at(&root, &reader, &word, true).unwrap();
        marks = Bookmarks::load(&root).unwrap();
        assert_eq!(
            marks.schedule.status(&word, crate::schedule::now()),
            "EXTRA PRACTICE"
        );
        assert_eq!(marks.rows, vec![b.clone(), a.clone()]);

        let shared = ("駅で".into(), "at the station".into());
        assert!(marks.toggle_at(&root, &shared, &reader).unwrap());
        assert!(!marks.toggle_at(&root, &a, &reader).unwrap());
        assert_eq!(
            marks.schedule.status(&word, crate::schedule::now()),
            "EXTRA PRACTICE"
        );
        assert!(!marks.toggle_at(&root, &shared, &reader).unwrap());
        assert_eq!(
            marks.schedule.status(&word, crate::schedule::now()),
            "NEW WORD"
        );
        assert!(!marks.toggle_at(&root, &b, &reader).unwrap());
        assert!(scan(&root).unwrap().is_empty());
        marks.toggle_at(&root, &a, &reader).unwrap();
        let path = root.join(BOOKMARKS);
        fs::remove_file(&path).unwrap();
        marks.toggle_at(&root, &b, &reader).unwrap();
        assert_eq!(marks.rows, vec![b.clone()]);
        fs::write(&path, "Unrelated file").unwrap();
        assert!(marks.toggle_at(&root, &a, &reader).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "Unrelated file");
        fs::remove_file(path).unwrap();
        fs::remove_file(root.join(STUDY_LOCK)).unwrap();
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn search_handles_kana_romaji_and_late_english() {
        let bytes="Kiku transcript\nSession\tTest\nJapanese\t電車\nHiragana\tでん しゃ\nRomaji\tDEN SHA\nWord meanings\ttrain\nEnglish\told text\nEnglish update\t0\tCatch the railway\nJapanese\t海\nEnglish\tsea\n".as_bytes();
        let (_, rows) = parse(bytes).unwrap();
        let index = search_index(bytes, &rows);
        for q in ["電車", "デンシャ", "でんしゃ", "Densha", "TrAiN", "Railway"] {
            assert!(index[0].contains(&normalize(q)));
            assert!(!index[1].contains(&normalize(q)));
        }
        assert!(!index[0].contains("oldtext"));
        assert_eq!(normalize("NOrō"), "noro");
        assert_eq!(
            normalize("電車　アツイ ŌūĀēī\tİ"),
            "電車あついouaeii\u{307}"
        );
    }
    #[test]
    fn flashcard_export_roundtrip() {
        let bytes = "Kiku transcript\nSession\tBookmarks\nJapanese\t駅\nHiragana\tえき\nRomaji\teki\nEnglish\tOld\nJapanese\t海\nWord meanings\tsea\nEnglish\t\nJapanese\t駅\nEnglish\tDuplicate\nEnglish update\t0\tTrain\tstation\nJapanese\t@駅\nEnglish\t=1+1\nJapanese\tIncomplete\nEnglish\tPartial".as_bytes();
        let cards = phrase_cards(bytes).unwrap();
        assert_eq!(
            cards,
            "駅\tえき  ·  eki  ·  Train station\n海\tsea\n'@駅\t'=1+1\n"
        );
        assert_eq!(
            phrase_cards("Kiku transcript\nJapanese\t海\nEnglish\t\"sea\"\n".as_bytes()).unwrap(),
            "海\t\"\"\"sea\"\"\"\n"
        );
        assert!(phrase_cards(b"Kiku transcript\n").is_err());
        assert!(phrase_cards(b"Invalid\n").is_err());
        let root = std::env::temp_dir().join(format!("kiku-cards-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let source = root.join(BOOKMARKS);
        fs::write(&source, bytes).unwrap();
        assert!(save_cards(&source, &cards).is_err());
        let out = root.join("旅行.TSV");
        save_cards(&out, "prior").unwrap();
        save_cards(&out, &cards).unwrap();
        assert_eq!(fs::read_to_string(&out).unwrap(), cards);
        assert_eq!(fs::read(&source).unwrap(), bytes);
        fs::remove_file(source).unwrap();
        fs::remove_file(out).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    #[ignore = "Measures synthetic transcript library reloads"]
    fn library_throughput() {
        let root = std::env::temp_dir().join(format!(
            "kiku-library-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let entry = Entry {
            at: 2345,
            jp: "今日は電車で海に行こう".into(),
            hira: "きょう は でんしゃ で うみ に いこう".into(),
            romaji: "kyou wa densha de umi ni ikou".into(),
            gloss: "today topic train by sea to let's go".into(),
            en: "Let's take the train to the sea today.".into(),
        };
        let data = serialize("Session", &vec![entry; 500]);
        let paths = (0..80)
            .map(|i| root.join(format!("{i:03}.txt")))
            .collect::<Vec<_>>();
        for p in &paths {
            fs::write(p, &data).unwrap();
        }
        let mut sessions = vec![];
        for phase in ["cold", "reopen", "one_changed"] {
            let mut times = vec![];
            for i in 0..7 {
                if phase == "cold" {
                    sessions.clear();
                }
                if phase == "one_changed" {
                    fs::write(&paths[0], format!("{data}English update\t0\tEdit {i}\n")).unwrap();
                }
                let start = Instant::now();
                sessions = reload(&root, &mut sessions, false).unwrap();
                times.push(start.elapsed().as_micros());
                assert_eq!(sessions.len(), 80);
                assert_eq!(sessions[0].search.len(), 500);
                if phase == "one_changed" {
                    assert_eq!(sessions.last().unwrap().rows[0].1, format!("Edit {i}"));
                }
            }
            times.sort_unstable();
            println!("LIB {phase} median={}us max={}us", times[3], times[6]);
        }
        for p in paths {
            fs::remove_file(p).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }
    #[test]
    fn library_reuses_only_matching_content() {
        unsafe {
            paint::init();
        }
        let root = std::env::temp_dir().join(format!(
            "kiku-reload-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("a.txt");
        let extra = root.join(BOOKMARKS);
        let make = |word: &str| {
            format!("Kiku transcript\nSession\tTest\nJapanese\t駅\nEnglish\ttrain\nJapanese\t海\nEnglish\t{word}\n")
        };
        fs::write(&path, make("sea")).unwrap();
        let mut lib = unsafe { Library::new().unwrap() };
        lib.refresh_from(&root, false).unwrap();
        lib.set_query("sea".into());
        let old = lib.sessions[0].search.as_ptr();
        fs::write(&extra, make("sea")).unwrap();
        // A newer session must not take the selected match.
        let newer = root.join("z.txt");
        fs::write(&newer, make("sea")).unwrap();
        lib.refresh_from(&root, false).unwrap();
        assert_eq!(lib.selected_session().unwrap().path, path);
        assert_eq!(lib.selected_session().unwrap().search.as_ptr(), old);
        assert_eq!(lib.matched_line(), 1);
        assert_eq!(lib.visible.len(), 3);
        fs::write(&extra, make("sky")).unwrap();
        assert!(lib
            .sessions
            .iter()
            .find(|s| s.path == extra)
            .unwrap()
            .remove_if_unchanged()
            .is_err());
        assert_eq!(fs::read_to_string(&extra).unwrap(), make("sky"));
        fs::remove_file(&newer).unwrap();
        lib.refresh_from(&root, false).unwrap();
        assert_eq!(lib.visible.len(), 1);
        assert_eq!(lib.selected_session().unwrap().path, path);
        lib.set_query("sky".into());
        assert!(lib.is_bookmarks());
        lib.sessions
            .iter_mut()
            .find(|s| s.path == extra)
            .unwrap()
            .search
            .clear();
        lib.refresh_from(&root, true).unwrap();
        assert!(lib.is_bookmarks());
        assert!(lib.refresh_from(&path, false).is_err());
        assert!(lib.is_bookmarks());
        fs::remove_file(path).unwrap();
        fs::remove_file(extra).unwrap();
        fs::remove_file(root.join(STUDY_LOCK)).unwrap();
        fs::remove_dir(&root).unwrap();
        lib.refresh_from(&root, false).unwrap();
        assert!(lib.sessions.is_empty() && lib.visible.is_empty());
    }

    #[test]
    fn reading_position_survives_reopen_and_yields_to_search() {
        unsafe {
            paint::init();
        }
        let root = std::env::temp_dir().join(format!(
            "kiku-position-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let file = root.join("episode.txt");
        let pos = root.join(POSITIONS);
        let data="Kiku transcript\nSession\tEpisode one\nJapanese\t海に行こう\nEnglish\tBeach\nJapanese\t今日は友達と一緒に電車に乗って海を見に行きました\nEnglish\tTrain ride\n";
        fs::write(&file, data).unwrap();
        let mut lib = unsafe { Library::new().unwrap() };
        lib.refresh_from(&root, false).unwrap();
        assert_eq!(lib.revision_start(), (0, 0));
        lib.save_progress(1, 1).unwrap();
        assert!(!fs::read_to_string(&pos).unwrap().contains("海"));
        drop(lib);
        let mut lib = unsafe { Library::new().unwrap() };
        lib.refresh_from(&root, false).unwrap();
        assert_eq!(lib.revision_start(), (1, 1));
        if let Ok(path) = std::env::var("KIKU_STUDY_PREVIEW") {
            unsafe {
                lib.draw()
                    .export(Path::new(&path).join("resume.raw"))
                    .unwrap();
            }
        }
        lib.set_query("beach".into());
        assert_eq!(lib.revision_start(), (0, 0));
        lib.save_progress(0, 0).unwrap();
        lib.set_query("ride".into());
        assert_eq!(lib.revision_start(), (1, 0));
        lib.set_query(String::new());
        assert_eq!(lib.revision_start(), (1, 1));
        lib.save_progress(0, 0).unwrap();
        lib.refresh_from(&root, false).unwrap();
        assert_eq!(lib.revision_start(), (0, 0));
        lib.save_progress(1, 1).unwrap();
        fs::write(&file, data.replace("Beach", "Water")).unwrap();
        lib.refresh_from(&root, false).unwrap();
        assert_eq!(lib.revision_start(), (0, 0));
        fs::write(&pos, "invalid").unwrap();
        assert!(lib.save_progress(1, 1).is_err());
        assert_eq!(fs::read_to_string(&pos).unwrap(), "invalid");
        lib.refresh_from(&root, false).unwrap();
        assert_eq!(lib.revision_start(), (0, 0));
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            data.replace("Beach", "Water")
        );
        fs::remove_file(file).unwrap();
        fs::remove_file(pos).unwrap();
        fs::remove_file(root.join(STUDY_LOCK)).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn concurrent_bookmark_edits_preserve_ratings_and_rows() {
        let reader = Reader::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("app")).unwrap();
        let root = std::env::temp_dir().join(format!(
            "kiku-marks-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut first = Bookmarks::default();
        first
            .toggle_at(&root, &("駅".into(), "station".into()), &reader)
            .unwrap();
        let word = reader.words("駅").remove(0);
        let barrier = std::sync::Barrier::new(4);
        std::thread::scope(|scope| {
            for jp in ["電車", "海", "空"] {
                let (root, reader, barrier) = (&root, &reader, &barrier);
                scope.spawn(move || {
                    let mut marks = Bookmarks::load(root).unwrap();
                    barrier.wait();
                    assert!(marks
                        .toggle_at(root, &(jp.into(), String::new()), reader)
                        .unwrap());
                });
            }
            barrier.wait();
            Bookmarks::rate_at(&root, &reader, &word, true).unwrap();
        });
        let current = Bookmarks::load(&root).unwrap();
        assert_eq!(current.rows.len(), 4);
        assert_eq!(
            current.schedule.status(&word, crate::schedule::now()),
            "EXTRA PRACTICE"
        );
        fs::remove_file(root.join(BOOKMARKS)).unwrap();
        fs::remove_file(root.join(STUDY_LOCK)).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn concurrent_readers_preserve_each_others_positions() {
        unsafe {
            paint::init();
        }
        let root = std::env::temp_dir().join(format!(
            "kiku-merge-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let data="Kiku transcript\nSession\tTest\nJapanese\t海\nEnglish\tsea\nJapanese\t電車\nEnglish\ttrain\n";
        for i in 0..6 {
            fs::write(root.join(format!("{i}.txt")), data).unwrap();
        }
        let foreign = root.join("reading-v1.tmp");
        fs::write(&foreign, "preserve").unwrap();
        let sessions = scan(&root).unwrap();
        let mut first = unsafe { Library::new().unwrap() };
        let mut second = unsafe { Library::new().unwrap() };
        first.refresh_from(&root, false).unwrap();
        second.refresh_from(&root, false).unwrap();
        second.selected = 1;
        first.save_progress(1, 0).unwrap();
        second.save_progress(1, 0).unwrap();
        first.refresh_from(&root, false).unwrap();
        assert_eq!(first.positions.len(), 2);
        first.save_progress(0, 0).unwrap();
        second.save_progress(0, 0).unwrap();
        assert!(second.positions.is_empty());
        let barrier = std::sync::Barrier::new(sessions.len());
        std::thread::scope(|scope| {
            for session in &sessions {
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    session.update_position(1, 0).unwrap();
                });
            }
        });
        let path = root.join(POSITIONS);
        let all = || serde_json::from_slice::<Positions>(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(all().len(), 6);
        sessions[0].remove_if_unchanged().unwrap();
        sessions[0].update_position(0, 0).unwrap();
        assert!(sessions[0].update_position(1, 0).is_err());
        assert_eq!(all().len(), 5);
        fs::write(&sessions[1].path, data.replace("sea", "sky")).unwrap();
        assert!(sessions[1].update_position(0, 0).is_err());
        sessions[2].update_position(0, 0).unwrap();
        assert_eq!(all().len(), 4);
        assert_eq!(fs::read_to_string(&foreign).unwrap(), "preserve");
        for s in &sessions[1..] {
            fs::remove_file(&s.path).unwrap();
        }
        for file in [path, foreign, root.join(STUDY_LOCK)] {
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn library_render() {
        unsafe {
            paint::init();
            let mut lib = Library::new().unwrap();
            lib.sessions = vec![Session {
                fingerprint: 0,
                search: vec!["海がきれい\tumi".into()],
                path: PathBuf::from("sample.txt"),
                title: "2026-12-15  20.30.00".into(),
                rows: vec![("海がきれい".into(), "The sea is beautiful.".into())],
            }];
            lib.refilter();
            if let Ok(p) = std::env::var("KIKU_STUDY_PREVIEW") {
                lib.draw()
                    .export(Path::new(&p).join("transcripts.raw"))
                    .unwrap()
            }
            assert_eq!(lib.pages(), 1);
            assert_eq!(lib.hovered_row(35, 135), None);
            lib.selected = 1;
            for x in 24..626 {
                assert_eq!(lib.hovered_row(x, 160), Some(0));
            }
            assert_eq!(lib.hovered_row(50, 198), None);
            assert_eq!(lib.hovered_row(660, 160), None);
        }
    }
}
