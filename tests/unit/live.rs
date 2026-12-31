use super::*;
#[cfg(test)]
mod queue_tests {
    use super::*;
    fn job(id: usize, epoch: usize, n: usize, end: bool) -> Job {
        let now = Instant::now();
        Job {
            id,
            epoch,
            audio: vec![n as f32],
            end,
            due: now,
            queued: now,
            cancel_gen: 0,
        }
    }
    #[test]
    fn drafts_never_displace_confirmations() {
        let mut queue = Pending::default();
        for n in 1..=3 {
            queue.push(7, 1, false, job(7, 1, n, true));
        }
        queue.push(7, 1, false, job(7, 1, 4, false));
        queue.push(7, 1, false, job(7, 1, 5, false));
        queue.push(7, 1, false, job(6, 1, 99, true));
        queue.push(7, 1, false, job(7, 0, 98, true));
        assert_eq!(queue.jobs.len(), 4);
        assert_eq!(queue.jobs.back().unwrap().audio[0], 5.);
        queue.push(7, 1, false, job(7, 1, 6, true));
        assert!(queue.jobs.iter().all(|j| j.end));
        assert_eq!(
            queue.jobs.iter().map(|j| j.audio[0]).collect::<Vec<_>>(),
            [1., 2., 3., 6.]
        );
        assert_eq!(queue.skipped, 0);
        queue.push(8, 2, false, job(8, 2, 7, false));
        queue.push(8, 2, false, job(7, 1, 55, false));
        assert_eq!(queue.jobs.len(), 1);
        assert_eq!(queue.jobs[0].audio[0], 7.);
        queue.push(0, 3, false, job(8, 2, 8, true));
        assert!(queue.jobs.is_empty());
    }
    #[test]
    fn overload_is_bounded_counted_and_reset_on_restart() {
        let mut queue = Pending::default();
        for _ in 0..MAX_FINALS {
            queue.push(1, 1, false, job(1, 1, 42, true));
        }
        for i in 0..500 {
            queue.push(1, 1, false, job(1, 1, i, false));
        }
        assert_eq!(queue.skipped, 0);
        assert_eq!(queue.jobs.len(), MAX_FINALS + 1);
        for i in 0..4 {
            queue.push(1, 1, false, job(1, 1, i, true));
        }
        assert_eq!(queue.skipped, 4);
        assert_eq!(queue.jobs.len(), MAX_FINALS);
        assert_eq!(
            queue.jobs.iter().filter(|j| j.audio[0] == 42.).count(),
            MAX_FINALS - 4
        );
        queue.push(2, 2, false, job(2, 2, 1, true));
        assert_eq!(queue.skipped, 0);
        assert_eq!(queue.jobs.len(), 1);
    }
    #[test]
    fn confirmed_only_skips_drafts_and_prioritizes_translation_finals() {
        let mut queue = Pending::default();
        queue.push(1, 1, true, job(1, 1, 1, false));
        assert!(queue.jobs.is_empty());
        queue.push(1, 1, true, job(1, 1, 2, true));
        assert_eq!(queue.jobs.len(), 1);
        let tq = TranslateQueue::default();
        let now = Instant::now();
        let tjob = |id, epoch, line: &str, end| TranslationJob {
            id,
            epoch,
            line: line.into(),
            end,
            speculative: false,
            due: now,
        };
        tq.push(tjob(1, 1, "draft1", false), false);
        tq.push(tjob(1, 1, "draft2", false), false);
        tq.push(tjob(1, 1, "final1", true), false);
        tq.push(tjob(1, 1, "draft3", false), false);
        let first = tq.pop().unwrap();
        assert!(first.end && first.line == "final1");
        tq.push(tjob(1, 1, "draft4", false), false);
        let second = tq.pop().unwrap();
        assert!(!second.end && second.line == "draft4");
        let mut pacer = DraftPacer::default();
        pacer.record(Duration::from_millis(800));
        assert!(pacer.allow_ordinary(16 * 320, now));
        assert!(!pacer.allow_ordinary(20 * 320, now + Duration::from_millis(200)));
        assert!(!pacer.allow_ordinary(185 * 320, now + Duration::from_secs(5)));
        assert!(pacer.allow_ordinary(40 * 320, now + Duration::from_millis(1200)));
    }
    #[test]
    fn translation_queue_bounds_overload_isolates_sessions_and_respects_confirmed_only() {
        let tq = TranslateQueue::default();
        let base = Instant::now();
        for i in 0..30 {
            tq.push(
                TranslationJob {
                    id: 1,
                    epoch: 1,
                    line: format!("line-{i}"),
                    end: true,
                    speculative: false,
                    due: base + Duration::from_millis(i as u64),
                },
                false,
            );
        }
        // Preview must not displace or enqueue behind finals.
        tq.push(
            TranslationJob {
                id: 1,
                epoch: 1,
                line: "preview-ignored".into(),
                end: false,
                speculative: false,
                due: base,
            },
            false,
        );
        // Switching session drops all stale finals so the new session's preview is accepted.
        tq.push(
            TranslationJob {
                id: 2,
                epoch: 2,
                line: "session2-preview".into(),
                end: false,
                speculative: false,
                due: base,
            },
            false,
        );
        let job = tq.pop().unwrap();
        assert_eq!((job.id, job.epoch, job.end, job.line.as_str()), (2, 2, false, "session2-preview"));

        // Confirmed-only rejects preview pushes and keeps bounded newest finals.
        tq.push(
            TranslationJob {
                id: 2,
                epoch: 2,
                line: "blocked-preview".into(),
                end: false,
                speculative: false,
                due: base,
            },
            true,
        );
        for i in 0..(MAX_TRANSLATE_FINALS + 6) {
            tq.push(
                TranslationJob {
                    id: 2,
                    epoch: 2,
                    line: format!("f{i}"),
                    end: true,
                    speculative: false,
                    due: base + Duration::from_millis(i as u64),
                },
                true,
            );
        }
        tq.close();
        let mut lines = Vec::new();
        while let Some(item) = tq.pop() {
            assert!(item.end);
            lines.push(item.line);
        }
        assert_eq!(lines.len(), MAX_TRANSLATE_FINALS);
        assert_eq!(lines.first().unwrap(), "f6");
        assert_eq!(lines.last().unwrap(), &format!("f{}", MAX_TRANSLATE_FINALS + 5));
    }
    #[test]
    fn exact_audio_tentative_reuse_and_cache_hygiene() {
        let mut draft = speech::Draft::default();
        let mut tentative_audio = vec![0.25f32; 20 * 320];
        tentative_audio.extend_from_slice(&[0.; 1280]);
        let ordinary_audio = vec![0.25f32; 16 * 320];
        let cancel_gen = AtomicUsize::new(7);
        let mut calls = 0;

        // Tentative decodes with full final limit (60) and remains cancellable.
        let r = draft
            .recognize_with(&tentative_audio, false, Some((&cancel_gen, 7)), |_, limit, abort| {
                calls += 1;
                assert_eq!(limit, 60);
                assert!(abort.is_some());
                Ok(Some("今日はいい天気です".into()))
            })
            .unwrap()
            .unwrap();
        assert!(!r.reused);
        assert_eq!(r.text, "今日はいい天気です");

        // Exact-audio final reuses cached transcript without re-decoding.
        let r = draft
            .recognize_with(&tentative_audio, true, Some((&cancel_gen, 7)), |_, _, _| {
                panic!("exact-audio final should reuse tentative transcript")
            })
            .unwrap()
            .unwrap();
        assert!(r.reused);
        assert_eq!(r.text, "今日はいい天気です");
        assert_eq!(calls, 1);

        // Cache is consumed; empty slice must never spuriously hit stale state.
        let r = draft
            .recognize_with(&[], true, None, |_, limit, abort| {
                calls += 1;
                assert_eq!(limit, 60);
                assert!(abort.is_none());
                Ok(Some(String::new()))
            })
            .unwrap()
            .unwrap();
        assert!(!r.reused);
        assert_eq!(calls, 2);

        // Empty tentative output (e.g. non-speech) is also reused on exact-audio final.
        let r = draft
            .recognize_with(&tentative_audio, false, Some((&cancel_gen, 7)), |_, limit, _| {
                calls += 1;
                assert_eq!(limit, 60);
                Ok(Some(String::new()))
            })
            .unwrap()
            .unwrap();
        assert!(!r.reused);
        let r = draft
            .recognize_with(&tentative_audio, true, None, |_, _, _| {
                panic!("empty exact-audio tentative should also be reused")
            })
            .unwrap()
            .unwrap();
        assert!(r.reused);
        assert!(r.text.is_empty());
        assert_eq!(calls, 3);

        // Ordinary draft uses bounded short token limit, is cancellable, and clears prior cache.
        draft
            .recognize_with(&tentative_audio, false, None, |_, _, _| {
                calls += 1;
                Ok(Some("仮".into()))
            })
            .unwrap();
        let r = draft
            .recognize_with(&ordinary_audio, false, Some((&cancel_gen, 7)), |_, limit, abort| {
                calls += 1;
                assert!(limit < 60);
                assert!(abort.is_some());
                Ok(Some("途中".into()))
            })
            .unwrap()
            .unwrap();
        assert!(!r.reused);
        // Final with previously cached audio must not hit after an ordinary draft ran.
        let r = draft
            .recognize_with(&tentative_audio, true, Some((&cancel_gen, 7)), |_, limit, abort| {
                calls += 1;
                assert_eq!(limit, 60);
                assert!(abort.is_none());
                Ok(Some("確定".into()))
            })
            .unwrap()
            .unwrap();
        assert!(!r.reused);
        assert_eq!(r.text, "確定");
        assert_eq!(calls, 6);
    }
    #[test]
    fn mid_drain_session_switch_and_confirmed_only_reload_per_job() {
        let active = AtomicUsize::new(1);
        let session_epoch = AtomicUsize::new(1);
        let confirmed_only = AtomicBool::new(false);
        let mut pending = Pending::default();

        // Deterministic iterator that simulates activate(2) happening mid-drain
        // between dequeuing an old session-1 draft and a new session-2 final.
        let mut step = 0usize;
        let stream = std::iter::from_fn(|| {
            step += 1;
            match step {
                1 => Some(job(1, 1, 10, false)),
                2 => {
                    session_epoch.store(2, Release);
                    active.store(2, Release);
                    Some(job(2, 2, 20, true))
                }
                3 => Some(job(1, 1, 30, true)),
                _ => None,
            }
        });
        drain_pending(stream, &mut pending, &active, &session_epoch, &confirmed_only);
        assert_eq!(pending.jobs.len(), 1);
        let kept = &pending.jobs[0];
        assert_eq!((kept.id, kept.epoch, kept.end, kept.audio[0]), (2, 2, true, 20.));

        // Also verify confirmed_only transitions mid-drain are observed per job.
        confirmed_only.store(true, Release);
        let mut step2 = 0usize;
        let stream2 = std::iter::from_fn(|| {
            step2 += 1;
            match step2 {
                1 => Some(job(2, 2, 40, false)),
                2 => {
                    confirmed_only.store(false, Release);
                    Some(job(2, 2, 50, false))
                }
                _ => None,
            }
        });
        drain_pending(stream2, &mut pending, &active, &session_epoch, &confirmed_only);
        assert_eq!(pending.jobs.len(), 2);
        assert_eq!(pending.jobs[1].audio[0], 50.);
        assert!(!pending.jobs[1].end);
    }
    #[test]
    fn feed_tracker_links_cancel_gen_before_send_preventing_self_cancel() {
        let active = Arc::new(AtomicUsize::new(1));
        let session_epoch = Arc::new(AtomicUsize::new(1));
        let cancel_draft = Arc::new(AtomicUsize::new(4));
        let cancel_tentative = Arc::new(AtomicUsize::new(10));
        let fast_decode = Arc::new(AtomicBool::new(true));
        let (jobs_tx, jobs_rx) = channel();
        let mut feed = FeedTracker {
            id: 1,
            epoch: 1,
            active,
            session_epoch,
            jobs: jobs_tx,
            cancel_draft: cancel_draft.clone(),
            cancel_tentative: cancel_tentative.clone(),
            fast_decode: fast_decode.clone(),
            last_tentative: None,
            had_tentative: false,
        };
        let now = Instant::now();
        let ordinary = vec![0.25f32; 16 * 320];
        let mut tent1 = vec![0.25f32; 20 * 320];
        tent1.extend_from_slice(&[0.; 1280]);
        let mut tent2 = vec![0.5f32; 22 * 320];
        tent2.extend_from_slice(&[0.; 1280]);
        let mut tent3 = vec![0.75f32; 24 * 320];
        tent3.extend_from_slice(&[0.; 1280]);

        // Ordinary draft binds current cancel_draft generation without bumping it.
        assert!(feed.submit(ordinary, false, now));
        let j_ord = jobs_rx.try_recv().unwrap();
        assert_eq!(j_ord.cancel_gen, 4);
        assert_eq!(cancel_draft.load(Acquire), 4);

        // First tentative cancels any in-flight ordinary draft and binds cancel_tentative
        // without bumping cancel_tentative.
        assert!(feed.submit(tent1, false, now));
        let j_t1 = jobs_rx.try_recv().unwrap();
        assert_eq!(j_t1.cancel_gen, 10);
        assert_eq!(cancel_draft.load(Acquire), 5);
        assert_eq!(cancel_tentative.load(Acquire), 10);
        assert_ne!(j_ord.cancel_gen, cancel_draft.load(Acquire));

        // Superseding tentative increments cancel_draft and cancel_tentative BEFORE sending
        // and carries the new tentative gen, so T1 (10 != 11) is cancelled while T2 (11 == 11)
        // can never cancel itself.
        assert!(feed.submit(tent2.clone(), false, now));
        let j_t2 = jobs_rx.try_recv().unwrap();
        assert_eq!(cancel_draft.load(Acquire), 6);
        assert_eq!(cancel_tentative.load(Acquire), 11);
        assert_eq!(j_t2.cancel_gen, 11);
        assert_ne!(j_t1.cancel_gen, cancel_tentative.load(Acquire));

        // Exact-audio final increments cancel_draft but leaves cancel_tentative untouched for reuse.
        assert!(feed.submit(tent2, true, now));
        let j_f2 = jobs_rx.try_recv().unwrap();
        assert!(j_f2.end);
        assert_eq!(cancel_draft.load(Acquire), 7);
        assert_eq!(cancel_tentative.load(Acquire), 11);
        assert_eq!(j_t2.cancel_gen, cancel_tentative.load(Acquire));

        // Mismatched final increments both cancel_draft and cancel_tentative, cancelling T3.
        assert!(feed.submit(tent3, false, now));
        let j_t3 = jobs_rx.try_recv().unwrap();
        assert_eq!(cancel_draft.load(Acquire), 8);
        assert_eq!(j_t3.cancel_gen, 11);
        let mut mismatched_final = vec![0.9f32; 26 * 320];
        mismatched_final.extend_from_slice(&[0.; 1280]);
        assert!(feed.submit(mismatched_final, true, now));
        let j_f3 = jobs_rx.try_recv().unwrap();
        assert!(j_f3.end);
        assert_eq!(cancel_draft.load(Acquire), 9);
        assert_eq!(cancel_tentative.load(Acquire), 12);
        assert_ne!(j_t3.cancel_gen, cancel_tentative.load(Acquire));

        // On slow backends (fast_decode=false), tentatives do not preempt in-flight
        // ordinary drafts or earlier tentatives, while mismatched finals still cancel both.
        fast_decode.store(false, Release);
        let mut tent4 = vec![0.4f32; 20 * 320];
        tent4.extend_from_slice(&[0.; 1280]);
        let mut tent5 = vec![0.6f32; 22 * 320];
        tent5.extend_from_slice(&[0.; 1280]);
        assert!(feed.submit(tent4, false, now));
        let j_t4 = jobs_rx.try_recv().unwrap();
        assert_eq!(cancel_draft.load(Acquire), 9);
        assert_eq!(cancel_tentative.load(Acquire), 12);
        assert_eq!(j_t4.cancel_gen, 12);
        assert!(feed.submit(tent5, false, now));
        let j_t5 = jobs_rx.try_recv().unwrap();
        assert_eq!(cancel_draft.load(Acquire), 9);
        assert_eq!(cancel_tentative.load(Acquire), 12);
        assert_eq!(j_t5.cancel_gen, 12);
        let mut slow_mismatch = vec![0.8f32; 24 * 320];
        slow_mismatch.extend_from_slice(&[0.; 1280]);
        assert!(feed.submit(slow_mismatch, true, now));
        let j_f4 = jobs_rx.try_recv().unwrap();
        assert!(j_f4.end);
        assert_eq!(cancel_draft.load(Acquire), 10);
        assert_eq!(cancel_tentative.load(Acquire), 13);
    }
    #[test]
    fn monotonic_due_advances_strictly_on_tied_timestamps() {
        let base = Instant::now();
        assert!(
            base + Duration::from_micros(1) > base,
            "1 microsecond must strictly advance Windows Instant"
        );
        let mut last = None;
        let d1 = monotonic_due(&mut last, base);
        let d2 = monotonic_due(&mut last, base);
        let d3 = monotonic_due(&mut last, base);
        assert_eq!(d1, base);
        assert!(d2 > d1);
        assert!(d3 > d2);
        assert!(d2.duration_since(d1) >= Duration::from_micros(1));
        assert!(d3.duration_since(d2) >= Duration::from_micros(1));
        let later = d3 + Duration::from_millis(5);
        assert_eq!(monotonic_due(&mut last, later), later);
    }
    #[test]
    fn voiced_duration_ignores_quiet_lead_in_and_preserves_quiet_or_spiky_speech() {
        // Pure silence has 0 ms voiced duration.
        assert_eq!(voiced_duration_ms(&[0.; 16 * 320]), 0);

        // Room-noise lead-in (13 blocks @ 0.0002) + 3 speech blocks (0.15) = 60 ms voiced.
        let mut lead_in = vec![0.0002f32; 13 * 320];
        lead_in.extend_from_slice(&[0.15; 3 * 320]);
        assert_eq!(voiced_duration_ms(&lead_in), 60);

        // Quiet dialogue (0.00045 / 0.0014 alternating for 13 blocks) keeps all 260 ms.
        let mut quiet = Vec::with_capacity(13 * 320);
        for n in 0..13 {
            let amp = if n % 2 == 0 { 0.0014 } else { 0.00045 };
            quiet.extend_from_slice(&[amp; 320]);
        }
        assert_eq!(voiced_duration_ms(&quiet), 260);

        // Steady background (0.006) + 10 speech blocks (0.08) counts only the 200 ms speech.
        let mut over_bg = vec![0.006f32; 5 * 320];
        over_bg.extend_from_slice(&[0.08; 10 * 320]);
        assert_eq!(voiced_duration_ms(&over_bg), 200);

        // Single-sample impulse spike does not mask steady speech blocks.
        let mut spiky = vec![0.2f32; 20 * 320];
        spiky[0] = 99.;
        assert_eq!(voiced_duration_ms(&spiky), 400);
    }
    #[test]
    fn early_draft_guard_holds_high_risk_short_ordinary_drafts_until_corroborated() {
        let mut guard = EarlyDraftGuard::default();

        // Isolated kana on short voiced audio is held once, then allowed if corroborated
        // or replaced by a normal multi-character Japanese draft.
        assert!(!guard.accept("て", 120, false, false));
        assert!(guard.accept("今日", 140, false, false));
        assert!(!guard.accept("に", 200, false, false));
        assert!(guard.accept("に", 220, false, false));

        // Pure ASCII short draft on Japanese audio is held until corroborated.
        assert!(!guard.accept("and", 160, false, false));
        assert!(guard.accept("あんた", 240, false, false));
        assert!(!guard.accept("OK", 180, false, false));
        assert!(guard.accept("OK", 220, false, false));

        // Implausible character burst per voiced duration is held until corroborated.
        assert!(!guard.accept("アイドル", 120, false, false));
        assert!(guard.accept("あんた", 240, false, false));
        assert!(!guard.accept("おはようございます", 200, false, false));
        assert!(guard.accept("おはようございます", 220, false, false));

        // Valid short Japanese drafts and single kanji pass immediately without delay.
        for (line, ms) in [
            ("私", 220),
            ("今", 220),
            ("今日", 120),
            ("とても", 200),
            ("ありがとう", 240),
            ("ごめんね", 220),
            ("おはようございます", 440),
        ] {
            assert!(
                guard.accept(line, ms, false, false),
                "valid early draft {line} at {ms}ms should not be held"
            );
        }

        // Valid short tentatives and finals (including isolated kana, ASCII, and empty final)
        // are never suppressed and always clear held state.
        assert!(!guard.accept("て", 120, false, false));
        assert!(guard.accept("え", 60, false, true));
        assert!(guard.accept("あ", 40, true, false));
        assert!(guard.accept("OK", 60, true, false));
        assert!(guard.accept("", 0, true, false));
    }
}

#[cfg(test)]
mod simulated_pipeline_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn wait_ready(live: &Live) {
        assert!(matches!(
            live.events.recv_timeout(Duration::from_secs(2)).unwrap(),
            Event::Ready
        ));
    }

    fn ordinary_audio(tag: f32, blocks: usize) -> Vec<f32> {
        let mut x = vec![0.2; blocks * 320];
        x[0] = tag;
        x
    }

    fn tentative_audio(tag: f32, voiced_blocks: usize) -> Vec<f32> {
        let mut x = vec![0.2; voiced_blocks * 320];
        x[0] = tag;
        x.extend_from_slice(&[0.; 1280]);
        x
    }

    fn simulated_sleep(
        total: Duration,
        cancel: Option<(&AtomicUsize, usize)>,
    ) -> bool {
        let start = Instant::now();
        while start.elapsed() < total {
            if cancel.is_some_and(|(gen, expected)| gen.load(Acquire) != expected) {
                return false;
            }
            thread::sleep(Duration::from_millis(2));
        }
        !cancel.is_some_and(|(gen, expected)| gen.load(Acquire) != expected)
    }

    fn recv_caption(live: &Live, timeout: Duration) -> Option<(usize, String, bool, Timing)> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            match live.events.recv_timeout(left) {
                Ok(Event::Caption(id, text, end, _, timing)) => {
                    return Some((id, text, end, timing))
                }
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    }

    #[test]
    fn slow_ordinary_draft_aborts_on_final_and_next_draft_is_not_spuriously_cancelled() {
        let (entered_tx, entered_rx) = channel();
        let aborted = Arc::new(AtomicUsize::new(0));
        let aborted_bg = aborted.clone();
        let live = Live::simulated(
            move |samples, limit, cancel| {
                let tag = samples[0] as usize;
                let _ = entered_tx.send((tag, limit, cancel.is_some()));
                let wait = if tag == 1 {
                    Duration::from_millis(500)
                } else {
                    Duration::from_millis(15)
                };
                if !simulated_sleep(wait, cancel) {
                    aborted_bg.fetch_add(1, Release);
                    return Ok(None);
                }
                Ok(Some(format!("文{tag}です")))
            },
            |_, line| Some(Ok(format!("en:{line}"))),
        );
        wait_ready(&live);
        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        let base = Instant::now();

        // Start a slow ordinary draft, wait until it enters decode, then send a final.
        assert!(feed.submit(ordinary_audio(1., 20), false, base));
        let (tag, limit, cancellable) = entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(tag, 1);
        assert!(limit < 60);
        assert!(cancellable);

        let abort_start = Instant::now();
        assert!(feed.submit(
            tentative_audio(2., 20),
            true,
            base + Duration::from_millis(40),
        ));
        let (id, text, end, timing) = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert!(
            abort_start.elapsed() < Duration::from_millis(250),
            "slow ordinary draft should abort promptly instead of running full 500ms"
        );
        assert_eq!((id, text.as_str(), end), (1, "文2です", true));
        assert!(!timing.audio.is_empty());
        assert_eq!(aborted.load(Acquire), 1);

        // Immediately send the next phrase's ordinary draft: it must not be spuriously aborted
        // by the prior final's cancel_draft increment.
        assert!(feed.submit(
            ordinary_audio(3., 20),
            false,
            base + Duration::from_millis(80),
        ));
        let (id, text, end, timing) = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((id, text.as_str(), end), (1, "文3です", false));
        assert!(timing.audio.is_empty());
        assert_eq!(aborted.load(Acquire), 1);
    }

    #[test]
    fn slow_tentative_reuses_matching_final_and_aborts_on_mismatch_confirmed_only_or_stop() {
        let (entered_tx, entered_rx) = channel();
        let decode_calls = Arc::new(AtomicUsize::new(0));
        let decode_calls_bg = decode_calls.clone();
        let aborted = Arc::new(AtomicUsize::new(0));
        let aborted_bg = aborted.clone();
        let live = Live::simulated(
            move |samples, limit, cancel| {
                let tag = samples[0] as usize;
                decode_calls_bg.fetch_add(1, Release);
                let _ = entered_tx.send((tag, limit, cancel.is_some()));
                let wait = match tag {
                    1 | 6 => Duration::from_millis(120),
                    2 | 4 | 5 | 7 => Duration::from_millis(600),
                    _ => Duration::from_millis(15),
                };
                if !simulated_sleep(wait, cancel) {
                    aborted_bg.fetch_add(1, Release);
                    return Ok(None);
                }
                Ok(Some(format!("行{tag}。")))
            },
            |_, line| Some(Ok(format!("en:{line}"))),
        );
        wait_ready(&live);
        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        let base = Instant::now();

        // 1. Slow tentative followed 20ms later by exact-audio final:
        // tentative must finish and final must reuse it with only 1 decode call.
        let audio1 = tentative_audio(1., 24);
        assert!(feed.submit(audio1.clone(), false, base));
        let (tag, limit, cancellable) = entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!((tag, limit, cancellable), (1, 60, true));
        thread::sleep(Duration::from_millis(20));
        assert!(feed.submit(audio1.clone(), true, base + Duration::from_millis(60)));
        let c1 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        let c2 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c1.1.as_str(), c1.2), ("行1。", false));
        assert_eq!((c2.1.as_str(), c2.2), ("行1。", true));
        assert_eq!(c2.3.audio, audio1);
        assert_eq!(decode_calls.load(Acquire), 1);
        assert_eq!(aborted.load(Acquire), 0);

        // 2. Slow tentative followed by mismatched final (speech resumed):
        // tentative must abort promptly and final must decode with limit=60.
        let audio2 = tentative_audio(2., 24);
        let audio3 = tentative_audio(3., 30);
        assert!(feed.submit(audio2, false, base + Duration::from_millis(100)));
        assert_eq!(entered_rx.recv_timeout(Duration::from_secs(1)).unwrap().0, 2);
        let t0 = Instant::now();
        assert!(feed.submit(audio3.clone(), true, base + Duration::from_millis(140)));
        let c3 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!(
            entered_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            (3, 60, false)
        );
        assert!(t0.elapsed() < Duration::from_millis(250));
        assert_eq!((c3.1.as_str(), c3.2), ("行3。", true));
        assert_eq!(c3.3.audio, audio3);
        assert_eq!(aborted.load(Acquire), 1);

        // 3. Slow tentative aborts promptly on set_confirmed_only(true) with no draft emitted.
        let audio4 = tentative_audio(4., 24);
        assert!(feed.submit(audio4, false, base + Duration::from_millis(200)));
        assert_eq!(entered_rx.recv_timeout(Duration::from_secs(1)).unwrap().0, 4);
        let t1 = Instant::now();
        live.set_confirmed_only(true);
        assert!(recv_caption(&live, Duration::from_millis(150)).is_none());
        assert!(t1.elapsed() < Duration::from_millis(300));
        assert_eq!(aborted.load(Acquire), 2);

        // 4. Slow tentative superseded by a second tentative (after speech resumed) aborts promptly,
        // while the second tentative still reuses its exact-audio final.
        live.set_confirmed_only(false);
        let audio7 = tentative_audio(7., 24);
        let audio6 = tentative_audio(6., 32);
        assert!(feed.submit(audio7, false, base + Duration::from_millis(240)));
        assert_eq!(entered_rx.recv_timeout(Duration::from_secs(1)).unwrap().0, 7);
        let t_sup = Instant::now();
        assert!(feed.submit(audio6.clone(), false, base + Duration::from_millis(250)));
        assert_eq!(
            entered_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            (6, 60, true)
        );
        assert!(t_sup.elapsed() < Duration::from_millis(250));
        let calls_before_final6 = decode_calls.load(Acquire);
        assert!(feed.submit(audio6.clone(), true, base + Duration::from_millis(310)));
        let c6_draft = recv_caption(&live, Duration::from_secs(1)).unwrap();
        let c6_final = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c6_draft.1.as_str(), c6_draft.2), ("行6。", false));
        assert_eq!((c6_final.1.as_str(), c6_final.2), ("行6。", true));
        assert_eq!(c6_final.3.audio, audio6);
        assert_eq!(decode_calls.load(Acquire), calls_before_final6);
        assert_eq!(aborted.load(Acquire), 3);

        // 5. Slow tentative aborts promptly on stop() with no caption emitted.
        let audio5 = tentative_audio(5., 24);
        assert!(feed.submit(audio5, false, base + Duration::from_millis(360)));
        assert_eq!(entered_rx.recv_timeout(Duration::from_secs(1)).unwrap().0, 5);
        live.stop();
        assert!(recv_caption(&live, Duration::from_millis(150)).is_none());
        assert_eq!(aborted.load(Acquire), 4);
    }

    #[test]
    fn slow_cpu_pacing_not_poisoned_by_exact_audio_reuse() {
        let decoded_tags = Arc::new(Mutex::new(Vec::<usize>::new()));
        let decoded_tags_bg = decoded_tags.clone();
        let live = Live::simulated(
            move |samples, _, cancel| {
                let tag = samples[0] as usize;
                // 440ms simulates a slow CPU just above the 400ms pacing threshold.
                // Previously, exact-audio reuse recorded ~0ms and dragged EWMA to 286ms (< 400ms).
                let wait = Duration::from_millis(440);
                if !simulated_sleep(wait, cancel) {
                    return Ok(None);
                }
                decoded_tags_bg.lock().unwrap().push(tag);
                Ok(Some(format!("遅い{tag}。")))
            },
            |_, line| Some(Ok(format!("en:{line}"))),
        );
        wait_ready(&live);
        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        let base = Instant::now();

        // Tentative decodes in 440ms, then matching final reuses it in ~0ms.
        let audio1 = tentative_audio(1., 24);
        assert!(feed.submit(audio1.clone(), false, base));
        let c_draft = recv_caption(&live, Duration::from_secs(2)).unwrap();
        assert!(!c_draft.2);
        assert!(feed.submit(audio1, true, base + Duration::from_millis(60)));
        let c_final = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert!(c_final.2);
        assert_eq!(*decoded_tags.lock().unwrap(), [1]);

        // Immediately after reuse, EWMA must still exceed 400ms and pace ordinary drafts
        // from the slow draft's completion time, while still allowing confirmed finals.
        assert!(feed.submit(
            ordinary_audio(2., 20),
            false,
            base + Duration::from_millis(120),
        ));
        assert!(feed.submit(
            ordinary_audio(3., 185),
            false,
            base + Duration::from_millis(140),
        ));
        assert!(recv_caption(&live, Duration::from_millis(120)).is_none());
        assert_eq!(*decoded_tags.lock().unwrap(), [1]);

        // Confirmed final must still decode immediately despite pacing.
        assert!(feed.submit(
            tentative_audio(4., 24),
            true,
            base + Duration::from_millis(200),
        ));
        let c4 = recv_caption(&live, Duration::from_secs(2)).unwrap();
        assert_eq!((c4.1.as_str(), c4.2), ("遅い4。", true));
        assert_eq!(*decoded_tags.lock().unwrap(), [1, 4]);
    }

    #[test]
    fn session_epoch_isolates_reused_id_and_dead_producers() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_bg = calls.clone();
        let live = Live::simulated(
            move |_, _, _| {
                let n = calls_bg.fetch_add(1, AcqRel) + 1;
                Ok(Some(format!("発話{n}。")))
            },
            |_, line| Some(Ok(format!("en:{line}"))),
        );
        wait_ready(&live);

        // Run 1 with id=1 caches tentative audio.
        let epoch1 = live.activate(1);
        let mut feed1 = live.tracker(1, epoch1);
        let audio = tentative_audio(1., 24);
        let base = Instant::now();
        assert!(feed1.submit(audio.clone(), false, base));
        let c1 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c1.0, c1.1.as_str(), c1.2), (1, "発話1。", false));

        // Stop and start a new run reusing the exact same id=1 (new epoch).
        live.stop();
        let epoch2 = live.activate(1);
        assert_ne!(epoch1, epoch2);
        let mut feed2 = live.tracker(1, epoch2);

        // Old producer from epoch1 is rejected and must not affect epoch2.
        assert!(!feed1.submit(audio.clone(), true, base + Duration::from_millis(40)));

        // Final with identical audio in epoch2 must NOT reuse epoch1's cached tentative.
        let due2 = base + Duration::from_millis(80);
        assert!(feed2.submit(audio.clone(), true, due2));
        let c2 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c2.0, c2.1.as_str(), c2.2), (1, "発話2。", true));
        assert_eq!(c2.3.due, due2);
        assert_eq!(c2.3.audio, audio);
        assert_eq!(calls.load(Acquire), 2);
    }

    #[test]
    fn confirmed_only_and_slow_translation_overload_stay_responsive_across_sessions() {
        let (tr_enter_tx, tr_enter_rx) = channel();
        let live = Live::simulated(
            move |samples, _, _| Ok(Some(format!("文{}です。", samples[0] as usize))),
            move |_, line| {
                let _ = tr_enter_tx.send(line.to_owned());
                thread::sleep(Duration::from_millis(40));
                Some(Ok(format!("EN:{line}")))
            },
        );
        wait_ready(&live);

        // 1. Mid-flight confirmed_only suppresses queued/in-flight previews, keeps finals.
        let epoch1 = live.activate(1);
        let mut feed1 = live.tracker(1, epoch1);
        let base = Instant::now();
        assert!(feed1.submit(ordinary_audio(1., 24), false, base));
        assert_eq!(
            tr_enter_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            "文1です。"
        );
        live.set_confirmed_only(true);
        let due_final = base + Duration::from_millis(60);
        assert!(feed1.submit(tentative_audio(2., 24), true, due_final));

        let mut saw_preview = false;
        let mut saw_final_en = false;
        let deadline = Instant::now() + Duration::from_secs(1);
        while !saw_final_en && Instant::now() < deadline {
            match live.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Preview(..)) => saw_preview = true,
                Ok(Event::English(id, jp, en, due)) if id == 1 && due == due_final => {
                    assert_eq!(jp, "文2です。");
                    assert_eq!(en, "EN:文2です。");
                    saw_final_en = true;
                }
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        assert!(!saw_preview, "preview must be suppressed after set_confirmed_only(true)");
        assert!(saw_final_en, "confirmed final must still translate in confirmed_only mode");

        // 2. Overload session 1 with 30 finals, then switch to session 2:
        // session 1's queued translations must be purged so session 2 translates promptly.
        live.set_confirmed_only(false);
        for i in 10..40 {
            assert!(feed1.submit(
                tentative_audio(i as f32, 24),
                true,
                base + Duration::from_millis(i as u64 * 10),
            ));
        }
        // Let at least one session-1 translation start.
        let _ = tr_enter_rx.recv_timeout(Duration::from_secs(1));

        let epoch2 = live.activate(2);
        let mut feed2 = live.tracker(2, epoch2);
        let due_s2 = base + Duration::from_secs(2);
        let switch_time = Instant::now();
        assert!(feed2.submit(tentative_audio(99., 24), true, due_s2));

        let mut got_s2 = false;
        let mut leaked_s1_after_s2_caption = false;
        let mut saw_s2_caption = false;
        let deadline = Instant::now() + Duration::from_secs(1);
        while !got_s2 && Instant::now() < deadline {
            match live.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::Caption(2, _, true, _, _)) => saw_s2_caption = true,
                Ok(Event::English(1, ..)) if saw_s2_caption => leaked_s1_after_s2_caption = true,
                Ok(Event::English(2, jp, en, due)) if due == due_s2 => {
                    assert_eq!(jp, "文99です。");
                    assert_eq!(en, "EN:文99です。");
                    got_s2 = true;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        assert!(got_s2, "session 2 final must translate promptly after session 1 overload");
        assert!(
            switch_time.elapsed() < Duration::from_millis(400),
            "session 2 should not wait behind 24 stale session 1 translations"
        );
        assert!(!leaked_s1_after_s2_caption);
    }

    #[test]
    fn overload_eviction_notifies_dropped_finals_and_preserves_in_flight_translation() {
        let (in_flight_tx, in_flight_rx) = channel();
        let (release_tx, release_rx) = channel();
        let release_rx = Arc::new(Mutex::new(release_rx));
        let first = Arc::new(AtomicBool::new(true));
        let first_tr = first.clone();
        let live = Live::simulated(
            move |samples, _, _| {
                if samples[0] as usize == 999 {
                    Ok(Some("空行。".into()))
                } else {
                    Ok(Some("はい".into()))
                }
            },
            move |_, line| {
                if line == "空行。" {
                    return Some(Ok(String::new()));
                }
                if first_tr.swap(false, AcqRel) {
                    let _ = in_flight_tx.send(());
                    let _ = release_rx.lock().unwrap().recv();
                }
                Some(Ok("Yes.".into()))
            },
        );
        wait_ready(&live);

        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        let base = Instant::now();
        let total = MAX_TRANSLATE_FINALS + 7; // #0 in-flight + 24 queued + 6 evictions
        let dues: Vec<Instant> = (0..total)
            .map(|i| base + Duration::from_millis(i as u64 + 1))
            .collect();

        let mut dropped = Vec::new();
        let mut english = Vec::new();

        // Submit #0 and wait deterministically until its Caption arrived and it is in-flight.
        assert!(feed.submit(tentative_audio(0., 24), true, dues[0]));
        in_flight_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        loop {
            match live.events.recv_timeout(Duration::from_secs(2)).unwrap() {
                Event::Caption(1, jp, true, None, t) => {
                    assert_eq!(jp, "はい");
                    assert_eq!(t.due, dues[0]);
                    break;
                }
                Event::TranslationDropped(1, due) => dropped.push(due),
                Event::English(1, _, _, due) => english.push(due),
                Event::Skipped(..) => panic!("unexpected recognizer skip"),
                _ => {}
            }
        }

        // Overload TranslateQueue with identical repeated Japanese finals #1..=#30.
        // Wait for each Caption so Pending (MAX_FINALS=12) never drops before TranslateQueue.
        for i in 1..total {
            assert!(feed.submit(tentative_audio(i as f32, 24), true, dues[i]));
            loop {
                match live.events.recv_timeout(Duration::from_secs(2)).unwrap() {
                    Event::Caption(1, jp, true, None, t) => {
                        assert_eq!(jp, "はい");
                        assert_eq!(t.due, dues[i]);
                        break;
                    }
                    Event::TranslationDropped(1, due) => dropped.push(due),
                    Event::English(1, _, _, due) => english.push(due),
                    Event::Skipped(..) => panic!("unexpected recognizer skip"),
                    _ => {}
                }
            }
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while dropped.len() < 6 && Instant::now() < deadline {
            match live.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::TranslationDropped(1, due)) => dropped.push(due),
                Ok(Event::English(1, _, _, due)) => english.push(due),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        // Queued finals #1..=#6 were evicted; in-flight #0 was NOT dropped.
        assert_eq!(dropped, dues[1..=6].to_vec());

        // Release in-flight #0 and verify #0 plus surviving #7..=#30 all deliver English.
        release_tx.send(()).unwrap();
        let expected_en: Vec<Instant> = std::iter::once(dues[0])
            .chain(dues[7..total].iter().copied())
            .collect();
        let deadline = Instant::now() + Duration::from_secs(3);
        while english.len() < expected_en.len() && Instant::now() < deadline {
            match live.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::English(1, jp, en, due)) => {
                    assert_eq!(jp, "はい");
                    assert_eq!(en, "Yes.");
                    english.push(due);
                }
                Ok(Event::TranslationDropped(1, due)) => dropped.push(due),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        assert_eq!(english, expected_en);

        // Empty translator output also notifies TranslationDropped for cleanup.
        let due_empty = base + Duration::from_secs(5);
        assert!(feed.submit(tentative_audio(999., 24), true, due_empty));
        let mut got_empty_drop = false;
        let deadline = Instant::now() + Duration::from_secs(2);
        while !got_empty_drop && Instant::now() < deadline {
            match live.events.recv_timeout(Duration::from_millis(100)) {
                Ok(Event::TranslationDropped(1, due)) if due == due_empty => {
                    got_empty_drop = true;
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        assert!(got_empty_drop);
    }

    #[test]
    fn superseding_tentative_after_idle_never_self_cancels_and_reuses_exact_final() {
        let decode_calls = Arc::new(AtomicUsize::new(0));
        let decode_calls_bg = decode_calls.clone();
        let aborted = Arc::new(AtomicUsize::new(0));
        let aborted_bg = aborted.clone();
        let live = Live::simulated(
            move |samples, _, cancel| {
                let tag = samples[0] as usize;
                decode_calls_bg.fetch_add(1, AcqRel);
                let wait = if tag % 2 == 0 {
                    Duration::from_millis(30)
                } else {
                    Duration::from_millis(5)
                };
                if !simulated_sleep(wait, cancel) {
                    aborted_bg.fetch_add(1, AcqRel);
                    return Ok(None);
                }
                Ok(Some(format!("文{tag}。")))
            },
            |_, line| Some(Ok(format!("en:{line}"))),
        );
        wait_ready(&live);
        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        let base = Instant::now();

        for round in 0..5usize {
            let t1_tag = (round * 2 + 1) as f32;
            let t2_tag = (round * 2 + 2) as f32;
            let t1 = tentative_audio(t1_tag, 20);
            let t2 = tentative_audio(t2_tag, 26);

            // First tentative finishes so worker goes idle while had_tentative remains true.
            assert!(feed.submit(t1, false, base + Duration::from_millis(round as u64 * 100)));
            let c1 = recv_caption(&live, Duration::from_secs(1)).unwrap();
            assert_eq!(
                (c1.1.as_str(), c1.2),
                (format!("文{}。", t1_tag as usize).as_str(), false)
            );

            // Superseding tentative wakes the idle worker: must not self-cancel.
            let calls_before_t2 = decode_calls.load(Acquire);
            assert!(feed.submit(
                t2.clone(),
                false,
                base + Duration::from_millis(round as u64 * 100 + 20),
            ));
            let c2_draft = recv_caption(&live, Duration::from_secs(1)).unwrap();
            assert_eq!(
                (c2_draft.1.as_str(), c2_draft.2),
                (format!("文{}。", t2_tag as usize).as_str(), false)
            );
            assert_eq!(decode_calls.load(Acquire), calls_before_t2 + 1);

            // Matching exact-audio final must reuse T2 without re-decoding.
            assert!(feed.submit(
                t2.clone(),
                true,
                base + Duration::from_millis(round as u64 * 100 + 40),
            ));
            let c2_final = recv_caption(&live, Duration::from_secs(1)).unwrap();
            assert_eq!(
                (c2_final.1.as_str(), c2_final.2),
                (format!("文{}。", t2_tag as usize).as_str(), true)
            );
            assert_eq!(c2_final.3.audio, t2);
            assert_eq!(decode_calls.load(Acquire), calls_before_t2 + 1);
        }
        assert_eq!(aborted.load(Acquire), 0);
    }

    #[test]
    fn subtitles_correct_captions_and_predict_the_rest() {
        let live = Live::simulated(
            |samples, _, _| {
                Ok(Some(
                    match samples[0] as usize {
                        1 => "毒殺騒ぎの黒幕は誰か",
                        2 => "クスリを持って",
                        3 => "クスリを持ってきて下さい",
                        _ => "全然違う話",
                    }
                    .into(),
                ))
            },
            |_, line| Some(Ok(format!("en:{line}"))),
        );
        wait_ready(&live);
        live.set_subtitles(Some(crate::cues::Lookahead::new(crate::cues::parse(
            "00:01.000 --> 00:03.000\n毒殺騒ぎの黒幕は誰だ？\n\n00:05.000 --> 00:07.000\n薬を持ってきてください\n",
        ))));
        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        // Say the first cue at an arbitrary moment; `due` is the end of the clip.
        let origin = Instant::now();
        let at = |ms: u64, blocks: u64| origin + Duration::from_millis(ms + blocks * 20 - 100);
        assert!(feed.submit(ordinary_audio(1., 60), true, at(1000, 60)));
        let first = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((first.1.as_str(), first.2), ("毒殺騒ぎの黒幕は誰か", true));
        assert!(live.synced());

        assert!(feed.submit(ordinary_audio(2., 40), false, at(5000, 40)));
        let draft = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((draft.1.as_str(), draft.2), ("薬を持って", false));
        assert_eq!(draft.3.ghost, "きてください");

        assert!(feed.submit(ordinary_audio(3., 70), true, at(5000, 70)));
        let end = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((end.1.as_str(), end.2), ("薬を持ってきてください", true));
        assert!(end.3.ghost.is_empty());

        // A new session may be a different scene, so it must find its place again.
        live.activate(2);
        assert!(!live.synced());
    }

    #[test]
    fn queued_stale_tentative_cancelled_before_decode_preserves_final_priority() {
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel::<()>();
        let decoded_tags = Arc::new(Mutex::new(Vec::<usize>::new()));
        let decoded_tags_bg = decoded_tags.clone();
        let live = Live::simulated(
            move |samples, _, cancel| {
                let tag = samples[0] as usize;
                decoded_tags_bg.lock().unwrap().push(tag);
                let _ = entered_tx.send(tag);
                if tag == 1 {
                    let _ = release_rx.recv_timeout(Duration::from_secs(2));
                } else if tag == 2 && !simulated_sleep(Duration::from_millis(400), cancel) {
                    return Ok(None);
                }
                Ok(Some(format!("優先{tag}。")))
            },
            |_, line| Some(Ok(format!("en:{line}"))),
        );
        wait_ready(&live);
        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        let base = Instant::now();

        // Hold recognizer inside final F0 (tag 1).
        assert!(feed.submit(tentative_audio(1., 24), true, base));
        assert_eq!(entered_rx.recv_timeout(Duration::from_secs(1)).unwrap(), 1);

        // Queue tentative T1 (tag 2), then simulate a mismatched final bumping cancel_tentative
        // before its own Job reaches the channel.
        assert!(feed.submit(tentative_audio(2., 24), false, base + Duration::from_millis(20)));
        live.cancel_tentative.fetch_add(1, AcqRel);

        // Release F0 and send mismatched final F1 (tag 3) after F0 finishes.
        release_tx.send(()).unwrap();
        let c1 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c1.1.as_str(), c1.2), ("優先1。", true));

        let t0 = Instant::now();
        assert!(feed.submit(tentative_audio(3., 28), true, base + Duration::from_millis(60)));
        let c3 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c3.1.as_str(), c3.2), ("優先3。", true));
        assert!(
            t0.elapsed() < Duration::from_millis(250),
            "stale tentative must be skipped instead of delaying mismatched final"
        );
        assert_eq!(*decoded_tags.lock().unwrap(), [1, 3]);
    }

    #[test]
    fn early_draft_stability_skips_under_voiced_holds_high_risk_and_preserves_finals_and_repeats() {
        let (done_tx, done_rx) = channel();
        let decoded_tags = Arc::new(Mutex::new(Vec::<usize>::new()));
        let decoded_tags_bg = decoded_tags.clone();
        let live = Live::simulated(
            move |samples, _, _| {
                let tag = (samples[0] * 100.).round() as usize;
                decoded_tags_bg.lock().unwrap().push(tag);
                let text = match tag {
                    1 => "アイドル",
                    2 => "て",
                    3 => "今日",
                    4 => "に",
                    5 => "に",
                    6 => "あ",
                    7 => "同じ発話。",
                    8 => "確定のみ。",
                    _ => "他",
                };
                let _ = done_tx.send(tag);
                Ok(Some(text.into()))
            },
            |_, line| Some(Ok(format!("en:{line}"))),
        );
        wait_ready(&live);
        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        let base = Instant::now();

        // 1. Premature ordinary draft (only 60ms of speech after 240ms room noise)
        // is skipped before decode so it never wastes CPU or flashes garbage.
        let mut under_voiced = vec![0.0002f32; 12 * 320];
        under_voiced[0] = 0.01; // tag=1
        under_voiced.extend_from_slice(&[0.2; 3 * 320]);
        assert!(feed.submit(under_voiced, false, base));

        // 2. Ordinary draft with 140ms voiced speech returning isolated kana "て" is held;
        // subsequent normal draft "今日" emits immediately.
        let mut short_kana = vec![0.2f32; 7 * 320];
        short_kana[0] = 0.02; // tag=2
        assert!(feed.submit(short_kana, false, base + Duration::from_millis(20)));
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(1)).unwrap(), 2);
        assert!(recv_caption(&live, Duration::from_millis(40)).is_none());

        let mut normal_short = vec![0.2f32; 8 * 320];
        normal_short[0] = 0.03; // tag=3
        assert!(feed.submit(normal_short, false, base + Duration::from_millis(40)));
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(1)).unwrap(), 3);
        let c = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c.1.as_str(), c.2), ("今日", false));

        // 3. Corroborated isolated kana ("に" then "に") is held first, then emitted on corroboration.
        let mut kana1 = vec![0.2f32; 8 * 320];
        kana1[0] = 0.04; // tag=4
        assert!(feed.submit(kana1, false, base + Duration::from_millis(60)));
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(1)).unwrap(), 4);
        assert!(recv_caption(&live, Duration::from_millis(40)).is_none());

        let mut kana2 = vec![0.2f32; 9 * 320];
        kana2[0] = 0.05; // tag=5
        assert!(feed.submit(kana2, false, base + Duration::from_millis(80)));
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(1)).unwrap(), 5);
        let c = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c.1.as_str(), c.2), ("に", false));

        // 4. Short tentative & matching exact-audio final with isolated kana "あ"
        // emit immediately and preserve tentative reuse.
        let mut short_tent = vec![0.2f32; 4 * 320];
        short_tent[0] = 0.06; // tag=6
        short_tent.extend_from_slice(&[0.; 1280]);
        assert!(feed.submit(short_tent.clone(), false, base + Duration::from_millis(100)));
        let c_t = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c_t.1.as_str(), c_t.2), ("あ", false));
        assert!(feed.submit(short_tent, true, base + Duration::from_millis(120)));
        let c_f = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c_f.1.as_str(), c_f.2), ("あ", true));

        // 5. Repeated identical final utterances both emit with distinct due timestamps.
        let mut rep = vec![0.2f32; 12 * 320];
        rep[0] = 0.07; // tag=7
        rep.extend_from_slice(&[0.; 1280]);
        let due_r1 = base + Duration::from_millis(200);
        let due_r2 = base + Duration::from_millis(300);
        assert!(feed.submit(rep.clone(), true, due_r1));
        assert!(feed.submit(rep, true, due_r2));
        let r1 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        let r2 = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((r1.1.as_str(), r1.2, r1.3.due), ("同じ発話。", true, due_r1));
        assert_eq!((r2.1.as_str(), r2.2, r2.3.due), ("同じ発話。", true, due_r2));

        // 6. Confirmed-only mode suppresses ordinary drafts and keeps finals.
        live.set_confirmed_only(true);
        let mut blocked_ord = vec![0.2f32; 12 * 320];
        blocked_ord[0] = 0.03; // tag=3
        assert!(feed.submit(blocked_ord, false, base + Duration::from_millis(350)));
        let mut conf_fin = vec![0.2f32; 12 * 320];
        conf_fin[0] = 0.08; // tag=8
        conf_fin.extend_from_slice(&[0.; 1280]);
        assert!(feed.submit(conf_fin, true, base + Duration::from_millis(400)));
        let cf = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((cf.1.as_str(), cf.2), ("確定のみ。", true));

        // Confirm under-voiced tag=1 was never decoded, and tag=6 was decoded only once (reused).
        let tags = decoded_tags.lock().unwrap().clone();
        assert!(!tags.contains(&1), "under-voiced ordinary draft should skip decode: {tags:?}");
        assert_eq!(tags.iter().filter(|&&t| t == 6).count(), 1, "exact-audio final should reuse tentative: {tags:?}");
    }

    #[test]
    fn tentative_aborts_slow_ordinary_draft_reuses_exact_final_and_avoids_topic_false_preview() {
        let (entered_tx, entered_rx) = channel();
        let decode_calls = Arc::new(AtomicUsize::new(0));
        let decode_calls_bg = decode_calls.clone();
        let aborted = Arc::new(AtomicUsize::new(0));
        let aborted_bg = aborted.clone();
        let live = Live::simulated(
            move |samples, limit, cancel| {
                let tag = samples[0] as usize;
                decode_calls_bg.fetch_add(1, AcqRel);
                let _ = entered_tx.send((tag, limit, cancel.is_some()));
                let wait = if tag == 1 {
                    Duration::from_millis(500)
                } else {
                    Duration::from_millis(20)
                };
                if !simulated_sleep(wait, cancel) {
                    aborted_bg.fetch_add(1, AcqRel);
                    return Ok(None);
                }
                let text = match tag {
                    2 => "明日は",
                    3 => "明日は学校へ行きます",
                    _ => "途中",
                };
                Ok(Some(text.into()))
            },
            |_, line| Some(Ok(format!("EN:{line}"))),
        );
        wait_ready(&live);
        let epoch = live.activate(1);
        let mut feed = live.tracker(1, epoch);
        let base = Instant::now();

        // 1. Slow ordinary draft enters decode; arriving tentative aborts it promptly.
        assert!(feed.submit(ordinary_audio(1., 24), false, base));
        let (tag, limit, cancellable) = entered_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(tag, 1);
        assert!(limit < 60);
        assert!(cancellable);

        let t0 = Instant::now();
        let topic_tent = tentative_audio(2., 24);
        assert!(feed.submit(topic_tent, false, base + Duration::from_millis(20)));
        assert_eq!(
            entered_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
            (2, 60, true)
        );
        assert!(
            t0.elapsed() < Duration::from_millis(250),
            "slow ordinary draft must abort promptly when tentative arrives"
        );
        assert_eq!(aborted.load(Acquire), 1);

        // 2. Mid-phrase topic tentative ("明日は") must emit draft JP without a premature English preview.
        let c_topic = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c_topic.1.as_str(), c_topic.2), ("明日は", false));
        let deadline = Instant::now() + Duration::from_millis(80);
        while Instant::now() < deadline {
            if let Ok(Event::Preview(_, jp, en, _)) =
                live.events.recv_timeout(Duration::from_millis(15))
            {
                panic!("unexpected premature topic preview: ({jp}, {en})");
            }
        }

        // 3. Subsequent full tentative + exact-audio final reuses the tentative decode once.
        let full_tent = tentative_audio(3., 30);
        let calls_before_full = decode_calls.load(Acquire);
        assert!(feed.submit(full_tent.clone(), false, base + Duration::from_millis(120)));
        let c_draft = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c_draft.1.as_str(), c_draft.2), ("明日は学校へ行きます", false));
        assert!(feed.submit(full_tent.clone(), true, base + Duration::from_millis(220)));
        let c_final = recv_caption(&live, Duration::from_secs(1)).unwrap();
        assert_eq!((c_final.1.as_str(), c_final.2), ("明日は学校へ行きます", true));
        assert_eq!(c_final.3.audio, full_tent);
        assert_eq!(decode_calls.load(Acquire), calls_before_full + 1);
    }
}

#[cfg(test)]
mod wake_tests {
    use super::*;
    use std::{ptr::null_mut, time::Duration};
    use windows_sys::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        UI::WindowsAndMessaging::*,
    };

    #[test]
    fn worker_signals_and_pending_window_input() {
        // Isolate the Windows message queue from all other test windows.
        thread::spawn(|| unsafe {
            let live = Live::idle();
            assert!(live.send.ready.is_some());
            live.send.send(Event::Ready).unwrap();
            live.send.send(Event::TranslationUnavailable(1)).unwrap();
            assert_eq!(live.wait_input(1000), WAIT_OBJECT_0);
            assert_eq!(live.events.try_iter().count(), 2);
            assert_eq!(live.wait_input(0), WAIT_TIMEOUT);
            let send = live.send.clone();
            let worker = thread::spawn(move || {
                thread::sleep(Duration::from_millis(10));
                send.send(Event::Error(2, "synthetic".into())).unwrap();
            });
            assert_eq!(live.wait_input(1000), WAIT_OBJECT_0);
            assert!(matches!(live.events.try_recv(), Ok(Event::Error(2, _))));
            worker.join().unwrap();
            let mut msg: MSG = std::mem::zeroed();
            assert_ne!(PostMessageW(null_mut(), WM_APP + 37, 0, 0), 0);
            assert_ne!(PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE), 0);
            assert_eq!(live.wait_input(10), WAIT_OBJECT_0 + 1);
            assert_ne!(PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE), 0);
            assert_eq!(msg.message, WM_APP + 37);
            assert_eq!(live.wait_input(3), WAIT_TIMEOUT);
        })
        .join()
        .unwrap();
    }

    #[test]
    #[ignore = "Compares UI wait loops with synthetic audio meter traffic"]
    fn wake_throughput() {
        for polling in [true, false] {
            let mut live = Live::idle();
            if polling {
                live.send.ready = None;
            }
            let send = live.send.clone();
            let (start_tx, start_rx) = channel();
            let worker = thread::spawn(move || {
                for i in 1..=24 {
                    thread::sleep(Duration::from_millis(83));
                    start_tx.send(Instant::now()).unwrap();
                    send.send(Event::Level(i, 0.5)).unwrap();
                }
            });
            let mut times = vec![];
            let mut waits = 0;
            let start = Instant::now();
            while times.len() < 24 {
                if polling {
                    unsafe {
                        MsgWaitForMultipleObjects(0, std::ptr::null(), 0, 12, QS_ALLINPUT);
                    }
                } else {
                    live.wait_input(1000);
                }
                waits += 1;
                for _ in live.events.try_iter() {
                    times.push(start_rx.recv().unwrap().elapsed().as_micros());
                }
                assert!(start.elapsed() < Duration::from_secs(10));
            }
            worker.join().unwrap();
            times.sort_unstable();
            println!(
                "WAKE polling={polling} waits={waits} median={}us p95={}us duration={:?}",
                times[12],
                times[22],
                start.elapsed()
            );
        }
    }
}
