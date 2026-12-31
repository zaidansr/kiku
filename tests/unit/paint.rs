use super::*;

fn test_asset_dir() -> std::path::PathBuf {
    std::env::var_os("KOTOBAR_TEST_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app"))
}

fn active_style() -> BarStyle {
    BarStyle {
        live: true,
        hide: false,
        recording: Some(3),
        hover: Control::None,
        focus: Control::None,
        bookmark: Some(false),
    }
}

#[test]
fn player_meter_matches_fresh_frames() {
    unsafe fn pixels(image: &Canvas) -> &[u8] {
        GdipFlush(image.g, 1);
        std::slice::from_raw_parts(image.pixels, (image.w * image.h * 4) as usize)
    }
    unsafe {
        init();
        let mut cached = PlayerBar::default();
        let mut style = active_style();
        for i in 0..48 {
            let state = match i {
                0..=22 => "Listening",
                23..=35 => "Bookmarked",
                36..=39 => "Audio on",
                40..=43 => "Load failed",
                _ => "Ready",
            };
            match i {
                10 => style.hover = Control::Record,
                13 => style.focus = Control::Listen,
                15 => style.bookmark = Some(true),
                18 => style.hide = true,
                20 => style.recording = Some(1050),
                24 => style.focus = Control::Options,
                28 => style.recording = None,
                31 => style.hover = Control::Bookmark,
                34 => style.bookmark = None,
                38 => style.focus = Control::None,
                40 => style.live = false,
                _ => {}
            }
            let level = [0., 1., 0., 0.87, 0.52, 0.15][i % 6];
            let fresh = style.draw(state, level);
            let frame = cached.render(state, style, level);
            if let Some(n) = pixels(frame)
                .iter()
                .zip(pixels(&fresh))
                .position(|(a, b)| a != b)
            {
                panic!(
                    "Mismatch frame {i}, x={} y={}",
                    n / 4 % WIDTH as usize,
                    n / 4 / WIDTH as usize
                );
            }
        }
    }
}

#[test]
#[ignore = "Compares live meter painting costs"]
fn player_meter_throughput() {
    unsafe {
        init();
        let style = active_style();
        let mut cached = PlayerBar::default();
        let mut timings = [Vec::new(), Vec::new()];
        for i in 0..510 {
            let level = (i * 37 % 101) as f32 / 100.;
            for mode in [i % 2, 1 - i % 2] {
                let start = std::time::Instant::now();
                if mode == 0 {
                    let frame = style.draw("Listening", level);
                    GdipFlush(frame.g, 1);
                } else {
                    let frame = cached.render("Listening", style, level);
                    GdipFlush(frame.g, 1);
                }
                if i >= 10 {
                    timings[mode].push(start.elapsed().as_nanos());
                }
            }
        }
        for (name, values) in ["fresh", "cached"].into_iter().zip(&mut timings) {
            values.sort_unstable();
            println!(
                "METER {name} median {} ns p95 {} ns",
                values[250], values[474]
            );
        }
    }
}

#[test]
fn toolbar_controls() {
    use Control::{Listen, Options, Record};
    assert_eq!(control(185), Listen);
    assert_eq!(control(279), Record);
    assert_eq!(control(475), Options);
    assert_eq!(control(513), Control::Bookmark);
    assert_eq!(control(560), Control::Home);
    if let std::result::Result::Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
        unsafe {
            init();
            let dir = std::path::Path::new(&path);
            for (name, state, live, hide, level, count, focus, bookmark) in [
                ("idle", "Ready", false, false, 0., None, Control::None, None),
                ("loading", "Warming up…", false, false, 0., None, Control::None, None),
                ("listening", "Listening", true, false, 0.55, None, Control::None, Some(false)),
                ("live", "Listening", true, false, 0.5, Some(13), Control::None, Some(true)),
                ("failed", "Load failed", false, false, 0., None, Control::None, None),
                ("hidden", "Listening", true, true, 0.35, None, Control::None, Some(false)),
                ("review", "Review", false, false, 0., None, Control::None, Some(true)),
                ("focus-listen", "Ready", false, false, 0., None, Control::Listen, None),
                ("focus-record", "Listening", true, false, 0.4, Some(4), Control::Record, Some(false)),
                ("focus-options", "Listening", true, false, 0.4, None, Control::Options, Some(false)),
                ("focus-home", "Ready", false, false, 0., None, Control::Home, None),
            ] {
                player_bar_with_focus(state, live, hide, level, count, Control::None, focus, bookmark)
                    .export(dir.join(format!("bar-{name}.raw")))
                    .unwrap();
            }
        }
    }
}

#[test]
fn toolbar_states_and_focus_are_visually_distinct() {
    unsafe fn raw(c: &Canvas) -> Vec<u8> {
        GdipFlush(c.g, 1);
        std::slice::from_raw_parts(c.pixels, (c.w * c.h * 4) as usize).to_vec()
    }
    unsafe {
        init();
        let idle = raw(&player_bar_with_focus("Ready", false, false, 0., None, Control::None, Control::None, None));
        let loading = raw(&player_bar_with_focus("Warming up…", false, false, 0., None, Control::None, Control::None, None));
        let live = raw(&player_bar_with_focus("Listening", true, false, 0.4, None, Control::None, Control::None, Some(false)));
        let failed = raw(&player_bar_with_focus("Load failed", false, false, 0., None, Control::None, Control::None, None));
        let hidden = raw(&player_bar_with_focus("Listening", true, true, 0.4, None, Control::None, Control::None, Some(false)));
        let focused_listen = raw(&player_bar_with_focus("Ready", false, false, 0., None, Control::None, Control::Listen, None));
        let focused_options = raw(&player_bar_with_focus("Ready", false, false, 0., None, Control::None, Control::Options, None));
        assert_ne!(idle, loading);
        assert_ne!(idle, live);
        assert_ne!(idle, failed);
        assert_ne!(live, failed);
        assert_ne!(loading, failed);
        assert_ne!(live, hidden);
        assert_ne!(idle, focused_listen);
        assert_ne!(focused_listen, focused_options);
    }
}

#[test]
fn glyph_cache_evicts_oldest_without_clearing_hot_entries() {
    unsafe {
        init();
        PATHS.with_borrow_mut(|cache| cache.clear());
        for i in 0..600 {
            let label = format!("word-{i}");
            assert!(measure_text(&label, 18., false, false) > 0.);
        }
        PATHS.with_borrow(|cache| {
            assert!(cache.count <= 512 && cache.count >= 200);
            let bucket = cache.buckets.get(&(18.0f32.to_bits(), false, false)).unwrap();
            assert!(bucket.contains_key("word-599"));
            assert!(!bucket.contains_key("word-0"));
        });
    }
}

#[cfg(test)]
#[test]
fn sidebar_has_transparent_space_between_words() {
    unsafe {
        init();
        let reader = crate::reading::Reader::open(&test_asset_dir()).unwrap();
        let mut sidebar = Sidebar::default();
        let rows = vec![("猫".into(), String::new())];
        let c = sidebar.render(&reader, &rows, 480, 400, 23.);
        GdipFlush(c.g, 1);
        let mut pixel = 0;
        let mut ink = false;
        for y in 0..135 {
            assert_eq!(GdipBitmapGetPixel(c.b, 110, y, &mut pixel), 0);
            assert_eq!(pixel >> 24, 0);
            for x in 215..265 {
                assert_eq!(GdipBitmapGetPixel(c.b, x, y, &mut pixel), 0);
                ink |= pixel >> 24 > 200;
            }
        }
        assert!(ink);
        let pair = vec![
            ("犬".to_owned(), String::new()),
            ("猫".to_owned(), String::new()),
        ];
        for (height, expected) in [(200, false), (350, true)] {
            let stacked = sidebar.render(&reader, &pair, 480, height, 23.);
            GdipFlush(stacked.g, 1);
            let mut older = false;
            for y in 150..height {
                for x in 210..270 {
                    assert_eq!(GdipBitmapGetPixel(stacked.b, x, y, &mut pixel), 0);
                    older |= pixel >> 24 > 200;
                }
            }
            assert_eq!(older, expected);
        }
        let mut live = LiveCaption::default();
        let phrases = [
            "今日はとてもいい天気ですね",
            "明日は学校へ行きます",
            "あんたたち何してるの？",
            "本当に毒殺騒ぎの黒幕は誰なんだろう",
            "日本語の勉強が好きです",
        ];
        let mut drafts = Vec::new();
        for line in phrases {
            for end in (2..line.chars().count()).step_by(2) {
                drafts.push(line.chars().take(end).collect::<String>());
            }
            drafts.push(line.to_owned());
        }
        let mut times = Vec::new();
        for line in drafts.iter().cycle().take(drafts.len() * 4) {
            let start = std::time::Instant::now();
            let (frame, _) = live.render(&reader, line, "", WIDTH, 23.);
            GdipFlush(frame.g, 1);
            times.push(start.elapsed().as_micros());
        }
        times.sort_unstable();
        println!(
            "growing drafts n={} mean={} median={} p95={} us",
            times.len(),
            times.iter().sum::<u128>() / times.len() as u128,
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
        let jp = "あんたたち何してるの？";
        let (base, h) = live.render(&reader, jp, "", 760, 23.);
        let snapshot = |image: &Canvas| {
            GdipFlush(image.g, 1);
            let mut data = Vec::new();
            for y in 0..image.h {
                for x in 0..image.w {
                    let mut pixel = 0;
                    assert_eq!(GdipBitmapGetPixel(image.b, x, y, &mut pixel), 0);
                    data.push(pixel);
                }
            }
            data
        };
        let pixels = snapshot(base);
        for (width, size) in [(476, 23.), (476, 29.), (380, 17.)] {
            let words = reader.words("あんたたち何してるの？");
            UNCACHED.set(true);
            let expected = snapshot(&captions(&words, "What are you doing?", width, size).0);
            UNCACHED.set(false);
            let mut frame = LiveCaption::default();
            let row = (jp.to_owned(), "What are you doing?".to_owned());
            let (view, _) = frame.render(&reader, jp, &row.1, width, size);
            assert!(expected == snapshot(view));
            sidebar.archive(&mut frame, Some(&row), "次");
            assert!(frame.base.is_none());
            assert!(expected == snapshot(&sidebar.cards[0].1));
        }
        let (translated, th) = live.render(&reader, jp, "What are you doing?", 760, 23.);
        let after = snapshot(translated);
        assert!(th > h && after[pixels.len()..].iter().any(|p| *p != 0));
        assert!(
            pixels.iter().zip(&after).all(|(a, b)| a == b),
            "Japanese pixels shifted"
        );
        let (changed, _) = live.render(&reader, "猫", "", 760, 23.);
        assert_ne!(snapshot(changed), pixels);
        for rebuild in [true, false] {
            let mut elapsed = std::time::Duration::ZERO;
            for i in 0..30 {
                live.render(&reader, jp, "", 760, 23.);
                let en = format!("What are you doing? {i}");
                let start = std::time::Instant::now();
                if rebuild {
                    live = LiveCaption::default();
                }
                let (image, _) = live.render(&reader, jp, &en, 760, 23.);
                GdipFlush(image.g, 1);
                elapsed += start.elapsed();
            }
            println!("live English rebuild={rebuild} mean {:?}", elapsed / 30);
        }
        let sample = reader.words("本当に毒殺騒ぎの黒幕は");
        println!("{sample:?}");
        assert!(sample.iter().any(|w| w[0] == "毒殺" && w[3] == "poisoning"));
        assert!(sample.iter().any(|w| w[3] == "mastermind"));
        let mut rows = vec![];
        for s in [
            "あんたたち何してるの？",
            "今日はいい天気ですね",
            "本当に毒殺騒ぎの黒幕は",
            "もう一度言ってください",
            "こんにちは",
        ] {
            rows.push((s.to_owned(), String::new()));
        }
        for reset in [true, false] {
            let start = std::time::Instant::now();
            for i in 0..20 {
                if reset {
                    sidebar.cards.clear()
                }
                rows.last_mut().unwrap().0 = format!("今は{}時です", i);
                let c = sidebar.render(&reader, &rows, 480, 1000, 23.);
                GdipFlush(c.g, 1);
            }
            println!("reset={reset} mean {:?}", start.elapsed() / 20);
        }
    }
}
#[test]
#[ignore = "Measures GDI+ translation rendering with fresh glyphs"]
fn wrap_throughput() {
    unsafe {
        init();
        let base = Canvas::new(480, 140);
        let short = "What are you doing?";
        let long="I didn't realize how late it was until I saw the last train disappear down the track. If we walk back through the park, we'll reach the old station before the next bus arrives, and we can still meet the others for dinner.";
        for text in [short, long] {
            let mut samples = vec![];
            for _ in 0..12 {
                PATHS.with_borrow_mut(|cache| cache.clear());
                let t = std::time::Instant::now();
                let image = with_english(&base, text, 32., 18.);
                GdipFlush(image.g, 1);
                samples.push(t.elapsed().as_micros());
            }
            samples.sort_unstable();
            println!(
                "WRAP chars={} median={}us p95={}us",
                text.chars().count(),
                samples[6],
                samples[11]
            );
        }
    }
}
#[test]
fn wrapping_respects_words_and_utf8_boundaries() {
    let split = |s: &str| {
        wrap_lines(s, 3, |part| part.chars().count() <= 5)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(split("  now   and then "), ["now", "and", "then"]);
    assert_eq!(split("a\nline"), ["a", "line"]);
    assert_eq!(split("明日東京へ行こう"), ["明日東京へ", "行こう"]);
    assert_eq!(split("ééééé👏👏👏"), ["ééééé", "👏👏👏"]);
    assert!(split(" \t ").is_empty());
    assert_eq!(wrap_lines("日本語", 0, |_| false), ["日", "本", "語"]);
    let long = "A typical sentence about a train. ".repeat(100);
    let mut work = 0;
    let rows = wrap_lines(&long, 15, |part| {
        work += part.len();
        part.len() <= 26
    });
    assert!(rows.iter().all(|line| !line.is_empty() && line.len() <= 26));
    assert_eq!(rows.join(" "), long.trim());
    assert!(work < long.len() * 20, "unbounded shaping: {work}");
}
#[test]
fn long_fields_stay_inside_paper_and_overlay() {
    unsafe {
        init();
        let word = [
            "駅".to_string(),
            "えき".to_string(),
            "eki".to_string(),
            "W".repeat(65),
        ];
        for paper in [true, false] {
            for width in [198, 480] {
                let (base, step, font) = readings(std::slice::from_ref(&word), usize::MAX, width, 23., paper);
                let text = format!("{}  —  {}  now.", "W".repeat(63), "長い文章です".repeat(5));
                let lines = wrap_lines(&text, 20, |part| {
                    base.text(part, 0., 0., font, 0, true, true) <= width as f32 - 20.
                });
                assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""));
                assert!(lines.len() > 1);
                for line in &lines {
                    assert!(base.text(line, 0., 0., font, 0, true, true) <= width as f32 - 20.)
                }
                let rendered = with_english(&base, &text, step, font);
                GdipFlush(rendered.g, 1);
                let pixels =
                    std::slice::from_raw_parts(rendered.pixels, (width * rendered.h * 4) as usize);
                let stride = width as usize * 4;
                for row in pixels.chunks_exact(stride) {
                    assert_eq!(row[3], 0);
                    assert_eq!(row[stride - 1], 0);
                }
                for (top, n) in [(0, 4), (base.h, lines.len())] {
                    for i in 0..n {
                        let a = top as usize + (i as f32 * step) as usize;
                        let b = a + step.floor() as usize;
                        assert!(
                            pixels[a * stride..b * stride]
                                .chunks_exact(4)
                                .any(|p| p[3] > 0),
                            "missing ink in row {i}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn live_caption_english_reserve_and_wrapping_preview() {
    unsafe {
        init();
        let reader = crate::reading::Reader::open(&test_asset_dir()).unwrap();
        let jp = "あんたたち何してるの？";
        let en = "What are you guys doing?";
        let mut live = LiveCaption::default();
        let (_, base_h) = live.render(&reader, jp, "", WIDTH, 23.);
        let reserve = live.english_reserve();
        assert!(reserve > 0);
        let (_, en_h) = live.render(&reader, jp, en, WIDTH, 23.);
        assert_eq!(en_h, base_h + reserve);

        // Verify extreme sizes and narrow widths keep horizontal edge columns clean.
        let long_jp = "本当に毒殺騒ぎの黒幕は誰なんだろう、駅前の古い喫茶店で長い話を聞いていたのにまだ分からない。";
        let long_en = "I still wonder who was truly behind the poisoning commotion even after listening to a long story at the old coffee shop in front of the station.";
        for (width, size) in [(380, 16.), (380, 23.), (624, 16.), (624, 23.), (624, 40.), (624, 56.)] {
            let mut cap = LiveCaption::default();
            let (img, h) = cap.render(&reader, long_jp, long_en, width, size);
            GdipFlush(img.g, 1);
            let pixels = std::slice::from_raw_parts(img.pixels, (width * h * 4) as usize);
            let stride = width as usize * 4;
            for row in pixels.chunks_exact(stride) {
                assert_eq!(row[3], 0, "left edge clipped for width={width} size={size}");
                assert_eq!(row[stride - 1], 0, "right edge clipped for width={width} size={size}");
            }
        }

        if let std::result::Result::Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
            let dir = std::path::Path::new(&path);
            let mut meta = serde_json::Map::new();
            let mut save = |name: &str, c: &Canvas, alpha: u8| {
                c.export(dir.join(format!("{name}.raw"))).unwrap();
                meta.insert(
                    name.to_owned(),
                    serde_json::json!({ "w": c.w, "h": c.h, "kind": "caption", "alpha": alpha }),
                );
            };
            let mut cap = LiveCaption::default();
            let (draft_img, _) = cap.render(&reader, "あんたたち何", "", WIDTH, 23.);
            save("cap-draft", draft_img, 218);
            let (final_img, _) = cap.render(&reader, jp, "", WIDTH, 23.);
            save("cap-final", final_img, 255);
            let (en_img, _) = cap.render(&reader, jp, en, WIDTH, 23.);
            save("cap-final-en", en_img, 255);
            let (small_img, _) = cap.render(&reader, jp, en, WIDTH, 16.);
            save("cap-small", small_img, 255);
            let (large_img, _) = cap.render(&reader, jp, en, WIDTH, 40.);
            save("cap-large", large_img, 255);
            let (long_wide, _) = cap.render(&reader, long_jp, long_en, WIDTH, 23.);
            save("cap-long-wide", long_wide, 255);
            let (long_narrow, _) = cap.render(&reader, long_jp, long_en, 380, 23.);
            save("cap-long-narrow", long_narrow, 255);
            let mut sb = Sidebar::default();
            let hist_rows = vec![
                ("あんたたち何してるの？".to_owned(), "What are you guys doing?".to_owned()),
                ("今日はとてもいい天気ですね。".to_owned(), "It's really nice weather today.".to_owned()),
            ];
            let sb_img = sb.render(&reader, &hist_rows, WIDTH, 440, 23.);
            save("cap-sidebar", &sb_img, 255);
            std::fs::write(
                dir.join("meta.json"),
                serde_json::to_string_pretty(&meta).unwrap(),
            )
            .unwrap();
        }
    }
}

#[test]
fn predicted_words_are_dimmed_and_never_archived() {
    let reader = crate::reading::Reader::open(&test_asset_dir()).unwrap();
    unsafe {
        init();
        let strongest = |image: &Canvas| {
            GdipFlush(image.g, 1);
            let data =
                std::slice::from_raw_parts(image.pixels, (image.w * image.h * 4) as usize);
            data.chunks_exact(4).map(|p| p[0].max(p[1]).max(p[2])).max().unwrap()
        };
        let mut cap = LiveCaption::default();
        let (full, _) = cap.render(&reader, "薬を持ってきてください", "", WIDTH, 23.);
        let (bright, width) = (strongest(full), full.w);
        cap.set_ghost("きてください");
        let (part, _) = cap.render(&reader, "薬を持って", "", WIDTH, 23.);
        assert_eq!(part.w, width);
        if let Some(path) = std::env::var_os("KOTOBAR_STUDY_PREVIEW") {
            part.export(std::path::Path::new(&path).join("ghost.raw")).unwrap();
        }
        let solid = cap.words.as_ref().unwrap();
        assert!(solid.2 > 0 && solid.2 < solid.1.len());

        // A whole upcoming line is dim from start to finish.
        cap.set_ghost("薬を持ってきてください");
        let (next, _) = cap.render(&reader, "", "", WIDTH, 23.);
        assert!(strongest(next) < bright);

        cap.set_ghost("きてください");
        cap.render(&reader, "薬を持って", "", WIDTH, 23.);
        let mut sidebar = Sidebar::default();
        sidebar.archive(&mut cap, Some(&("薬を持って".into(), String::new())), "次");
        assert!(sidebar.cards.is_empty());
    }
}
