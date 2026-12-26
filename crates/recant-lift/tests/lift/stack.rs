#[path = "../../../recant-lift-kernels/src/stack.rs"]
mod native;
use crate::support;
use recant_lift::Lifted;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::Dir;

fn ir(debug: u8) -> &'static str {
    static IR: [recant_meter::Once<String>; 2] = [const { recant_meter::Once::new() }; 2];
    IR[usize::from(debug != 0)].get_or_init(|| {
        support::ir::compile_crate_default(
            "crates/recant-lift-kernels/src/stack.rs",
            "stack",
            debug,
        )
    })
}

fn lift(debug: u8, name: &str) -> Lifted {
    let source = ir(debug);
    let symbol = format!("stack::{name}");
    let body = source
        .split_once(&format!("; {symbol}\n"))
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    for marker in ["alloca [", "store i", "load i", "getelementptr"] {
        assert!(body.contains(marker), "{symbol} missing {marker}");
    }
    if name == "scale_tap" {
        for marker in ["sext i16", "icmp slt i64", "panic_fmt", "unreachable"] {
            assert!(body.contains(marker), "{symbol} missing {marker}");
        }
    }
    let lifted = recant_lift::lift(source, &symbol).unwrap_or_else(|e| panic!("{symbol}: {e}"));
    let checked = recant_mir::wf::check(&lifted.module).unwrap();
    assert_eq!(recant_mir::park::check(&checked), Ok(()));
    assert!(!support::has_burn(&lifted.module));
    assert!(lifted.memory.is_none());
    lifted
}

fn parity(l: &Lifted, args: &[u32], expected: u32) {
    let checked = l.checked().unwrap();
    let start = l.store(args);
    let mut want = start.clone();
    want[l.out()] = expected;
    let end = run(&checked, Dir::Forward, l.fuel(), 64, &start).unwrap();
    assert_eq!(end, want, "result, inputs and clean scratch for {args:?}");
    assert_eq!(run(&checked, Dir::Backward, l.fuel(), 64, &end), Ok(start));
}

fn trap(l: &Lifted, args: &[u32]) {
    assert_eq!(
        run(
            &l.checked().unwrap(),
            Dir::Forward,
            l.fuel(),
            64,
            &l.store(args)
        ),
        Err(Stop::Assert)
    );
    assert!(l.guarded_panics);
}

#[test]
fn adjacent_words_in_a_bounded_loop() {
    for debug in [0, 2] {
        let l = lift(debug, "differences");
        for slot in 0..4 {
            for count in [0, 1, 2, 3, 4, u32::MAX] {
                let want = native::differences(i32::MIN, -1, 1, i32::MAX, 29, slot, count);
                parity(
                    &l,
                    &[1 << 31, u32::MAX, 1, i32::MAX as u32, 29, slot, count],
                    want as u32,
                );
            }
        }
    }
}

fn bits(x: i16) -> u32 {
    u32::from(x as u16)
}

#[test]
fn adjacent_halfword_updates_leave_no_scratch() {
    for debug in [0, 2] {
        let l = lift(debug, "deposit");
        for pair in [0, 1, u32::MAX] {
            for read in 0..4 {
                let want = native::deposit(i16::MIN, i16::MAX, -1, pair, read);
                parity(&l, &[32768, 32767, 65535, pair, read], bits(want));
            }
        }
    }
}

#[test]
fn zero_initialized_byte_counts_across_loop_and_exit() {
    for debug in [0, 2] {
        let l = lift(debug, "histogram");
        for samples in [0, 0xe4e4, 0xa35a, u32::MAX] {
            for count in [0, 1, 5, 8, u32::MAX] {
                for bin in 0..4 {
                    parity(
                        &l,
                        &[samples, count, bin],
                        native::histogram(samples, count, bin).into(),
                    );
                }
            }
        }
    }
}

#[test]
fn signed_taps_saturate_and_reversed_bounds_trap() {
    for debug in [0, 2] {
        let l = lift(debug, "scale_tap");
        assert_eq!(l.panics.len(), 1);
        assert!(l.panics[0].on);
        assert_eq!(l.out_widths, [16]);
        for (a, b) in [(i16::MIN, i16::MAX), (-1, 0), (1, -2), (17, 173)] {
            for gain in [i32::MIN, -1, 0, 1, 2, i32::MAX] {
                for tap in 0..4 {
                    for (lo, hi) in [(i16::MIN, i16::MAX), (-100, 120), (-8, -2), (1, 1)] {
                        let want = native::scale_tap(a, b, gain, tap, lo, hi);
                        parity(
                            &l,
                            &[bits(a), bits(b), gain as u32, tap, bits(lo), bits(hi)],
                            bits(want),
                        );
                    }
                }
            }
        }
        for (lo, hi) in [(0, -1), (i16::MAX, i16::MIN), (-1, -2)] {
            trap(&l, &[1, 2, 3, 0, bits(lo), bits(hi)]);
        }
    }
}

#[test]
fn formatted_error_traps_only_outside_the_four_channels() {
    for debug in [0, 2] {
        let l = lift(debug, "component");
        assert_eq!(l.panics.len(), 1);
        assert!(!l.panics[0].on);
        for channel in 0..4 {
            let want = native::component(0, 127, 128, 255, channel);
            parity(&l, &[0, 127, 128, 255, bits(channel)], want.into());
        }
        for channel in [i16::MIN, -1, 4, i16::MAX] {
            trap(&l, &[0, 127, 128, 255, bits(channel)]);
        }
    }
}

#[test]
fn bounded_byte_writes_preserve_untouched_ticks() {
    for debug in [0, 2] {
        let l = lift(debug, "pulse");
        for count in [0, 1, 3, 4, 5, u32::MAX] {
            for level in [0, 1, 255] {
                parity(
                    &l,
                    &[42, 7, level.into(), count],
                    native::pulse(42, 7, level, count),
                );
            }
        }
    }
}

fn refuse(name: &str, before: &str, after: &str, reasons: &[&str]) {
    let original = ir(0);
    let changed = crate::edit::edited(original, name, before, after);
    assert_eq!(original.lines().count(), changed.lines().count());
    assert_eq!(
        original
            .lines()
            .zip(changed.lines())
            .filter(|(a, b)| a != b)
            .count(),
        1
    );
    let error = recant_lift::lift(&changed, &format!("stack::{name}"))
        .expect_err(after)
        .to_string();
    for reason in reasons {
        assert!(error.contains(reason), "expected {reason} in {error}");
    }
}

#[test]
fn pointer_phi_retains_provenance_from_a_later_block() {
    refuse(
        "differences",
        "call void @llvm.lifetime.end.p0(ptr nonnull %samples)",
        "%escaped = phi ptr [ %4, %bb6 ], [ null, %start ]",
        &["stack alloca `%samples`", "phi ptr"],
    );
}

#[test]
fn pointer_values_cannot_escape_into_calls_stores_or_aliases() {
    for (line, cause) in [
        ("call void @escape(ptr %3)", "call void @escape"),
        ("store ptr %3, ptr %delay, align 2", "store ptr"),
        ("%alias = bitcast ptr %3 to ptr", "bitcast ptr"),
        (
            "store double 0.000000e+00, ptr %delay, align 2",
            "store double",
        ),
    ] {
        refuse(
            "deposit",
            "store i16 %_0.i, ptr %3, align 2",
            line,
            &["stack alloca `%delay`", cause],
        );
    }
    refuse(
        "differences",
        "call void @llvm.lifetime.end.p0(ptr nonnull %samples)",
        "%alias = select i1 %_138.not, ptr %samples, ptr %3",
        &["stack alloca `%samples`", "select i1"],
    );
}

#[test]
fn offset_must_fit_the_last_element_and_preserve_width() {
    refuse(
        "deposit",
        "ptr %_11.i.i, i32 2",
        "ptr %_11.i.i, i32 6",
        &["out of bounds for 4 elements"],
    );
    refuse(
        "deposit",
        "ptr %_11.i.i, i32 2",
        "ptr %_11.i.i, i32 1",
        &["overlaps elements"],
    );
    refuse(
        "deposit",
        "ptr %_11.i.i, i32 2",
        "ptr %_11.i.i, i32 %read",
        &["unproven offset"],
    );
    refuse(
        "deposit",
        "store i16 %_0.i, ptr %3, align 2",
        "store i8 1, ptr %3, align 1",
        &["local array `%delay`", "incompatible access widths"],
    );
}

#[test]
fn byte_bounds_require_a_proof_even_for_inbounds_gep() {
    refuse(
        "pulse",
        "ptr %ticks, i32 %i.sroa.0.011",
        "ptr %ticks, i32 %count",
        &["no static upper bound"],
    );
    refuse(
        "pulse",
        "i32 %count, i32 5)",
        "i32 %count, i32 6)",
        &["out of bounds"],
    );
}

#[test]
fn stores_must_initialize_every_reachable_slot() {
    refuse(
        "differences",
        "store i32 %d, ptr %2, align 4",
        "store i32 %d, ptr %1, align 4",
        &["before a store or a fill sets it"],
    );
    refuse(
        "histogram",
        "store i32 0, ptr %bins, align 4",
        "store i32 1, ptr %bins, align 4",
        &["local array `%bins`", "incompatible access widths"],
    );
    refuse(
        "scale_tap",
        "store i16 %_0.i1, ptr %2, align 2",
        "store i16 %_0.i1, ptr %1, align 2",
        &["before a store or a fill sets it"],
    );
}

#[test]
fn live_uses_of_format_slots_are_refused() {
    refuse(
        "scale_tap",
        "call void @llvm.lifetime.end.p0(ptr nonnull %taps)",
        "call void @llvm.lifetime.end.p0(ptr nonnull %min1.i)",
        &["panic alloca `%min1.i` used on a live path"],
    );
    refuse(
        "scale_tap",
        "store i16 %a, ptr %taps, align 2",
        "store i16 %a, ptr %min1.i, align 2",
        &["panic alloca `%min1.i` used on a live path"],
    );
    refuse(
        "component",
        "store i8 %red, ptr %channels, align 1",
        "store i8 %red, ptr %_11, align 1",
        &["panic alloca `%_11` used on a live path"],
    );
    refuse(
        "scale_tap",
        "call void @llvm.lifetime.end.p0(ptr nonnull %taps)",
        "%leak = load i64, ptr %min1.i, align 8",
        &["panic alloca `%min1.i` used on a live path"],
    );
}

#[test]
fn signed_format_values_cannot_be_zero_extended() {
    for (name, input) in [
        ("scale_tap", "lo"),
        ("scale_tap", "hi"),
        ("component", "channel"),
    ] {
        refuse(
            name,
            &format!("sext i16 %{input} to i64"),
            &format!("zext i16 %{input} to i64"),
            &["zext i16", "sext i16"],
        );
    }
}

#[test]
fn equivalent_typed_array_layouts_preserve_results() {
    let half = crate::edit::edited(ir(0), "deposit", "alloca [8 x i8]", "alloca [4 x i16]");
    let l = recant_lift::lift(&half, "stack::deposit").unwrap();
    for read in 0..4 {
        let want = native::deposit(-1, 3, i16::MIN, 1, read);
        parity(&l, &[65535, 3, 32768, 1, read], bits(want));
    }
    let words = crate::edit::edited(ir(0), "differences", "alloca [16 x i8]", "alloca [4 x i32]");
    let l = recant_lift::lift(&words, "stack::differences").unwrap();
    let want = native::differences(-1, 7, 8, 10, -3, 0, 3);
    parity(&l, &[u32::MAX, 7, 8, 10, (-3i32) as u32, 0, 3], want as u32);
    refuse(
        "deposit",
        "alloca [8 x i8]",
        "alloca [2 x i32]",
        &["local array `%delay`", "incompatible access widths"],
    );
    refuse(
        "histogram",
        "alloca [4 x i8], align 4",
        "alloca [4 x i8], align 1",
        &["local array `%bins`", "incompatible access widths"],
    );
}

#[test]
fn pid_round_sat_keeps_the_signed_bounds_as_an_entry_precondition() {
    use crate::pid_fft_ir::{PID_PATH, compile_workloads};
    use recant_lift::llvm::{Op, Operand, Pred};

    for debug in [0, 2] {
        let ir = compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            debug,
        );
        let l = recant_lift::lift(&ir, PID_PATH).unwrap();
        assert!(!support::has_burn(&l.module));
        assert!(!l.guarded_panics);
        let f = recant_lift::parse::function(&ir, PID_PATH).unwrap();
        assert_eq!(l.panics, f.panics);
        assert_eq!(l.panics.len(), 1);
        let panic = &l.panics[0];
        assert!(panic.on);
        assert_eq!(panic.block, f.blocks[0].label);
        assert!(panic.callee.ends_with("panic_fmt"));
        let bounds = Op::Icmp(
            Pred::Sgt,
            Operand::Local("lo".into()),
            Operand::Local("hi".into()),
        );
        let cmp = f.blocks[0].insts.iter().find(|i| i.op == bounds).unwrap();
        assert_eq!(cmp.arg_width, 16);
        assert_eq!(panic.cond, Operand::Local(cmp.name.clone()));
        for acc in [i64::MIN, -1, 0, 1, i64::MAX - 32768] {
            let want = recant_workloads::pid::round_sat(acc, -1, 1);
            let [low, high] = [acc as u32, (acc >> 32) as u32];
            parity(&l, &[low, high, bits(-1), 1], bits(want));
            assert!(
                std::panic::catch_unwind(|| recant_workloads::pid::round_sat(acc, 1, -1)).is_err()
            );
        }
    }
}

#[test]
fn pid_step_keeps_memory_bounds_as_an_entry_precondition() {
    use crate::pid_step_ir::{ir, step_symbol};
    use recant_backend::exec::Outcome;
    use recant_emu::machine::Dir as EmuDir;

    for debug in [0, 2] {
        let source = ir(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            debug,
        );
        let name = step_symbol(source);
        let l = recant_lift::lift(source, &name).unwrap();
        let w = l.memory.as_ref().unwrap();
        let checked = recant_mir::wf::check(&w.module).unwrap();
        let mut start = w.store(&l, &[0, 0]);
        let mut state = [0; 16];
        state[10] = 0x23a7_1705;
        state[11] = 0xe9bd_2366;
        start.extend(state);

        let plain = recant_backend::compile_mem(&checked, w.msize()).unwrap();
        let under =
            recant_backend::compile_mem_under(&checked, w.msize(), &w.contract(&l)).unwrap();
        for b in [plain, under] {
            let Outcome::Done(end) = b.run(b.load(&start, EmuDir::Forward), 10_000_000) else {
                panic!("PID step must complete on a store that meets the zero-bit contract");
            };
            assert_eq!(
                run(&checked, Dir::Forward, l.fuel(), 64, &start),
                Ok(end.clone())
            );
            let Outcome::Done(restored) = b.run(b.load(&end, EmuDir::Backward), 10_000_000) else {
                panic!("PID step must reverse");
            };
            assert_eq!(restored, start);
        }
        assert_eq!(l.panics.len(), 1);
        assert!(l.panics[0].on);
        assert_eq!(
            l.panics,
            recant_lift::parse::function(source, &name).unwrap().panics
        );
        assert!(!l.guarded_panics);
    }
}

#[test]
fn quoted_panic_argument_reports_the_wrong_extension() {
    lift(0, "component");
    let named = crate::edit::edited(
        ir(0),
        "component",
        "%_0.i = sext i16 %channel",
        "%\"channel value\" = sext i16 %channel",
    );
    let named = crate::edit::edited(
        &named,
        "component",
        "store i64 %_0.i,",
        "store i64 %\"channel value\",",
    );
    let refusal = recant_lift::lift(&named, "stack::component")
        .unwrap_err()
        .to_string();
    assert!(refusal.contains("a name outside"), "{refusal}");
    assert!(!refusal.contains("zext i16"), "{refusal}");
    let bad = crate::edit::edited(
        &named,
        "component",
        "sext i16 %channel",
        "zext i16 %channel",
    );
    let error = recant_lift::lift(&bad, "stack::component")
        .unwrap_err()
        .to_string();
    assert!(error.contains("a name outside"), "{error}");
    assert!(
        error.contains("panic argument `%channel value` uses `zext i16`, expected `sext i16`"),
        "{error}"
    );
}
