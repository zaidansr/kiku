    use super::*;
    fn test_asset_dir() -> std::path::PathBuf {
        std::env::var_os("KOTOBAR_TEST_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app"))
    }
    #[test]
    fn home_count_tracks_distinct_words_before_card_limit() {
        let reader = Reader::open(&test_asset_dir()).unwrap();
        let mut rows:Vec<Row>="駅 電車 海 空 水 山 川 猫 犬 明日 時間 日本語 音楽 映画 仕事 朝 昼 夜 食事 学校 先生 学生 家族 友達".split_whitespace().map(|jp|(jp.into(),String::new())).collect();
        let mut plan = crate::schedule::Schedule::default();
        assert_eq!(bookmark_count(&reader, &[], &plan), None);
        let original = bookmark_count(&reader, &rows, &plan).unwrap();
        assert!(original > 15);
        rows.push(rows[0].clone());
        assert_eq!(bookmark_count(&reader, &rows, &plan), Some(original));
        let station = reader.words("駅");
        plan.rate(&station[0], true, crate::schedule::now());
        assert_eq!(bookmark_count(&reader, &rows, &plan), Some(original - 1));
        assert_eq!(bookmark_count(&reader, &rows[..1], &plan), Some(0));
    }
    #[test]
    #[ignore = "Measures first Home render and engine initialization locally without audio capture"]
    fn startup_probe() {
        use crate::live::{Event, Live};
        use std::time::{Duration, Instant};
        #[repr(C)]
        #[derive(Default)]
        struct Counters {
            size: u32,
            faults: u32,
            peak_ws: usize,
            ws: usize,
            other: [usize; 6],
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32GetProcessMemoryInfo(h: isize, info: *mut Counters, size: u32) -> i32;
        }
        fn mib() -> usize {
            let mut c = Counters::default();
            let size = std::mem::size_of::<Counters>() as u32;
            assert_ne!(
                unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, size) },
                0
            );
            c.ws / (1024 * 1024)
        }
        let dir = test_asset_dir();
        let profile = std::env::temp_dir().join(format!("kotobar-probe-{}", std::process::id()));
        std::fs::create_dir(&profile).unwrap();
        std::env::set_var("LOCALAPPDATA", &profile);
        let started = Instant::now();
        unsafe {
            paint::init();
        }
        let reader = Reader::open(&dir).unwrap();
        let idle = Live::idle();
        let mut study = unsafe { Study::new().unwrap() };
        study.home_view = true;
        study.ready_bookmarks = None;
        let _frame = unsafe { study.draw() };
        let home = started.elapsed();
        assert_eq!(idle.id(), 0);
        std::thread::sleep(Duration::from_millis(350));
        let study_ws = mib();
        assert!(idle.events.try_recv().is_err());
        let launch = Instant::now();
        let engine = Live::new(dir.clone());
        unsafe {
            paint::LiveCaption::warm(&reader);
        }
        match engine.events.recv_timeout(Duration::from_secs(45)).unwrap() {
            Event::Ready => {}
            Event::Error(_, err) => panic!("{err}"),
            _ => panic!("Unexpected startup event"),
        }
        let ready = launch.elapsed();
        assert_eq!(engine.id(), 0);
        std::thread::sleep(Duration::from_millis(350));
        println!(
            "KOTOBAR_PROBE home={home:?} study_ws={study_ws}MiB ready={ready:?} engine_ws={}MiB",
            mib()
        );
        drop(engine);
        std::fs::remove_dir(&profile).unwrap();
    }
    #[test]
    fn home_focus_cycle() {
        use HomeControl::*;
        for bookmarks in [false, true] {
            let mut current = None;
            for expected in [
                Launch,
                Cards,
                Revision,
                Bookmarks,
                Transcripts,
                Audio,
                Pro,
                Tour,
                Minimize,
                Close,
            ] {
                if expected == Bookmarks && !bookmarks {
                    continue;
                }
                let next = HomeControl::step(current, false, bookmarks);
                assert_eq!(next, expected);
                assert_eq!(
                    HomeControl::step(Some(next), true, bookmarks),
                    current.unwrap_or(Close)
                );
                current = Some(next);
            }
            assert_eq!(HomeControl::step(current, false, bookmarks), Launch);
            assert_eq!(HomeControl::step(None, true, bookmarks), Close);
        }
    }
    #[test]
    fn quiz_shortcuts_keep_context_and_score() {
        let mut b = Book {
            lines: samples(),
            practice: true,
            ..Default::default()
        };
        b.restart(false);
        b.deck.truncate(1);
        let entry = b.deck[0].clone();
        let choices = b.choices.clone();
        let tap = |b: &mut Book, k| {
            let (x, y) = b.quiz_key(k).unwrap();
            b.click(x, y)
        };
        assert!(b.quiz_key(13).is_none());
        for answered in [false, true] {
            if answered {
                let wrong = choices.iter().position(|s| *s != entry.1[3]).unwrap();
                tap(&mut b, 0x31 + wrong);
                assert!(b.quiz_key(0x31).is_none());
            }
            let pick = b.pick;
            tap(&mut b, 0x50);
            assert!(b.quiz_context && !b.practice);
            b.click(460, 430);
            b.click(290, 430);
            assert!(b.practice && !b.quiz_context);
            assert_eq!(b.deck[0], entry);
            assert_eq!(b.choices, choices);
            assert_eq!(b.pick, pick);
            assert_eq!(b.missed.len(), usize::from(answered));
        }
        tap(&mut b, 13);
        tap(&mut b, 0x52);
        assert_eq!(b.deck, vec![entry.clone()]);
        let right = b.choices.iter().position(|s| *s == entry.1[3]).unwrap();
        tap(&mut b, 0x31 + right);
        tap(&mut b, 32);
        assert!(b.quiz_key(0x52).is_none());
        tap(&mut b, 0x4e);
        assert_eq!(b.deck.len(), 15);
    }
    #[test]
    #[ignore = "Synthetic large-session quiz timing"]
    fn quiz_throughput() {
        let mut b = Book {
            lines: samples().into_iter().cycle().take(12000).collect(),
            practice: true,
            ..Default::default()
        };
        let mut build = vec![];
        let mut question = vec![];
        for _ in 0..9 {
            b.pools = Default::default();
            let start = std::time::Instant::now();
            b.restart(false);
            build.push(start.elapsed().as_micros());
            let start = std::time::Instant::now();
            for i in 1..15 {
                b.pos = i;
                b.prepare();
                std::hint::black_box(&b.choices);
                assert_eq!(b.choices.len(), 4);
            }
            question.push(start.elapsed().as_nanos() / 14);
        }
        build.sort_unstable();
        question.sort_unstable();
        println!(
            "QUIZ 12000 phrases first question {}us subsequent {}ns",
            build[4], question[4]
        );
    }
    #[test]
    fn quiz_pool_reuses_unique_answers_across_modes() {
        let mut b = Book {
            lines: samples().into_iter().cycle().take(300).collect(),
            ..Default::default()
        };
        b.restart_cards(false);
        assert!(b.choices.is_empty() && b.pools.iter().all(Vec::is_empty));
        b.missed.push(b.deck[0].clone());
        b.pos = 1;
        b.click(287, 435);
        assert!(b.practice && !b.card_deck && b.missed.is_empty());
        assert_eq!(b.pos, 0);
        for kana in [false, true, false] {
            b.kana = kana;
            b.restart(false);
            let f = b.field();
            let unique: HashSet<_> = b
                .lines
                .iter()
                .flat_map(|(ws, _)| ws)
                .map(|w| w[f].as_str())
                .collect();
            let count = unique.len();
            assert_eq!(b.pools[usize::from(kana)].len(), count);
            for i in 0..b.deck.len() {
                b.pos = i;
                b.prepare();
                assert_eq!(b.choices.iter().collect::<HashSet<_>>().len(), 4);
                assert!(b.choices.contains(&b.deck[i].1[f]));
                assert!(b
                    .choices
                    .iter()
                    .all(|s| b.lines.iter().any(|(ws, _)| ws.iter().any(|w| w[f] == *s))));
            }
        }
        let mut single = Book {
            lines: vec![(vec![samples()[0].0[0].clone(); 6], String::new())],
            practice: true,
            ..Default::default()
        };
        for kana in [false, true] {
            single.kana = kana;
            single.restart(false);
            assert_eq!(single.choices.iter().collect::<HashSet<_>>().len(), 4);
            assert!(single.choices.contains(&single.deck[0].1[single.field()]));
        }
    }
    #[test]
    fn practice_round() {
        let mut b = Book {
            lines: samples(),
            practice: true,
            ..Default::default()
        };
        b.restart(false);
        assert_eq!(b.deck.len(), 15);
        let original = b.deck[0].clone();
        for i in 0..15 {
            let w = &b.deck[i].1;
            assert_eq!(b.choices.iter().collect::<HashSet<_>>().len(), 4);
            let n = b
                .choices
                .iter()
                .position(|s| (s == &w[3]) == (i != 0))
                .unwrap();
            let x = 90 + 268 * (n as i32 % 2);
            let y = 235 + 60 * (n as i32 / 2);
            b.click(x, y);
            assert_eq!(b.pick, Some(n));
            b.answer(n);
            b.click(55, 429);
            assert!(!b.practice);
            assert_eq!(b.page, b.deck[i].0);
            b.click(287, 435);
            b.click(490, 430);
        }
        assert_eq!(b.missed.len(), 1);
        b.click(420, 435);
        assert_eq!(b.deck, vec![original]);
        b.click(435, 75);
        assert!(b.kana);
        assert!(b.deck.iter().all(|(_, w)| w[0] != w[1]));
    }
    #[test]
    fn history_and_render() {
        unsafe {
            paint::init();
            let r = Reader::open(&test_asset_dir()).unwrap();
            let mut study = Study::new().unwrap();
            study.archive = Default::default();
            let long: Row = (
                "今日は友達と一緒に電車に乗って海を見に行きました".into(),
                "Today I took the train with my friends to see the sea.".into(),
            );
            let short: Row = ("駅".into(), "Station".into());
            let rows = vec![long.clone(), short.clone(), long.clone(), long.clone()];
            study.load(&r, &rows, false);
            let n = study.links[0].parts;
            assert!(n >= 3);
            assert_eq!(study.links[n].phrase, 2);
            assert_eq!(study.links[n].source, 2);
            assert_eq!(study.links[n * 2].parts, 1);
            assert_eq!(study.links.last().unwrap().phrase, 4);
            study.book.page = 1;
            if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("multi.raw"))
                    .unwrap();
            }
            for (index, expected) in [(3, 0), (2, n), (0, n * 2)] {
                study.load(&r, &rows, false);
                let first = study
                    .links
                    .iter()
                    .rev()
                    .find(|l| l.source == index)
                    .unwrap()
                    .first;
                let mut remaining = rows.clone();
                remaining.remove(index);
                study.load(&r, &remaining, false);
                study.after_removal(first);
                assert_eq!(study.book.page, expected);
            }
            study.load(&r, &[long.clone(), long], false);
            study.after_removal(n * 2);
            assert_eq!(study.book.page, n);
            study.load(&r, &[], true);
            study.after_removal(0);
            assert_eq!(study.book.page, 0);

            let testfile = std::env::temp_dir().join(format!(
                "kotobar-silent-{}-{}.kotobar",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let testrow = (
                "電車に乗ろう".to_string(),
                "Let's take the train.".to_string(),
            );
            let mut bytes = serde_json::to_vec(&testrow).unwrap();
            bytes.push(10);
            bytes.extend([0u8; 6400]);
            std::fs::write(&testfile, bytes).unwrap();
            study.archive.clips.push((testfile, testrow));
            study.saved(&r);
            assert!(study.library);
            assert_eq!(study.links[0].source, 0);
            assert_eq!(study.book.lines[0].1, "Let's take the train.");
            if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                paint::toolbar("Ready", false, false, 0.)
                    .export(std::path::Path::new(&path).join("newbar.raw"))
                    .unwrap();
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("saved.raw"))
                    .unwrap();
                study.archive.play(0).unwrap();
            }
            study.archive.delete(0).unwrap();
            let bounds = RECT {
                left: -10000,
                top: -10000,
                right: -9000,
                bottom: -9000,
            };
            study.home(bounds, &r);
            assert!(!study.record);
            SendMessageW(study.hwnd, WM_KEYDOWN, 27, 1 << 30);
            assert!(matches!(study.poll(&r, &[]), Action::None));
            SendMessageW(study.hwnd, WM_LBUTTONDOWN, 1, (30 << 16) + 542);
            assert!(matches!(study.poll(&r, &[]), Action::Quit));
            for (name, button) in [
                ("focus-launch", HomeControl::Launch),
                ("focus-tour", HomeControl::Tour),
                ("focus-audio", HomeControl::Audio),
            ] {
                study.home_focus = Some(button);
                if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                    study
                        .draw()
                        .export(std::path::Path::new(&path).join(format!("{name}.raw")))
                        .unwrap();
                }
            }
            HIT.set(Some((406, 35)));
            study.poll(&r, &[]);
            for i in 0..3 {
                assert_eq!(study.tour, Some(i));
                if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                    study
                        .draw()
                        .export(std::path::Path::new(&path).join(format!("tour-{i}.raw")))
                        .unwrap();
                }
                KEY.set(13);
                study.poll(&r, &[]);
            }
            assert_eq!(study.tour, None);
            HIT.set(Some((406, 35)));
            study.poll(&r, &[]);
            KEY.set(39);
            study.poll(&r, &[]);
            KEY.set(37);
            study.poll(&r, &[]);
            assert_eq!(study.tour, Some(0));
            HIT.set(Some((505, 30)));
            study.poll(&r, &[]);
            assert_eq!(study.tour, None);
            HIT.set(Some((499, 424)));
            study.poll(&r, &[]);
            assert!(study.record);
            HIT.set(Some((115, 175)));
            assert!(matches!(study.poll(&r, &[]), Action::Launch));
            assert_eq!(IsWindowVisible(study.hwnd), 0);
            study.home(bounds, &r);
            assert!(!study.record);
            HIT.set(Some((95, 280)));
            study.poll(&r, &[]);
            assert!(study.cards_view);
            study.card_click(&r, 210, 434);
            assert!(study.revealed);
            study.card_click(&r, 77, 434);
            assert_eq!(study.book.missed.len(), 1);
            assert_eq!(study.book.pos, 1);
            let original = study.book.deck.clone();
            let missed = study.book.missed.clone();
            for key in [32, 0x32, 39] {
                KEY.set(key);
                study.poll(&r, &[]);
            }
            assert!(study.book.card_context && !study.cards_view);
            if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("card-context.raw"))
                    .unwrap();
            }
            KEY.set(0x32);
            study.poll(&r, &[]);
            assert!(study.cards_view && study.revealed && !study.book.card_context);
            assert_eq!(study.book.pos, 1);
            assert_eq!(study.book.deck, original);
            assert_eq!(study.book.missed, missed);
            KEY.set(0x32);
            study.poll(&r, &[]);
            assert_eq!(study.book.page, original[1].0);
            HIT.set(Some((306, 30)));
            study.poll(&r, &[]);
            assert_eq!(study.book.deck, original);
            assert_eq!(study.book.missed, missed);
            assert!(study.revealed);
            KEY.set(0x33);
            study.poll(&r, &[]);
            assert_eq!(study.book.pos, 2);
            assert!(!study.revealed);
            study.book.pos = study.book.deck.len();
            KEY.set(0x52);
            study.poll(&r, &[]);
            assert_eq!(study.book.deck, missed);
            assert!(!study.revealed);
            for key in [32, 13, 13] {
                KEY.set(key);
                study.poll(&r, &[]);
            }
            assert_eq!(study.book.deck.len(), 15);
            assert_eq!(study.book.pos, 0);
            study.book.deck.clear();
            study.card_click(&r, 100, 434);
            assert!(study.book.deck.is_empty());
            KEY.set(32);
            study.poll(&r, &[]);
            assert!(!study.book.deck.is_empty());
            for key in [32, 0x32] {
                KEY.set(key);
                study.poll(&r, &[]);
            }
            assert!(study.book.card_context);
            HIT.set(Some((423, 30)));
            study.poll(&r, &[]);
            assert!(study.book.practice && !study.book.card_context && !study.cards_view);
            assert_eq!(study.book.pos, 0);
            study.open_transcript(
                &r,
                &[("海".into(), "sea".into()), ("駅".into(), "station".into())],
                bounds,
                false,
                (0, 0),
            );
            assert!(study.transcript);
            assert_eq!(study.book.lines[0].0[0][0], "海");
            assert_eq!(study.book.lines[1].0[0][0], "駅");
            HIT.set(Some((99, 84)));
            assert!(matches!(study.poll(&r, &[]), Action::Transcripts));
            study.load(
                &r,
                &[("日本語を勉強します".into(), "I study Japanese.".into())],
                false,
            );
            assert!(!study.sample);
            assert!(!study.book.deck.is_empty());
            study.draw().show(study.hwnd, -10000, -10000);
            assert_ne!(IsWindowVisible(study.hwnd), 0);
            SendMessageW(study.hwnd, WM_LBUTTONDOWN, 0, (30 << 16) + 410);
            study.poll(&r, &[]);
            assert!(study.book.practice);
            study.load(&r, &[], true);
            for (i, name) in ["read", "practice", "home", "flashcards"]
                .iter()
                .enumerate()
            {
                study.home_view = i == 2;
                study.cards_view = i == 3;
                study.book.practice = i == 1;
                if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                    study
                        .draw()
                        .export(std::path::Path::new(&path).join(format!("{}.raw", name)))
                        .unwrap()
                }
            }
            study.cards_view = false;
            study.book.practice = true;
            let wrong = study
                .book
                .choices
                .iter()
                .position(|s| *s != study.book.deck[0].1[3])
                .unwrap();
            study.book.answer(wrong);
            if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("quiz-wrong.raw"))
                    .unwrap();
            }
            study.book.practice = false;
            study.cards_view = true;
            study.home_view = true;
            study.ready_bookmarks = Some(12);
            if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("home-ready.raw"))
                    .unwrap();
            }
            study.home_view = false;
            study.load(&r, &[("駅".into(), "station".into())], false);
            study.transcript = true;
            study.bookmarks = true;
            study.revealed = true;
            study.book.schedule = Some(crate::schedule::Schedule::default());
            study.book.restart_cards(false);
            assert_eq!(study.book.due, 1);
            if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                study
                    .draw()
                    .export(std::path::Path::new(&path).join("review-plan.raw"))
                    .unwrap();
            }
        }
    }
    #[test]
    fn movement_only_repaints_on_control_boundaries() {
        HOVER.set((-1, -1));
        REGIONS.with_borrow_mut(|r| r.clear());
        hovering(24., 234., 256., 116.);
        hovering(294., 234., 256., 116.);
        let mut paints = 0;
        for (x, y) in (0..1000)
            .map(|x| (x, 500))
            .chain((24..280).map(|x| (x, 250)))
            .chain((294..550).map(|x| (x, 250)))
            .chain([(570, 260)])
        {
            if move_hover((x, y)) {
                paints += 1;
            }
        }
        assert_eq!(paints, 3);
    }
