    use super::*;
    fn test_asset_dir() -> PathBuf {
        std::env::var_os("KOTOBAR_TEST_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("app"))
    }
    #[test]
    fn recorded_session_roundtrip() {
        let root = std::env::temp_dir().join(format!(
            "kotobar-transcripts-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let r = Reader::open(&test_asset_dir()).unwrap();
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
            "kotobar-throughput-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let r = Reader::open(&test_asset_dir()).unwrap();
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
            "kotobar-delay-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reader = Reader::open(&test_asset_dir()).unwrap();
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
            "kotobar-stars-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let reader = Reader::open(&test_asset_dir()).unwrap();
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
        let bytes="KotoBar transcript\nSession\tTest\nJapanese\t電車\nHiragana\tでん しゃ\nRomaji\tDEN SHA\nWord meanings\ttrain\nEnglish\told text\nEnglish update\t0\tCatch the railway\nJapanese\t海\nEnglish\tsea\n".as_bytes();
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
        let bytes = "KotoBar transcript\nSession\tBookmarks\nJapanese\t駅\nHiragana\tえき\nRomaji\teki\nEnglish\tOld\nJapanese\t海\nWord meanings\tsea\nEnglish\t\nJapanese\t駅\nEnglish\tDuplicate\nEnglish update\t0\tTrain\tstation\nJapanese\t@駅\nEnglish\t=1+1\nJapanese\tIncomplete\nEnglish\tPartial".as_bytes();
        let cards = phrase_cards(bytes).unwrap();
        assert_eq!(
            cards,
            "駅\tえき  ·  eki  ·  Train station\n海\tsea\n'@駅\t'=1+1\n"
        );
        assert_eq!(
            phrase_cards("KotoBar transcript\nJapanese\t海\nEnglish\t\"sea\"\n".as_bytes()).unwrap(),
            "海\t\"\"\"sea\"\"\"\n"
        );
        assert!(phrase_cards(b"KotoBar transcript\n").is_err());
        assert!(phrase_cards(b"Invalid\n").is_err());
        let root = std::env::temp_dir().join(format!("kotobar-cards-{}", std::process::id()));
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
            "kotobar-library-{}",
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
            "kotobar-reload-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("a.txt");
        let extra = root.join(BOOKMARKS);
        let make = |word: &str| {
            format!("KotoBar transcript\nSession\tTest\nJapanese\t駅\nEnglish\ttrain\nJapanese\t海\nEnglish\t{word}\n")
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
            "kotobar-position-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let file = root.join("episode.txt");
        let pos = root.join(POSITIONS);
        let data="KotoBar transcript\nSession\tEpisode one\nJapanese\t海に行こう\nEnglish\tBeach\nJapanese\t今日は友達と一緒に電車に乗って海を見に行きました\nEnglish\tTrain ride\n";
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
        if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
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
        let reader = Reader::open(&test_asset_dir()).unwrap();
        let root = std::env::temp_dir().join(format!(
            "kotobar-marks-{}",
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
            "kotobar-merge-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let data="KotoBar transcript\nSession\tTest\nJapanese\t海\nEnglish\tsea\nJapanese\t電車\nEnglish\ttrain\n";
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
            if let Ok(p) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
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

#[test]
fn audio_cards_keep_text_and_attach_matching_wave() {
    let input=b"KotoBar transcript\nSession\tTest\nJapanese\tA\nEnglish\tFirst\nJapanese\tB\nEnglish\tSecond\n";
    let cards=cards_with_audio(input,&mut |jp| Ok((jp=="A").then(||"sample.wav".into()))).unwrap();
    assert_eq!(cards,"A\tFirst [sound:sample.wav]\nB\tSecond\n");
}
