use super::*;
#[test]
fn long_phrase_breaks_at_a_dip_and_retains_the_last_word() {
    let mut p = Phrases::default();
    for _ in 0..240 {
        assert!(!matches!(p.feed(&[0.1; 320]), Some((_, true))));
    }
    for _ in 0..5 {
        assert!(!matches!(p.feed(&[0.01; 320]), Some((_, true))));
    }
    let (samples, end) = p.feed(&[0.01; 320]).unwrap();
    assert!(end);
    assert_eq!(samples.len(), 246 * 320);
    assert_eq!(samples.last(), Some(&0.01));
    for n in 1..=300 {
        let event = p.feed(&[0.1; 320]);
        if (285..300).contains(&n) {
            assert!(event.is_none());
        }
        if n == 300 {
            assert!(matches!(event, Some((_, true))));
        }
    }
}

#[test]
fn sustained_vowel_is_not_background() {
    let mut p = Phrases::default();
    for i in 0..40 {
        let amplitude = if i < 10 && i % 2 == 0 { 0.0003 } else { 0.001 };
        assert!(!matches!(p.feed(&[amplitude; 320]), Some((_, true))));
    }
}

#[test]
fn quiet_dialogue_still_starts_early() {
    let mut p = Phrases::default();
    for _ in 0..100 {
        assert!(p.feed(&[0.00004; 320]).is_none());
    }
    let mut first = None;
    for n in 1..=40 {
        let amplitude = if n % 2 == 0 { 0.0014 } else { 0.00045 };
        if p.feed(&[amplitude; 320]).is_some() {
            first.get_or_insert(n);
        }
    }
    assert_eq!(first, Some(13));
    for _ in 0..7 {
        assert!(!matches!(p.feed(&[0.00004; 320]), Some((_, true))));
    }
    assert!(matches!(p.feed(&[0.00004; 320]), Some((_, true))));
}

#[test]
fn separate_dialogue_over_steady_sound() {
    let mut p = Phrases::default();
    for _ in 0..240 {
        assert!(p.feed(&[0.006; 320]).is_none());
    }
    for _ in 0..2 {
        for _ in 0..30 {
            p.feed(&[0.08; 320]);
        }
        for _ in 0..6 {
            assert!(!matches!(p.feed(&[0.006; 320]), Some((_, true))));
        }
        for _ in 0..20 {
            p.feed(&[0.08; 320]);
        }
        let mut draft = None;
        for _ in 0..7 {
            if let Some((x, end)) = p.feed(&[0.006; 320]) {
                assert!(!end);
                draft = Some(x);
            }
        }
        let (samples, end) = p.feed(&[0.006; 320]).unwrap();
        assert!(end);
        assert_eq!(draft.unwrap(), samples);
    }
    p.feed(&[0.; 320]);
    assert_eq!(p.background.gate, 0.);
}

#[test]
fn opening_draft_cadence() {
    let mut p = Phrases::default();
    let drafts: Vec<_> = (1..=30)
        .filter(|_| matches!(p.feed(&[0.1; 320]), Some((_, false))))
        .collect();
    assert_eq!(drafts, [13, 17, 23, 29]);
}

#[test]
fn pause_inside_word() {
    let mut p = Phrases::default();
    for _ in 0..15 {
        p.feed(&[0.1; 320]);
    }
    for _ in 0..5 {
        assert!(!matches!(p.feed(&[0.; 320]), Some((_, true))));
    }
    for _ in 0..15 {
        p.feed(&[0.1; 320]);
    }
    for _ in 0..5 {
        assert!(!matches!(p.feed(&[0.; 320]), Some((_, true))));
    }
    let (samples, end) = p.feed(&[0.; 320]).unwrap();
    assert!(end);
    assert_eq!(samples.len(), 40 * 320);
}

#[test]
fn exact_tentative_fires_on_first_quiet_block_for_short_and_long_phrases() {
    for speech_blocks in [16usize, 40] {
        let mut p = Phrases::default();
        for i in 0..speech_blocks {
            let amp = 0.08 + (i as f32) * 0.001;
            assert!(!matches!(p.feed(&[amp; 320]), Some((_, true))));
        }
        // First quiet block emits the exact tentative (first quiet + 4 zero blocks).
        let (tentative, end) = p.feed(&[0.0005; 320]).unwrap();
        assert!(!end);
        assert_eq!(tentative.len(), (speech_blocks + 5) * 320);
        assert_eq!(&tentative[speech_blocks * 320..(speech_blocks + 1) * 320], &[0.0005; 320]);
        assert!(tentative[(speech_blocks + 1) * 320..].iter().all(|&v| v == 0.));

        // Quiet blocks 2..=5 emit nothing; confirmation stays unchanged on block 6.
        for _ in 2..=5 {
            assert!(p.feed(&[0.0004; 320]).is_none());
        }
        let (final_samples, end) = p.feed(&[0.0003; 320]).unwrap();
        assert!(end);
        assert_eq!(final_samples, tentative);
    }
}

#[test]
fn resampler_removes_dc_and_aliases_while_preserving_speech_band() {
    use std::f32::consts::TAU;
    // 1. Exact output ratio for 48 kHz and 44.1 kHz (1 second of audio -> ~16000 samples).
    for rate in [16000u32, 44100, 48000] {
        let mut r = Resampler::new(rate);
        let mut count = 0usize;
        for _ in 0..rate {
            r.push(0., |_| count += 1);
        }
        assert!(
            (count as i32 - 16000).abs() <= 2,
            "rate={rate} produced {count} samples"
        );
    }

    // 2. DC offset is attenuated by the 80 Hz high-pass filter.
    let mut dc = Resampler::new(48000);
    let mut tail = Vec::new();
    for i in 0..48000 {
        dc.push(0.5, |s| {
            if i > 24000 {
                tail.push(s);
            }
        });
    }
    let dc_rms = (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt();
    assert!(dc_rms < 0.01, "DC not rejected: rms={dc_rms}");

    // 3. 1 kHz speech tone passes cleanly while 15 kHz out-of-band energy is strongly attenuated.
    let measure = |freq: f32| -> f32 {
        let mut r = Resampler::new(48000);
        let mut out = Vec::new();
        for i in 0..24000 {
            let x = (TAU * freq * i as f32 / 48000.).sin();
            r.push(x, |s| {
                if i >= 4800 {
                    out.push(s);
                }
            });
        }
        (out.iter().map(|v| v * v).sum::<f32>() / out.len() as f32).sqrt()
    };
    let speech_rms = measure(1000.);
    let alias_rms = measure(15000.);
    assert!(speech_rms > 0.65, "1 kHz speech attenuated too much: {speech_rms}");
    assert!(
        alias_rms < speech_rms * 0.2,
        "15 kHz anti-aliasing too weak: speech={speech_rms} alias={alias_rms}"
    );
}
