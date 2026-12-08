//! Real-IR lift, execution, native parity, near-miss, and semantic mutant
//! tests for untouched production `recant_workloads::fir::round_sat_q15` and
//! `recant_workloads::iir::round_sat_q14` on RV32IM (#1383).

use crate::key_gen_ir;
use crate::round_sat_ir::{self, Reading};
use crate::support::{check, words};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::{fir, iir};

const PISA_WORDS: usize = 164;

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    round_sat_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn native_word(module: &str, shift: u32, acc: i64) -> u32 {
    let half = 1i64 << (shift - 1);
    let r = match acc.checked_add(half) {
        Some(_) => match module {
            "fir" => fir::round_sat_q15(acc),
            "iir" => iir::round_sat_q14(acc),
            other => unreachable!("{other}"),
        },
        None => (acc.wrapping_add(half) >> shift).clamp(i16::MIN.into(), i16::MAX.into()) as i16,
    };
    u32::from(r as u16)
}

fn boundary_accs(shift: u32) -> Vec<i64> {
    let half = 1i64 << (shift - 1);
    let mut out = vec![0i64, -1, 1];
    out.extend((-8193..=-8191).chain(8191..=8193));
    out.extend((-16385..=-16383).chain(16383..=16385));
    out.extend([-32768, -32767, 32767, 32768]);
    for edge in [
        (32768i64 << shift) - half,
        (32767i64 << shift) - half,
        (-32767i64 << shift) - half,
        (-32768i64 << shift) - half,
        -half,
        half,
    ] {
        out.extend((-2..=2).map(|d| edge + d));
    }
    for h in [-1i64, 0, 1, 0x7fff_fffe, -0x8000_0000] {
        out.extend((-2..=2).map(|d| (h << 32) + (1i64 << 32) - half + d));
    }
    for k in [1i64, 3] {
        out.extend([(k << (shift + 30)) - half, -(k << (shift + 30)) - half]);
    }
    out.extend([
        i64::MIN,
        i64::MIN + 1,
        i64::MIN + 8191,
        i64::MIN + 8192,
        i64::MIN + 8193,
        i64::MIN + 16383,
        i64::MIN + 16384,
        i64::MAX - 16385,
        i64::MAX - 16384,
        i64::MAX - 16383,
        i64::MAX - 16382,
        i64::MAX - 8193,
        i64::MAX - 8192,
        i64::MAX - 8191,
        i64::MAX - 8190,
        i64::MAX - 4096,
        i64::MAX - 2,
        i64::MAX - 1,
        i64::MAX,
    ]);
    let ws = words(256, 1383 + u64::from(shift));
    out.extend(
        ws.chunks(2)
            .map(|p| ((u64::from(p[1]) << 32) | u64::from(p[0])) as i64),
    );
    out.sort_unstable();
    out.dedup();
    out
}

fn forward_word(l: &Lifted, acc: i64) -> u32 {
    let c = l.checked().expect("checked");
    let start = l.store(&[acc as u32, (acc >> 32) as u32]);
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("forward runs");
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &end),
        Ok(start.clone()),
        "backward restores start"
    );
    end[l.outputs[0]]
}

#[test]
fn round_sat_lifts_and_matches_native_across_dbg0_and_dbg2() {
    for (tag, ir) in [("whole dbg0", whole_dbg0()), ("whole dbg2", whole_dbg2())] {
        for (module, func, shift) in round_sat_ir::TARGETS {
            let sym = round_sat_ir::symbol(ir, module, func);
            let l = recant_lift::lift(ir, &sym)
                .unwrap_or_else(|e| panic!("{tag} {module}::{func}: {e}"));
            assert_eq!(l.inputs, [32, 32], "{tag} {func} inputs");
            assert_eq!(l.out_widths, [16], "{tag} {func} out_widths");
            assert!(l.panics.is_empty(), "{tag} {func} panics");
            assert!(l.memory.is_none(), "{tag} {func} memory");
            let c = l.checked().expect("checked");
            assert_eq!(
                recant_mir::park::check(&c),
                Ok(()),
                "{tag} {func}: 0 Burn / park check"
            );
            assert!(
                !format!("{:?}", l.module).contains("Burn"),
                "{tag} {func}: zero Burn"
            );
            let p = recant_backend::compile(&c).expect("compiles");
            assert_eq!(
                p.program.machine.prog.len(),
                PISA_WORDS,
                "{tag} {func} words"
            );

            let half = 1i64 << (shift - 1);
            // Explicit zero-extended i16 bit-representation checks (-32768, -1, 0, 1, 32767).
            for (acc, want_u16) in [
                (i64::MIN, 0x8000u32),
                (-1i64 << shift, 0xffffu32),
                (0i64, 0x0000u32),
                (1i64 << shift, 0x0001u32),
                (i64::MAX - half, 0x7fffu32),
                (i64::MAX - half + 1, 0x8000u32),
                (i64::MAX, 0x8000u32),
            ] {
                assert_eq!(
                    forward_word(&l, acc),
                    want_u16,
                    "{tag} {func}({acc}) zero-extended i16 bits"
                );
            }

            let mut wrap_checked = 0usize;
            for acc in boundary_accs(shift) {
                let (lo, hi) = (acc as u32, (acc >> 32) as u32);
                let want = native_word(module, shift, acc);
                if acc.checked_add(half).is_none() {
                    assert_eq!(want, u32::from(i16::MIN as u16), "wraparound saturates low");
                    wrap_checked += 1;
                }
                check(&l, func, &[lo, hi], want, 64);
                let start = l.store(&[lo, hi]);
                let mut end = start.clone();
                end[l.outputs[0]] = want;
                let mut steps = 0usize;
                let fwd = p.run_seen(p.load(&start, EmuDir::Forward), 1_000_000, |_| steps += 1);
                assert_eq!(
                    fwd,
                    Outcome::Done(end.clone()),
                    "{tag} {func}({acc}) PISA-T"
                );
                assert_eq!(steps, PISA_WORDS, "{tag} {func}({acc}) steps");
                let back = p.run(p.load(&end, EmuDir::Backward), 1_000_000);
                assert_eq!(
                    back,
                    Outcome::Done(start),
                    "{tag} {func}({acc}) PISA-T back"
                );
            }
            assert!(
                wrap_checked >= 5,
                "{tag} {func} tested i64 wraparound inputs"
            );
        }
    }
}

#[test]
fn round_sat_near_misses_are_refused_and_mutants_disagree() {
    let ir = whole_dbg0();

    let misses = round_sat_ir::near_misses(ir);
    assert_eq!(misses.len(), 24);
    for m in &misses {
        let sym = round_sat_ir::symbol(ir, m.module, m.func);
        let whole = recant_lift::lift(&m.ir, &sym)
            .expect_err(&format!("near miss `{}` must be refused", m.what))
            .to_string();
        let named = match m.reading {
            Reading::Whole => whole,
            Reading::TwoWord => {
                assert!(whole.contains("type `i64`"), "{}: {whole}", m.what);
                recant_lift::two64::read(&m.ir, &sym)
                    .expect_err(&format!("two64 near miss `{}` must be refused", m.what))
                    .to_string()
            }
        };
        let want = m.expected(false);
        assert!(
            named.contains(want),
            "near miss `{}`: expected `{want}` in `{named}`",
            m.what
        );
    }

    let muts = round_sat_ir::mutants(ir);
    assert_eq!(muts.len(), 6);
    let probes = [
        0i64,
        8192,
        16384,
        32768,
        (32767i64 << 15) - 16384,
        (32768i64 << 15) - 16384,
        (-32768i64 << 15) - 16384,
    ];
    for m in &muts {
        let sym = round_sat_ir::symbol(ir, m.module, m.func);
        let shift = if m.module == "fir" { 15 } else { 14 };
        let orig = recant_lift::lift(ir, &sym).expect("orig lifts");
        let l = recant_lift::lift(&m.ir, &sym)
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        assert_eq!(
            (&l.inputs, &l.out_widths),
            (&orig.inputs, &orig.out_widths),
            "mutant `{}` keeps shape",
            m.what
        );
        let differs = probes.iter().any(|&acc| {
            let want = native_word(m.module, shift, acc);
            let got = forward_word(&l, acc);
            check(&l, m.what, &[acc as u32, (acc >> 32) as u32], got, 64);
            got != want
        });
        assert!(
            differs,
            "mutant `{}` must disagree with native {}::{}",
            m.what, m.module, m.func
        );
    }
}
