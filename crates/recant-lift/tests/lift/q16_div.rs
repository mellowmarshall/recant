//! Production `recant_workloads::q16::div` (#1224) on RV32IM LLVM IR from
//! the whole `recant-workloads` library (`opt-level=1`, `debuginfo=0`) and
//! `q16.rs` alone (`debuginfo=0` and `2`): it lifts (its `sdiv i128` a
//! 128-stage restoring division, `wide128_div`; its three-arm tagged slot
//! joined by `tag_join`), and runs bit-exact against the native function,
//! forward and backward, on R-MIR and on compiled PISA-T, with every
//! ancilla cleared and zero `Burn`, on the boundary vectors: `b` 0, 1,
//! -1, `i32::MIN`, `i32::MAX`; `a` 0, `i32::MIN`, `i32::MAX`; exact
//! half-up ties of positive and negative quotients; the overflow bounds.
//! The near misses are refused by name and the semantic IR mutants lift
//! and disagree with the native function.

use crate::key_gen_ir;
use crate::q16_div_ir;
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

/// `Result<i32, Q16Error>` from `[tag, err, ok]`, the inactive payload 0.
fn decode(ws: &[u32]) -> Result<i32, Q16Error> {
    match ws {
        [0, 0, v] => Ok(*v as i32),
        [1, e, 0] => Err(match e {
            0 => Q16Error::Overflow,
            1 => Q16Error::DivisionByZero,
            e => panic!("discriminant {e}"),
        }),
        other => panic!("not a Result<i32, Q16Error>: {other:?}"),
    }
}

/// The words `[tag, err, ok]` of `r` (`decode`'s inverse).
fn encode(r: Result<i32, Q16Error>) -> Vec<u32> {
    match r {
        Ok(v) => vec![0, 0, v as u32],
        Err(e) => vec![1, e as u32, 0],
    }
}

/// The boundary vectors `(a, b)` of `q16::div`.
fn cases() -> Vec<(i32, i32)> {
    let edges = [0, 1, -1, i32::MIN, i32::MAX];
    let mut v = Vec::new();
    for a in edges.into_iter().chain([ONE, -ONE, 12_345]) {
        for b in edges.into_iter().chain([2, -3, ONE, -ONE]) {
            v.push((a, b));
        }
    }
    // exact half-up ties: a * 2^16 / b = k + 1/2 (k >= 0 and k < 0)
    let half = 2 * ONE;
    v.extend([(1, half), (-1, half), (3, half), (-3, half), (1, -half)]);
    v.extend([(5, 4 * ONE), (-5, 4 * ONE), (7, -2 * ONE), (-7, -2 * ONE)]);
    // the overflow bounds: results i32::MAX, i32::MIN and one past each
    v.extend([
        (i32::MAX, ONE),
        (i32::MAX, ONE - 1),
        (i32::MIN, ONE),
        (i32::MIN, -ONE),
        (i32::MIN / 2, ONE / 2),
        (i32::MIN / 2, -(ONE / 2)),
        (i32::MAX / 2, ONE / 2),
        (1 << 15, 1),
        (-(1 << 15), 1),
        ((1 << 15) - 1, 1),
    ]);
    v
}

#[test]
fn q16_div_lifts_and_runs_bit_exact_on_both_engines() {
    let ir = ir();
    let l = lift_fn(ir, &q16_div_ir::div(ir));
    assert_eq!(l.inputs.len(), 2, "input words");
    assert_eq!(l.outputs.len(), 3, "result words");
    assert!(l.memory.is_none(), "pure scalar");
    assert!(l.unrolled.is_empty(), "no loop");
    assert!(!format!("{:?}", l.module).contains("Burn"), "zero Burn");
    let alone0 =
        q16_div_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let alone2 =
        q16_div_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    // the same program but for the compiler's names (`storemerge.i28.i`
    // in the crate, `.i31.i` in `q16.rs` alone at `debuginfo=2`)
    for other in [alone0, alone2] {
        let o = lift_fn(other, &q16_div_ir::div(other));
        assert_eq!(
            o.stats.llvm_instructions, l.stats.llvm_instructions,
            "alone"
        );
        assert_eq!(o.module.vars.len(), l.module.vars.len(), "alone");
        assert_eq!(o.module.procs.len(), l.module.procs.len(), "alone");
    }
    let c = l.checked().expect("checked");
    let p = recant_backend::compile(&c).expect("q16::div compiles");
    let mut kinds = [0usize; 3];
    for (a, b) in cases() {
        let got = decode(&run_words(&l, &c, Some(&p), &[a as u32, b as u32]));
        assert_eq!(got, q16::div(a, b), "q16::div({a}, {b})");
        kinds[match got {
            Ok(_) => 0,
            Err(Q16Error::Overflow) => 1,
            Err(_) => 2,
        }] += 1;
    }
    assert!(
        kinds.iter().all(|&k| k > 0),
        "Ok, Err(Overflow) and Err(DivisionByZero) runs: {kinds:?}"
    );
}

#[test]
fn q16_div_near_misses_are_refused_and_mutants_disagree() {
    let ir = ir();
    for m in q16_div_ir::near_misses(ir) {
        let mut e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        if m.lowered {
            e = recant_lift::wide128_arith::lowered(&m.ir, &m.read)
                .expect_err(m.what)
                .1;
        }
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }
    for m in q16_div_ir::mutants(ir) {
        let l = lift_fn(&m.ir, &m.sym);
        let c = l.checked().expect("mutant checked");
        let differs = [
            (1, 2 * ONE),
            (-1, 2 * ONE),
            (3 * ONE, -2 * ONE),
            (i32::MIN, ONE),
            (5, 0),
            (-7, 3),
        ]
        .iter()
        .any(|&(a, b)| run_words(&l, &c, None, &[a as u32, b as u32]) != encode(q16::div(a, b)));
        assert!(differs, "mutant `{}` must disagree with native", m.what);
    }
}
