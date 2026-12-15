use super::*;
pub fn demo_frames(dir: &std::path::Path) -> anyhow::Result<()> {
    let reader = reading::Reader::open(dir)?;
    let folder = std::path::Path::new("work/frames");
    std::fs::create_dir_all(folder)?;
    let rows: Vec<Vec<(String, String)>> =
        serde_json::from_slice(&std::fs::read("work/frames.json")?)?;
    unsafe {
        paint::init();
        for i in 0..=10 {
            paint::toolbar("Listening", true, false, i as f32 / 10.)
                .export(folder.join(format!("bar{i}.raw")))?;
        }
        paint::toolbar("Ready", false, false, 0.).export(folder.join("ready.raw"))?;
        let mut sidebar = paint::Sidebar::default();
        for (i, history) in rows.iter().enumerate() {
            sidebar
                .render(&reader, history, paint::WIDTH, 610, 23.)
                .export(folder.join(format!("row{i}.raw")))?;
        }
    }
    Ok(())
}
pub fn bench(dir: &std::path::Path) -> anyhow::Result<()> {
    let r = reading::Reader::open(dir)?;
    let mut log = String::new();
    for s in [
        "あんたたち何してるの？",
        "今日はとてもいい天気ですね。",
        "私は日本語を話します。行ってください！",
    ] {
        log.push_str(&format!("{:?}\n", r.words(s)))
    }
    let raw = std::fs::read(
        std::env::args()
            .nth(2)
            .ok_or_else(|| anyhow::anyhow!("Missing test file"))?,
    )?;
    anyhow::ensure!(
        raw.len() >= 128 + 26000 * 4 && raw.starts_with(b"\x93NUMPY"),
        "Expected the 16 kHz float32 test fixture"
    );
    let x: Vec<f32> = raw[128..]
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
        .collect();
    if std::env::args().nth(3).as_deref() == Some("--pipeline") {
        return pipeline(dir, &r, &x);
    }
    let mut m = speech::Model::open(dir)?;
    if std::env::args().nth(3).as_deref() == Some("--recordings") {
        let mut inputs = Vec::new();
        let heldout = std::env::args().any(|a| a == "--holdout");
        for path in std::fs::read_to_string(if heldout {
            "work/checkrecordings.txt"
        } else {
            "work/recordings.txt"
        })?
        .lines()
        {
            let raw = std::fs::read(path)?;
            let mut detector = audio::Phrases::listening();
            let mut clips = Vec::new();
            let samples: Vec<_> = raw
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            for block in samples
                .chunks_exact(320)
                .chain(std::iter::repeat_n(&[0.; 320][..], 10))
            {
                if let Some((clip, true)) = detector.feed(block) {
                    clips.push(clip);
                }
            }
            inputs.push(clips);
        }
        m.decode(&[0.; 16000], false)?;
        let mut report = String::new();
        for ctx in [256, 0, 512] {
            if ctx != 256 && std::env::args().any(|a| a == "--quick") {
                break;
            }
            for (i, clips) in inputs.iter().enumerate() {
                for (j, clip) in clips.iter().enumerate() {
                    let t = std::time::Instant::now();
                    let text = m.tuned(clip, false, ctx)?;
                    report += &format!(
                        "{ctx} {i} {j} {} {} {text}\n",
                        clip.len() / 16,
                        t.elapsed().as_millis()
                    );
                }
            }
            std::fs::write(
                if heldout {
                    "work/check-results.txt"
                } else {
                    "work/recorded-results.txt"
                },
                &report,
            )?;
        }
        return Ok(());
    }
    if std::env::args().nth(3).as_deref() == Some("--contexts") {
        let mut detector = audio::Phrases::listening();
        let mut clips = Vec::new();
        for block in x
            .chunks_exact(320)
            .chain(std::iter::repeat_n(&[0.; 320][..], 10))
        {
            if let Some((samples, true)) = detector.feed(block) {
                clips.push(samples);
            }
        }
        m.decode(&[0.; 16000], false)?;
        let mut report = String::new();
        let sweep = std::env::args().any(|v| v == "--padding");
        let settings: &[i32] = if sweep {
            &[
                0, 20, 40, 60, 80, 100, 120, 140, 160, 200, 240, 300, 400, 500,
            ]
        } else {
            &[256, 224, 240, 272, 288, 320, 384, 512, 768, 0]
        };
        for &ctx in settings {
            for (i, clip) in clips.iter().enumerate() {
                let start = std::time::Instant::now();
                let text = if sweep {
                    let mut padded = vec![0.; ctx as usize * 16];
                    padded.extend_from_slice(clip);
                    m.decode(&padded, false)?
                } else {
                    m.tuned(clip, false, ctx)?
                };
                report += &format!("{ctx} {i} {} {text}\n", start.elapsed().as_millis());
            }
            std::fs::write(
                if sweep {
                    "work/padding.txt"
                } else {
                    "work/contexts.txt"
                },
                &report,
            )?;
        }
        return Ok(());
    }
    if std::env::args().nth(3).as_deref() == Some("--threads") {
        let mut clips = Vec::new();
        for file in ["test", "s0", "s1", "s2", "s3"] {
            let raw = std::fs::read(format!("work/{file}.npy"))?;
            let samples = raw[128..]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>();
            let mut detector = audio::Phrases::listening();
            let mut first = true;
            for b in samples
                .chunks_exact(320)
                .chain(std::iter::repeat_n(&[0.; 320][..], 10))
            {
                if let Some((x, end)) = detector.feed(b) {
                    if first || end {
                        clips.push(x)
                    }
                    first = end;
                }
            }
        }
        m.decode(&clips[0], false)?;
        let mut baseline = None;
        let mut stats = String::new();
        for threads in [4, 1, 2, 6, 6, 2, 1, 4] {
            m.1 = threads;
            let mut times = Vec::new();
            let mut lines = Vec::new();
            for clip in &clips {
                let t = std::time::Instant::now();
                lines.push(m.decode(clip, false)?);
                times.push(t.elapsed().as_millis());
            }
            let reference = baseline.get_or_insert_with(|| lines.clone());
            let same = lines
                .iter()
                .zip(reference.iter())
                .filter(|(a, b)| a == b)
                .count();
            times.sort_unstable();
            stats += &format!(
                "{threads} threads {same}/{} identical {times:?}\n",
                lines.len()
            );
            std::fs::write("work/threads.txt", &stats)?;
        }
        return Ok(());
    }
    if std::env::args().nth(3).as_deref() == Some("--onsets") {
        m.decode(&[0.; 16000], false)?;
        let mut results = String::new();
        let extended = std::env::args().any(|a| a == "--extended");
        let files = ["test", "s0", "s1", "s2", "s3"]
            .into_iter()
            .map(String::from)
            .chain((0..if extended { 16 } else { 0 }).map(|i| format!("hold{i}")));
        for file in files {
            let raw = std::fs::read(format!("work/{file}.npy"))?;
            let audio = raw[128..]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>();
            let onset = audio
                .chunks_exact(320)
                .position(|b| b.iter().map(|v| v * v).sum::<f32>() > 0.002f32.powi(2) * 320.)
                .unwrap()
                * 320;
            for ms in
                (if extended { 220 } else { 160 }..=if extended { 500 } else { 420 }).step_by(20)
            {
                let Some(input) = audio.get(onset.saturating_sub(1600)..onset + ms * 16) else {
                    break;
                };
                let t = std::time::Instant::now();
                let text = m.decode(input, false)?;
                results += &format!("{file} {ms} {} {text}\n", t.elapsed().as_millis());
            }
        }
        std::fs::write(
            if extended {
                "work/extended.txt"
            } else {
                "work/onsets.txt"
            },
            results,
        )?;
        return Ok(());
    }
    for n in [x.len(), 9000, 26000, x.len(), x.len()] {
        let t = std::time::Instant::now();
        let s = m.decode(&x[..n], false)?;
        log += &format!("{n} {s} {:?}\n", t.elapsed());
    }
    log += &m.decode(&x, true)?;
    log += "\n";
    for round in 1..=3 {
        log += &format!("round {round}\n");
        let mut draft = speech::Draft::default();
        let mut phrases = audio::Phrases::listening();
        let start = std::time::Instant::now();
        let mut last_loud = 0;
        for (i, b) in x
            .chunks_exact(320)
            .chain(std::iter::repeat_n(&[0f32; 320][..], 10))
            .enumerate()
        {
            let elapsed = (i + 1) as u64 * 20;
            std::thread::sleep(
                std::time::Duration::from_millis(elapsed).saturating_sub(start.elapsed()),
            );
            if b.iter().map(|v| v * v).sum::<f32>() > 0.002f32.powi(2) * 320. {
                last_loud = elapsed;
            }
            if let Some((input, end)) = phrases.feed(b) {
                let s = draft.recognize(&mut m, &input, end)?;
                let words = r.words(&s);
                log += &format!(
                    "{} ms at +{} ms end={end} {} words {s}\n",
                    start.elapsed().as_millis(),
                    start.elapsed().as_millis() - last_loud as u128,
                    words.len()
                );
            }
        }
    }
    std::fs::write("work/result.txt", log)?;
    Ok(())
}

fn pipeline(dir: &std::path::Path, reader: &reading::Reader, x: &[f32]) -> anyhow::Result<()> {
    use live::Event;
    use std::time::{Duration, Instant};
    unsafe { paint::init() }
    let engine = live::Live::new(dir.to_owned());
    unsafe { paint::LiveCaption::warm(reader) }
    anyhow::ensure!(matches!(
        engine.events.recv_timeout(Duration::from_secs(90))?,
        Event::Ready
    ));
    let mut log = String::new();
    let suite = std::env::args().nth(4).as_deref() == Some("--suite");
    let rounds = match std::env::args().nth(4).as_deref() {
        Some("--suite") => 5,
        Some("--once") => 1,
        _ => 3,
    };
    for round in 1..=rounds {
        let extra: Vec<f32>;
        let x = if suite && round > 1 {
            let raw = std::fs::read(format!("work/s{}.npy", round - 2))?;
            extra = raw[128..]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            &extra[..]
        } else {
            x
        };
        let mut detector = audio::Phrases::listening();
        let onset = x
            .chunks_exact(320)
            .position(|b| b.iter().map(|v| v * v).sum::<f32>() > 0.002f32.powi(2) * 320.)
            .unwrap_or(0)
            * 20;
        log += &format!("{round} onset {onset}\n");
        let mut ends = Vec::new();
        for (i, b) in x
            .chunks_exact(320)
            .chain(std::iter::repeat_n(&[0.; 320][..], 10))
            .enumerate()
        {
            if matches!(detector.feed(b), Some((_, true))) {
                ends.push((i + 1) * 20)
            }
        }
        log += &format!("{round} detector confirmations {ends:?}\n");
        let mut sidebar = paint::Sidebar::default();
        let mut current = paint::LiveCaption::default();
        let mut prior_rows = Vec::new();
        let mut history = Vec::<(String, String)>::new();
        let mut keys = Vec::new();
        let mut completed = 0;
        let mut draft = false;
        let start = Instant::now();
        let feeder = engine.replay_sender(round);
        std::thread::scope(|scope| -> anyhow::Result<()> {
            scope.spawn(move || feeder(x, start));
            while completed < ends.len() {
                let event = engine
                    .events
                    .recv_timeout(Duration::from_secs(6))
                    .inspect_err(|_| {
                        let _ = std::fs::write("work/pipeline-partial.txt", &log);
                    })?;
                let received = start.elapsed().as_millis();
                let mut timing = None;
                let kind = match event {
                    Event::Caption(id, s, end, immediate, trace) if id == round => {
                        if draft {
                            keys.pop();
                        }
                        keys.push(trace.due);
                        timing = Some(trace);
                        let previous = if draft { history.pop() } else { None };
                        draft = !end;
                        let en = previous
                            .filter(|r| r.0 == s)
                            .map(|r| r.1)
                            .unwrap_or_default();
                        // Silence can produce an empty final, which has no translation job.
                        if end && (immediate.is_some() || s.is_empty()) {
                            completed += 1;
                        }
                        history.push((s, immediate.unwrap_or(en)));
                        if end {
                            "final"
                        } else {
                            "draft"
                        }
                    }
                    Event::Preview(id, jp, en, due)
                        if id == round
                            && draft
                            && keys.last() == Some(&due)
                            && history.last().is_some_and(|r| r.0 == jp) =>
                    {
                        history.last_mut().unwrap().1 = en;
                        "preview"
                    }
                    Event::English(id, _, en, due) if id == round => {
                        let row = &mut history[keys.iter().position(|k| *k == due).unwrap()];
                        row.1 = en;
                        completed += 1;
                        "English"
                    }
                    Event::Skipped(id,n) if id==round => anyhow::bail!("Skipped {n} confirmations"),
                    Event::Error(_, s) => anyhow::bail!(s),
                    _ => continue,
                };
                let (row, rows) = history.split_last().unwrap();
                sidebar.archive(&mut current, rows.last(), &row.0);
                unsafe {
                    let (_, height) = current.render(reader, &row.0, &row.1, paint::WIDTH, 23.);
                    if prior_rows != rows {
                        sidebar.render(
                            reader,
                            rows,
                            paint::WIDTH,
                            (1000 - height - 16).max(1),
                            23.,
                        );
                        prior_rows = rows.to_vec();
                    }
                }
                let rendered = Instant::now();
                log += &format!(
                    "{round} {kind} {received} {} {:?}\n",
                    (rendered - start).as_millis(),
                    history.last().unwrap()
                );
                if let Some(t) = timing {
                    let stages = [
                        t.due - start,
                        t.queued - t.due,
                        t.started - t.queued,
                        t.decoded - t.started,
                        rendered - t.decoded,
                        rendered - t.due,
                    ]
                    .map(|d| d.as_micros());
                    log += &format!("{round} timing_us {kind} {stages:?}\n");
                }
            }
            Ok(())
        })?;
        std::fs::write("work/pipeline.txt", &log)?;
    }
    Ok(())
}
