use super::*;
use std::{cell::RefCell, sync::atomic::AtomicUsize};

#[test]
fn default_threads_boundaries() {
    assert_eq!(default_threads_for(0), 1);
    assert_eq!(default_threads_for(1), 1);
    assert_eq!(default_threads_for(2), 2);
    assert_eq!(default_threads_for(3), 3);
    assert_eq!(default_threads_for(4), 4);
    assert_eq!(default_threads_for(6), 4);
    assert_eq!(default_threads_for(8), 4);
    assert_eq!(default_threads_for(12), 6);
    assert_eq!(default_threads_for(16), 8);
    assert_eq!(default_threads_for(24), 8);
    assert_eq!(default_threads_for(64), 8);
}

#[test]
fn whisper_threads_override_bounds_and_invalid_values() {
    // Unset and invalid overrides fall back to hardware-aware defaults.
    for raw in [
        None,
        Some(""),
        Some("   "),
        Some("0"),
        Some("-1"),
        Some("-8"),
        Some("abc"),
        Some("4threads"),
        Some("4.5"),
        Some("99999999999999999999999999"),
    ] {
        assert_eq!(
            resolve_hardware_config(16, raw, None).threads,
            default_threads_for(16),
            "unexpected override result for {raw:?}"
        );
    }

    // Valid overrides are trimmed and bounded by [1, min(available, MAX_WHISPER_THREADS)].
    assert_eq!(resolve_hardware_config(16, Some("1"), None).threads, 1);
    assert_eq!(resolve_hardware_config(16, Some(" 4 "), None).threads, 4);
    assert_eq!(resolve_hardware_config(16, Some("6"), None).threads, 6);
    assert_eq!(resolve_hardware_config(16, Some("8"), None).threads, 8);
    assert_eq!(resolve_hardware_config(16, Some("16"), None).threads, 16);
    assert_eq!(resolve_hardware_config(16, Some("32"), None).threads, 16);

    // Clamped to available logical processors on smaller hosts and to MAX on large hosts.
    assert_eq!(resolve_hardware_config(0, Some("4"), None).threads, 1);
    assert_eq!(resolve_hardware_config(2, Some("4"), None).threads, 2);
    assert_eq!(resolve_hardware_config(8, Some("12"), None).threads, 8);
    assert_eq!(resolve_hardware_config(32, Some("32"), None).threads, 16);
}

#[test]
fn cpu_only_override_parsing() {
    for raw in [
        Some("1"),
        Some(" 1 "),
        Some("true"),
        Some("TRUE"),
        Some("Yes"),
        Some(" on "),
    ] {
        assert!(
            resolve_hardware_config(16, None, raw).cpu_only,
            "expected cpu_only=true for {raw:?}"
        );
    }

    for raw in [
        None,
        Some(""),
        Some("  "),
        Some("0"),
        Some("false"),
        Some("no"),
        Some("off"),
        Some("2"),
        Some("cpu"),
        Some("invalid"),
    ] {
        assert!(
            !resolve_hardware_config(16, None, raw).cpu_only,
            "expected cpu_only=false for {raw:?}"
        );
    }
}

#[test]
fn open_backend_gpu_success_and_cpu_only_skip() {
    let mut inits = Vec::new();
    let mut warmups = Vec::new();
    let mut freed = Vec::new();

    let (handle, backend) = open_backend(
        false,
        |gpu| {
            inits.push(gpu);
            Some(if gpu { 10 } else { 20 })
        },
        |h| {
            warmups.push(*h);
            Ok(())
        },
        |h| freed.push(h),
    )
    .unwrap();
    assert_eq!((handle, backend), (10, Backend::Auto));
    assert_eq!(inits, vec![true]);
    assert_eq!(warmups, vec![10]);
    assert!(freed.is_empty());

    // CPU-only override skips GPU probe completely.
    inits.clear();
    warmups.clear();
    let (handle, backend) = open_backend(
        true,
        |gpu| {
            inits.push(gpu);
            Some(if gpu { 10 } else { 20 })
        },
        |h| {
            warmups.push(*h);
            Ok(())
        },
        |h| freed.push(h),
    )
    .unwrap();
    assert_eq!((handle, backend), (20, Backend::Cpu));
    assert_eq!(inits, vec![false]);
    assert_eq!(warmups, vec![20]);
    assert!(freed.is_empty());
}

#[test]
fn open_backend_init_fallback_and_no_redundant_cpu_retry() {
    // GPU init returns None -> CPU init succeeds -> CPU warmup fails -> NO second CPU retry.
    let mut inits = Vec::new();
    let mut warmups = Vec::new();
    let mut freed = Vec::new();

    let err = open_backend(
        false,
        |gpu| {
            inits.push(gpu);
            if gpu {
                None
            } else {
                Some(20)
            }
        },
        |h| {
            warmups.push(*h);
            anyhow::bail!("warmup failed")
        },
        |h| freed.push(h),
    )
    .unwrap_err();
    assert!(err.to_string().contains("warmup failed"));
    assert_eq!(inits, vec![true, false]);
    assert_eq!(warmups, vec![20]);
    assert_eq!(freed, vec![20]);

    // CPU-only override warmup failure also does not retry CPU init.
    inits.clear();
    warmups.clear();
    freed.clear();
    let err = open_backend(
        true,
        |gpu| {
            inits.push(gpu);
            Some(30)
        },
        |h| {
            warmups.push(*h);
            anyhow::bail!("cpu warmup failed")
        },
        |h| freed.push(h),
    )
    .unwrap_err();
    assert!(err.to_string().contains("cpu warmup failed"));
    assert_eq!(inits, vec![false]);
    assert_eq!(warmups, vec![30]);
    assert_eq!(freed, vec![30]);
}

#[test]
fn open_backend_gpu_warmup_failure_falls_back_to_cpu_once() {
    let events = RefCell::new(Vec::new());

    let (handle, backend) = open_backend(
        false,
        |gpu| {
            events.borrow_mut().push(if gpu { "init_gpu" } else { "init_cpu" });
            Some(if gpu { 1 } else { 2 })
        },
        |h| {
            if *h == 1 {
                events.borrow_mut().push("warmup_gpu_fail");
                anyhow::bail!("gpu kernel error");
            }
            events.borrow_mut().push("warmup_cpu_ok");
            Ok(())
        },
        |h| events.borrow_mut().push(if h == 1 { "free_gpu" } else { "free_cpu" }),
    )
    .unwrap();

    assert_eq!((handle, backend), (2, Backend::Cpu));
    assert_eq!(
        *events.borrow(),
        vec!["init_gpu", "warmup_gpu_fail", "free_gpu", "init_cpu", "warmup_cpu_ok"]
    );

    // If fallback CPU warmup also fails, free CPU handle and return error without a third init.
    events.borrow_mut().clear();
    let err = open_backend(
        false,
        |gpu| {
            events.borrow_mut().push(if gpu { "init_gpu" } else { "init_cpu" });
            Some(if gpu { 1 } else { 2 })
        },
        |h| {
            events.borrow_mut().push(if *h == 1 {
                "warmup_gpu_fail"
            } else {
                "warmup_cpu_fail"
            });
            anyhow::bail!("failed")
        },
        |h| events.borrow_mut().push(if h == 1 { "free_gpu" } else { "free_cpu" }),
    )
    .unwrap_err();
    assert!(err.to_string().contains("failed"));
    assert_eq!(
        *events.borrow(),
        vec![
            "init_gpu",
            "warmup_gpu_fail",
            "free_gpu",
            "init_cpu",
            "warmup_cpu_fail",
            "free_cpu"
        ]
    );
}

#[test]
fn runtime_fallback_occurs_once_on_true_gpu_failure_and_never_retries_on_cpu() {
    let mut handle = Some(1usize);
    let mut backend = Backend::Auto;
    let events = RefCell::new(Vec::new());

    let out = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        None,
        |h| {
            if *h == 1 {
                events.borrow_mut().push("run_gpu_fail");
                DecodeOutcome::Failed(anyhow::anyhow!("cuda runtime fault"))
            } else {
                events.borrow_mut().push("run_cpu_ok");
                DecodeOutcome::Ok("今日は".to_string())
            }
        },
        || {
            events.borrow_mut().push("init_cpu");
            Some(2)
        },
        |h| events.borrow_mut().push(if h == 1 { "free_gpu" } else { "free_cpu" }),
    )
    .unwrap();

    assert_eq!(out.as_deref(), Some("今日は"));
    assert_eq!(handle, Some(2));
    assert_eq!(backend, Backend::Cpu);
    assert_eq!(*events.borrow(), vec!["run_gpu_fail", "free_gpu", "init_cpu", "run_cpu_ok"]);

    // Subsequent failure on CPU returns Err immediately with no re-init or retry.
    events.borrow_mut().clear();
    let err = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        None,
        |_| {
            events.borrow_mut().push("run_cpu_fail");
            DecodeOutcome::<String>::Failed(anyhow::anyhow!("cpu inference failed"))
        },
        || {
            events.borrow_mut().push("unexpected_init");
            Some(3)
        },
        |_| events.borrow_mut().push("unexpected_free"),
    )
    .unwrap_err();
    assert!(err.to_string().contains("cpu inference failed"));
    assert_eq!(handle, Some(2));
    assert_eq!(backend, Backend::Cpu);
    assert_eq!(*events.borrow(), vec!["run_cpu_fail"]);
}

#[test]
fn runtime_fallback_preserves_cancellation_without_retry() {
    let gen = AtomicUsize::new(1);
    let mut handle = Some(1usize);
    let mut backend = Backend::Auto;
    let mut inits = 0;
    let mut frees = 0;
    let mut runs = 0;

    // 1. Pre-cancelled before run.
    let res = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 0)),
        |_| {
            runs += 1;
            DecodeOutcome::Ok("nope")
        },
        || {
            inits += 1;
            Some(2)
        },
        |_| frees += 1,
    )
    .unwrap();
    assert_eq!(res, None);
    assert_eq!((runs, inits, frees, handle, backend), (0, 0, 0, Some(1), Backend::Auto));

    // 2. Cancelled mid-inference -> Cancelled outcome never triggers CPU fallback.
    let res = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 1)),
        |_| {
            runs += 1;
            gen.fetch_add(1, Release);
            DecodeOutcome::<&str>::Cancelled
        },
        || {
            inits += 1;
            Some(2)
        },
        |_| frees += 1,
    )
    .unwrap();
    assert_eq!(res, None);
    assert_eq!((runs, inits, frees, handle, backend), (1, 0, 0, Some(1), Backend::Auto));

    // 3. Cancellation racing right as GPU returns Failed -> treated as cancel, no fallback.
    let expected = gen.load(Acquire);
    let res = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, expected)),
        |_| {
            runs += 1;
            gen.fetch_add(1, Release);
            DecodeOutcome::<&str>::Failed(anyhow::anyhow!("aborted rc"))
        },
        || {
            inits += 1;
            Some(2)
        },
        |_| frees += 1,
    )
    .unwrap();
    assert_eq!(res, None);
    assert_eq!((runs, inits, frees, handle, backend), (2, 0, 0, Some(1), Backend::Auto));

    // 4. Cancellation arriving during CPU re-init -> loads CPU handle cleanly, skips CPU decode.
    let expected = gen.load(Acquire);
    let res = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, expected)),
        |h| {
            runs += 1;
            assert_eq!(*h, 1, "should not retry on CPU after cancel during init_cpu");
            DecodeOutcome::<&str>::Failed(anyhow::anyhow!("true gpu fault"))
        },
        || {
            inits += 1;
            gen.fetch_add(1, Release);
            Some(2)
        },
        |_| frees += 1,
    )
    .unwrap();
    assert_eq!(res, None);
    assert_eq!((runs, inits, frees, handle, backend), (3, 1, 1, Some(2), Backend::Cpu));
}

#[test]
fn runtime_fallback_recovers_after_cpu_reinit_failure_without_loops_or_leaks() {
    let gen = AtomicUsize::new(1);
    let mut handle = Some(1usize);
    let mut backend = Backend::Auto;
    let mut freed = Vec::new();
    let mut init_attempts = 0usize;

    // 1. Auto failure -> frees old handle once, switches to Cpu, init_cpu fails -> actionable error.
    let err = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        None,
        |_| DecodeOutcome::<&str>::Failed(anyhow::anyhow!("gpu fault")),
        || {
            init_attempts += 1;
            None
        },
        |h| freed.push(h),
    )
    .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("gpu fault"), "missing root error: {msg}");
    assert!(msg.contains("Listen"), "error should tell user how to retry: {msg}");
    assert_eq!(freed, vec![1]);
    assert_eq!(init_attempts, 1);
    assert_eq!(handle, None);
    assert_eq!(backend, Backend::Cpu);

    // 2. Cancelled call while unloaded respects cancellation without touching init_cpu or run.
    let mut runs = 0usize;
    let cancelled = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 0)),
        |_| {
            runs += 1;
            DecodeOutcome::Ok("unreachable")
        },
        || {
            init_attempts += 1;
            Some(99)
        },
        |_| panic!("nothing to free"),
    )
    .unwrap();
    assert_eq!(cancelled, None);
    assert_eq!((runs, init_attempts, handle, backend), (0, 1, None, Backend::Cpu));

    // 3. Later non-cancelled retry when init_cpu still fails makes exactly one attempt, no loop.
    let err2 = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 1)),
        |_| {
            runs += 1;
            DecodeOutcome::Ok("unreachable")
        },
        || {
            init_attempts += 1;
            None
        },
        |_| panic!("nothing to free"),
    )
    .unwrap_err();
    let msg2 = err2.to_string();
    assert!(msg2.contains("CPU"), "error should mention CPU reload: {msg2}");
    assert!(msg2.contains("Listen"), "error should be actionable: {msg2}");
    assert_eq!((runs, init_attempts, handle, backend), (0, 2, None, Backend::Cpu));

    // 4. Later non-cancelled retry recovers on CPU once init_cpu succeeds.
    let recovered = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 1)),
        |h| {
            runs += 1;
            assert_eq!(*h, 2);
            DecodeOutcome::Ok("回復した")
        },
        || {
            init_attempts += 1;
            Some(2)
        },
        |_| panic!("nothing to free"),
    )
    .unwrap();
    assert_eq!(recovered, Some("回復した"));
    assert_eq!((runs, init_attempts, handle, backend), (1, 3, Some(2), Backend::Cpu));

    // 5. Subsequent calls reuse the recovered CPU handle with no extra init_cpu or free.
    let reused = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 1)),
        |h| {
            runs += 1;
            assert_eq!(*h, 2);
            DecodeOutcome::Ok("継続")
        },
        || {
            init_attempts += 1;
            Some(3)
        },
        |_| panic!("should not free healthy CPU handle"),
    )
    .unwrap();
    assert_eq!(reused, Some("継続"));
    assert_eq!((runs, init_attempts, handle, backend), (2, 3, Some(2), Backend::Cpu));
}

#[test]
fn runtime_fallback_unloaded_retry_bounds_decode_failure_and_preserves_handle_on_cancel() {
    let gen = AtomicUsize::new(1);
    let mut handle: Option<usize> = None;
    let mut backend = Backend::Cpu;
    let mut inits = 0usize;
    let mut runs = 0usize;

    // 1. Cancellation during unloaded CPU reload keeps the loaded handle (no leak) and skips run.
    let res = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 1)),
        |_| {
            runs += 1;
            DecodeOutcome::Ok("skipped")
        },
        || {
            inits += 1;
            gen.fetch_add(1, Release);
            Some(10)
        },
        |_| panic!("should not free newly loaded handle"),
    )
    .unwrap();
    assert_eq!(res, None);
    assert_eq!((inits, runs, handle, backend), (1, 0, Some(10), Backend::Cpu));

    // 2. Unloaded retry where init_cpu succeeds and decode fails does NOT retry or free.
    let mut handle2: Option<usize> = None;
    let mut backend2 = Backend::Cpu;
    let mut inits2 = 0usize;
    let mut runs2 = 0usize;
    let err = run_with_runtime_fallback(
        &mut handle2,
        &mut backend2,
        None,
        |h| {
            runs2 += 1;
            assert_eq!(*h, 20);
            DecodeOutcome::<&str>::Failed(anyhow::anyhow!("cpu decode failed"))
        },
        || {
            inits2 += 1;
            Some(20)
        },
        |_| panic!("should not free CPU handle on decode error"),
    )
    .unwrap_err();
    assert!(err.to_string().contains("cpu decode failed"));
    assert_eq!((inits2, runs2, handle2, backend2), (1, 1, Some(20), Backend::Cpu));
}

#[test]
fn runtime_fallback_cancel_during_failed_auto_cpu_reinit_returns_none_and_recovers() {
    let gen = AtomicUsize::new(1);
    let mut handle = Some(1usize);
    let mut backend = Backend::Auto;
    let mut freed = Vec::new();
    let mut inits = 0usize;
    let mut runs = 0usize;

    let res = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 1)),
        |h| {
            runs += 1;
            assert_eq!(*h, 1);
            DecodeOutcome::<&str>::Failed(anyhow::anyhow!("gpu fault"))
        },
        || {
            inits += 1;
            gen.fetch_add(1, Release);
            None
        },
        |h| freed.push(h),
    )
    .unwrap();
    assert_eq!(res, None);
    assert_eq!(freed, vec![1]);
    assert_eq!((inits, runs, handle, backend), (1, 1, None, Backend::Cpu));

    let expected = gen.load(Acquire);
    let recovered = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, expected)),
        |h| {
            runs += 1;
            assert_eq!(*h, 2);
            DecodeOutcome::Ok("回復した")
        },
        || {
            inits += 1;
            Some(2)
        },
        |_| panic!("nothing to free"),
    )
    .unwrap();
    assert_eq!(recovered, Some("回復した"));
    assert_eq!(freed, vec![1]);
    assert_eq!((inits, runs, handle, backend), (2, 2, Some(2), Backend::Cpu));
}

#[test]
fn runtime_fallback_cancel_during_failed_unloaded_cpu_reinit_returns_none_and_recovers() {
    let gen = AtomicUsize::new(1);
    let mut handle: Option<usize> = None;
    let mut backend = Backend::Cpu;
    let mut inits = 0usize;
    let mut runs = 0usize;

    let res = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, 1)),
        |_| {
            runs += 1;
            DecodeOutcome::Ok("unreachable")
        },
        || {
            inits += 1;
            gen.fetch_add(1, Release);
            None
        },
        |_| panic!("nothing to free"),
    )
    .unwrap();
    assert_eq!(res, None);
    assert_eq!((inits, runs, handle, backend), (1, 0, None, Backend::Cpu));

    let expected = gen.load(Acquire);
    let recovered = run_with_runtime_fallback(
        &mut handle,
        &mut backend,
        Some((&gen, expected)),
        |h| {
            runs += 1;
            assert_eq!(*h, 20);
            DecodeOutcome::Ok("継続")
        },
        || {
            inits += 1;
            Some(20)
        },
        |_| panic!("nothing to free"),
    )
    .unwrap();
    assert_eq!(recovered, Some("継続"));
    assert_eq!((inits, runs, handle, backend), (2, 1, Some(20), Backend::Cpu));
}

#[test]
fn abort_callback_tracks_generation_mismatch() {
    let gen = AtomicUsize::new(5);
    let state = AbortState {
        gen: &gen,
        expected: 5,
        aborted: AtomicBool::new(false),
    };
    unsafe {
        assert!(!should_abort(std::ptr::null_mut()));
        let ptr = std::ptr::from_ref(&state).cast_mut().cast();
        assert!(!should_abort(ptr));
        assert!(!state.aborted.load(Acquire));
        gen.store(6, Release);
        assert!(should_abort(ptr));
        assert!(state.aborted.load(Acquire));
    }
}

#[test]
fn optimal_audio_ctx_scales_with_duration_and_stays_bounded() {
    // 0.32s draft (16 frames) -> 96 (vs old fixed 256: ~2.7x less FFN, ~7x less attention)
    assert_eq!(optimal_audio_ctx(16 * 320, false), 96);
    // 1.0s draft (50 frames) -> 96
    assert_eq!(optimal_audio_ctx(50 * 320, false), 96);
    // 1.0s final -> floor 128
    assert_eq!(optimal_audio_ctx(50 * 320, true), 128);
    // 2.5s final (125 frames) -> 192
    assert_eq!(optimal_audio_ctx(125 * 320, true), 192);
    // 4.5s final (225 frames) -> capped at 256
    assert_eq!(optimal_audio_ctx(225 * 320, true), 256);
}

#[test]
fn transcript_sanitizer_strips_replacement_chars_prompt_echo_and_hallucinations() {
    assert_eq!(
        clean_transcript("暗闇の中にピラミッドが見え\u{FFFD}"),
        "暗闇の中にピラミッドが見え"
    );
    assert_eq!(
        strip_prompt_echo("今日はいい天気ですね。明日も晴れるよ", "今日はいい天気ですね。"),
        "明日も晴れるよ"
    );
    assert_eq!(
        strip_prompt_echo("全然違う話です", "今日はいい天気ですね。"),
        "全然違う話です"
    );
    assert!(is_hallucination("ご視聴ありがとうございました。", 0.30, 16000));
    assert!(is_hallucination("JR東日本E231系電車", 0.10, 8000));
    assert!(!is_hallucination("今日はいい天気ですね。", 0.10, 32000));
}
