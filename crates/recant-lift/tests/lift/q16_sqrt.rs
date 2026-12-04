//! Production `recant_workloads::q16::sqrt_round` (with `q16::isqrt`
//! inlined) and `recant_workloads::q16::sqrt` (#1211) on RV32IM LLVM IR
//! from the whole `recant-workloads` library (`opt-level=1`,
//! `debuginfo=0`) and `q16.rs` alone (`debuginfo=0` and `2`): both lift,
//! their four-word loops unrolled 65 times each (`bound_wide`), and run
//! bit-exact against the native functions, forward and backward, on R-MIR
//! and on compiled PISA-T, with every ancilla cleared and zero `Burn`, on
//! the boundary vectors of the integer square root (perfect squares `k^2`
//! and their neighbours `k^2 - 1`, `k^2 + k`, `k^2 + k + 1`, where the
//! rounding turns, for small, 32-bit and 64-bit `k`). The near misses are
//! refused by name and the semantic IR mutants lift and disagree with the
//! native functions.

use crate::key_gen_ir;
use crate::q16_sqrt_ir;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::q16::{self, ONE, Q16Error};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lift_fn(ir: &str, sym: &str) -> Lifted {
    recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("{sym}: {e}"))
}

/// The result words of `l` on `inputs`, checked: R-MIR backward restores
/// the start, the inputs stay, every ancilla ends 0, and (with `pisa`)
/// PISA-T runs both ways to the same stores.
fn run_words(l: &Lifted, c: &Checked, pisa: Option<&Compiled>, inputs: &[u32]) -> Vec<u32> {
    let start = l.store(inputs);
    let end = run(c, Dir::Forward, l.fuel(), 64, &start).expect("R-MIR forward");
    assert_eq!(
        run(c, Dir::Backward, l.fuel(), 64, &end),
        Ok(start.clone()),
        "R-MIR backward"
    );
    assert_eq!(&end[..inputs.len()], inputs, "inputs unchanged");
    for (k, w) in end.iter().enumerate().skip(inputs.len()) {
        assert!(l.outputs.contains(&k) || *w == 0, "ancilla {k} cleared");
    }
    if let Some(p) = pisa {
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match p.run(p.load(from, dir), 50_000_000) {
                Outcome::Done(got) => assert_eq!(&got, to, "PISA-T {dir:?}"),
                other => panic!("PISA-T {dir:?}: {other:?}"),
            }
        }
    }
    l.outputs.iter().map(|&k| end[k]).collect()
}

fn words(v: u128) -> [u32; 4] {
    [
        v as u32,
        (v >> 32) as u32,
        (v >> 64) as u32,
        (v >> 96) as u32,
    ]
}

fn value(ws: &[u32]) -> u128 {
    ws.iter()
        .enumerate()
        .fold(0, |a, (k, &w)| a | (u128::from(w) << (32 * k)))
}

/// `Result<i32, Q16Error>` from `[tag, err, ok]`, the inactive payload 0.
fn decode(ws: &[u32]) -> Result<i32, Q16Error> {
    match ws {
        [0, 0, v] => Ok(*v as i32),
        [1, e, 0] => Err(match e {
            0 => Q16Error::Overflow,
            1 => Q16Error::DivisionByZero,
            2 => Q16Error::NotPositiveDefinite,
            e => panic!("discriminant {e}"),
        }),
        other => panic!("not a Result<i32, Q16Error>: {other:?}"),
    }
}

/// The boundary vectors of `sqrt_round`.
fn round_cases() -> Vec<u128> {
    let mut v = vec![
        0,
        1,
        2,
        3,
        4,
        ONE as u128,
        4 * ONE as u128,
        i32::MAX as u128,
        u128::MAX,
        u128::MAX - 1,
        (1 << 64) - 1,
        1 << 64,
        (1 << 64) + 1,
        1 << 126,
        (1 << 127) + 12_345,
    ];
    for k in [
        2u128,
        3,
        181,
        46_341,
        0xffff_ffff,
        0x1_0000_0001,
        0xffff_ffff_ffff_ffff,
    ] {
        v.extend([k * k, k * k - 1, k * k + k, k * k + k + 1]);
    }
    v
}

/// The boundary vectors of `sqrt`.
fn sqrt_cases() -> Vec<i32> {
    let mut v = vec![
        0,
        1,
        2,
        3,
        4,
        i32::MAX,
        i32::MIN,
        -1,
        -65_536,
        ONE,
        4 * ONE,
        ONE / 4,
        ONE - 1,
        ONE + 1,
    ];
    // a << 16 = k^2 and its neighbours, for `a` within `i32`
    for k in [256i64, 1_000, 46_340] {
        let a = (k * k) >> 16;
        v.extend([a, a - 1, a + 1].map(|x| x as i32));
    }
    v
}

#[test]
fn q16_sqrt_round_and_sqrt_lift_and_run_bit_exact_on_both_engines() {
    let ir = ir();
    let alone0 =
        q16_sqrt_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let alone2 =
        q16_sqrt_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let lr = lift_fn(ir, &q16_sqrt_ir::sqrt_round(ir));
    let ls = lift_fn(ir, &q16_sqrt_ir::sqrt(ir));
    for (name, l, ins, outs) in [("q16::sqrt_round", &lr, 4, 4), ("q16::sqrt", &ls, 1, 3)] {
        assert_eq!(l.inputs.len(), ins, "{name} input words");
        assert_eq!(l.outputs.len(), outs, "{name} result words");
        assert!(l.memory.is_none(), "{name} pure scalar");
        assert!(
            !format!("{:?}", l.module).contains("Burn"),
            "{name} zero Burn"
        );
        let times: Vec<usize> = l.unrolled.iter().map(|u| u.times).collect();
        assert_eq!(
            times,
            [65, 65],
            "{name}: both four-word loops unrolled 65 times"
        );
        assert!(l.stats.llvm_instructions < recant_lift::embed::MAX_UNROLLED_WIDE);
        for other in [alone0, alone2] {
            let sym = match outs {
                4 => q16_sqrt_ir::sqrt_round(other),
                _ => q16_sqrt_ir::sqrt(other),
            };
            let o = lift_fn(other, &sym);
            assert_eq!(
                o.stats.llvm_instructions, l.stats.llvm_instructions,
                "{name} alone"
            );
            assert_eq!(o.unrolled, l.unrolled, "{name} alone: the same unrolling");
            assert_eq!(
                format!("{:?}", o.module),
                format!("{:?}", l.module),
                "{name} alone"
            );
        }
    }
    let (cr, cs) = (
        lr.checked().expect("checked"),
        ls.checked().expect("checked"),
    );
    let pr = recant_backend::compile(&cr).expect("sqrt_round compiles");
    let ps = recant_backend::compile(&cs).expect("sqrt compiles");
    for v in round_cases() {
        let got = value(&run_words(&lr, &cr, Some(&pr), &words(v)));
        assert_eq!(got, q16::sqrt_round(v), "q16::sqrt_round({v})");
    }
    let mut kinds = [0usize; 2];
    for a in sqrt_cases() {
        let got = decode(&run_words(&ls, &cs, Some(&ps), &[a as u32]));
        assert_eq!(got, q16::sqrt(a), "q16::sqrt({a})");
        kinds[usize::from(got.is_err())] += 1;
    }
    assert!(
        kinds.iter().all(|&k| k > 0),
        "both Ok and Err(NotPositiveDefinite) runs"
    );
}

#[test]
fn q16_sqrt_near_misses_are_refused_and_mutants_disagree() {
    let ir = ir();
    for m in q16_sqrt_ir::near_misses(ir) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
        // the lifter alone refuses a loop it cannot bound
        assert_eq!(m.both, !m.names.contains("trip-count bound"), "{}", m.what);
    }
    for m in q16_sqrt_ir::mutants(ir) {
        let l = lift_fn(&m.ir, &m.sym);
        let c = l.checked().expect("mutant checked");
        let differs = match m.fn_name {
            "q16::sqrt_round" => [2u128, 6, 1 << 64, 12_345_678_901]
                .iter()
                .any(|&v| value(&run_words(&l, &c, None, &words(v))) != q16::sqrt_round(v)),
            "q16::sqrt" => [-1i32, 2 * ONE, 3]
                .iter()
                .any(|&a| decode(&run_words(&l, &c, None, &[a as u32])) != q16::sqrt(a)),
            other => panic!("{other}"),
        };
        assert!(differs, "mutant `{}` must disagree with native", m.what);
    }
}
