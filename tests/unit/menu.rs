    use super::*;
    #[test]
    fn navigation_and_render() {
        unsafe {
            crate::paint::init();
            let mut m = Menu::new().unwrap();
            m.shortcut = Some("Ctrl+Alt+K".into());
            m.english = true;
            m.history = vec![(3, "今日はいい天気ですね。".into())];
            m.timing = "Caption processing · 23 ms median · 12 updates".into();
            m.rebuild();
            assert_eq!(m.hit(50, 75), Some(0));
            m.move_selection(true);
            assert_eq!(m.hovered, Some(0));
            m.move_selection(false);
            assert_eq!(m.hovered, Some(m.items.len() - 1));
            assert!(m.items.iter().any(|r| r.id == 203));
            if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                m.draw()
                    .export(std::path::Path::new(&path).join("menu.raw"))
                    .unwrap();
            }
            assert_eq!(m.hit(55, 410), None);
            assert_eq!(m.hit(55, 448), None);
            m.can_copy = true;
            m.reviewing = true;
            m.rebuild();
            for (y, id) in [
                (84, 1),
                (124, 8),
                (164, 204),
                (242, 202),
                (280, 203),
                (318, 200),
                (356, 201),
                (410, 2),
                (448, 3),
                (486, 6),
                (524, RECENT),
            ] {
                let index = m.hit(60, y).unwrap();
                assert_eq!(m.items[index].id, id);
            }
            m.recent = true;
            m.rebuild();
            assert_eq!(m.items[1].id, 13);
            assert_eq!(m.hit(45, 99), Some(1));
        }
    }

    #[test]
    fn narrow_and_negative_positioning() {
        assert_eq!(menu_width(1280), W);
        assert_eq!(menu_width(624), W);
        assert_eq!(menu_width(480), W);
        assert_eq!(menu_width(380), 380);
        assert_eq!(menu_width(320), 320);

        let desktop = RECT { left: 0, top: 0, right: 1280, bottom: 720 };
        let wide_top = RECT { left: 328, top: 24, right: 952, bottom: 78 };
        assert_eq!(menu_position(wide_top, desktop, W, H), (952 - W, 78 + 6));
        let wide_bot = RECT { left: 328, top: 642, right: 952, bottom: 696 };
        assert_eq!(menu_position(wide_bot, desktop, W, H), (952 - W, 642 - H - 6));

        let narrow = RECT { left: 0, top: 0, right: 380, bottom: 800 };
        let mw = menu_width(380);
        let n_top = RECT { left: 0, top: 24, right: 380, bottom: 120 };
        assert_eq!(menu_position(n_top, narrow, mw, H), (0, 126));
        let n_bot = RECT { left: 0, top: 704, right: 380, bottom: 800 };
        assert_eq!(menu_position(n_bot, narrow, mw, H), (0, 704 - H - 6));
        let n_mid = RECT { left: 0, top: 352, right: 380, bottom: 448 };
        let (mx, my) = menu_position(n_mid, narrow, mw, H);
        assert_eq!(mx, 0);
        assert!(my >= narrow.top && my + H <= narrow.bottom);

        let neg_narrow = RECT { left: -380, top: -800, right: 0, bottom: 0 };
        let nn_top = RECT { left: -380, top: -776, right: 0, bottom: -680 };
        assert_eq!(menu_position(nn_top, neg_narrow, mw, H), (-380, -674));

        unsafe {
            crate::paint::init();
            let mut m = Menu::new().unwrap();
            m.w = mw;
            m.shortcut = Some("Ctrl+Alt+K".into());
            m.english = true;
            m.timing = "Caption processing · 23 ms median · 12 updates".into();
            m.rebuild();
            assert_eq!(m.hit(365, 75), Some(0));
            assert_eq!(m.hit(366, 75), None);
            if let Ok(path) = std::env::var("KOTOBAR_STUDY_PREVIEW") {
                let c = m.draw();
                assert_eq!(c.height(), H);
                c.export(std::path::Path::new(&path).join("menu-narrow-380.raw"))
                    .unwrap();
            }
        }
    }
