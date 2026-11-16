//! Low-word `i64` values (#488, `recant_lift::low64`): the real program
//! `quant::rounding_divide_by_pot` (`shl i64 -1, (zext %exponent)` cut to
//! `i32`), both copies (the workloads crate and the kernels fixture, one
//! source), lifted and run on the R-MIR interpreter and the backend's
//! emulator, forward and backward, against the workload's own function
//! over its whole precondition (`exponent` 0 to 31), and on core.bend; the
//! rule table's 64-bit `shl` word against the low word of the shift; and
//! the near misses (rustc's IR with one line changed), each refused by
//! name. The checker's twins are in recant-smt's `tests/certs/low64.rs`.

#[path = "support/edit.rs"]
mod edit;
#[path = "support/low64_ir.rs"]
mod low64_ir;
#[allow(dead_code)] // the fixture's other helpers serve kernels.rs
mod support;

use edit::edited;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::llvm::Bin;
use recant_lift::ops::{self, Arg};
use recant_lift::{Error, Lifted};
use recant_lift_kernels::quant;
use recant_syntax::ast::{BinOp, Expr, ExprKind, ShiftOp, StmtKind, UpdateOp};
use std::collections::HashMap;
use std::path::Path;
use support::{check, ir, words};

/// The workloads crate's `quant` module alone, compiled as the crate
/// `workloads` (its IR is the workloads crate's for this function).
fn workloads_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("workloads-quant-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let quant = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../recant-workloads/src/quant.rs")
            .canonicalize()
            .expect("quant.rs");
        let src = dir.join("lib.rs");
        let root =
            format!("#![no_std]\nextern crate alloc;\n#[path = {quant:?}]\npub mod quant;\n");
        std::fs::write(&src, root).expect("write the crate root");
        let text = ir::compile_crate_host(src.to_str().expect("utf8"), "workloads", 0);
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

const RDP: &str = "quant::rounding_divide_by_pot";

/// Both copies of the real program: the IR and the path.
fn copies() -> [(&'static str, String); 2] {
    [
        (ir::ir_host(), format!("kernels::{RDP}")),
        (workloads_ir(), format!("workloads::{RDP}")),
    ]
}

fn refusal(ir: &str, path: &str) -> String {
    match recant_lift::lift(ir, path) {
        Err(Error::Unsupported { construct, .. }) => construct,
        Err(e) => panic!("{path}: not an unsupported construct: {e}"),
        Ok(_) => panic!("{path}: lifted"),
    }
}

/// The real program lifts with its one guarded panic (`exponent < 32`),
/// and on the interpreter and the emulator it equals the workload's
/// function at every exponent of its precondition and 40 words of `x`
/// (edges first), forward, and backward from each end.
#[test]
fn rounding_divide_by_pot_runs_on_the_interpreter_and_the_emulator() {
    for (ir, path) in copies() {
        let l: Lifted = recant_lift::lift(ir, &path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(l.panics.len(), 1, "{path}: the exponent guard");
        assert_eq!(l.inputs, [32, 32], "{path}");
        let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
        let mut runs = 0;
        for x in words(40, 488) {
            for e in 0..32u32 {
                let want = quant::rounding_divide_by_pot(x as i32, e as i32) as u32;
                check(&l, &path, &[x, e], want, 64);
                let start = l.store(&[x, e]);
                let mut end = start.clone();
                end[l.outputs[0]] = want;
                let fwd = c.run(c.load(&start, EmuDir::Forward), 1_000_000);
                assert_eq!(fwd, Outcome::Done(end.clone()), "{path}({x:#x}, {e})");
                let back = c.run(c.load(&end, EmuDir::Backward), 1_000_000);
                assert_eq!(back, Outcome::Done(start), "{path}({x:#x}, {e}) backward");
                runs += 1;
            }
        }
        assert_eq!(runs, 40 * 32);
    }
}

/// The program on core.bend's `exec` (Bend 2): from each start forward
/// (then backward from its outcome) and backward from the golden end, the
/// same stores as the interpreter. Run it with `cargo test -p recant-lift
/// --test low64 -- --ignored core_bend`.
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn rounding_divide_by_pot_runs_on_core_bend() {
    use recant_syntax::corebend::{Exec, exec_all};
    use recant_syntax::runs::Outcome as Core;
    let (ir, path) = &copies()[1];
    let l = recant_lift::lift(ir, path).expect("lifts");
    let t = recant_syntax::lower::lower(&l.program).expect("core terms");
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    for (x, e) in [
        (0xdead_beef, 0),
        (0x8000_0001, 31),
        (0x7fff_ffff, 16),
        (5, 1),
    ] {
        let r = quant::rounding_divide_by_pot(x as i32, e as i32) as u32;
        let start = l.store(&[x, e]);
        let mut end = start.clone();
        end[l.outputs[0]] = r;
        let mk = |inverse: bool, and_back: bool, s: &[u32]| Exec {
            procs: t.procs.clone(),
            prog: t.prog.clone(),
            inverse,
            and_back,
            fuel: recant_lift::FUEL,
            budget: 64,
            start: s.to_vec(),
            vars: t.vars,
        };
        execs.push(mk(false, true, &start));
        execs.push(mk(true, false, &end));
        want.push(vec![Core::Ok(end), Core::Ok(start.clone())]);
        want.push(vec![Core::Ok(start)]);
    }
    let core = include_str!("../../../spec/core/core.bend");
    let got = exec_all(core, &execs, "recant-lift-low64").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
}

/// A word of a template expression, each variable from `env`.
fn value(e: &Expr, env: &HashMap<String, u32>) -> u32 {
    match &e.kind {
        ExprKind::Lit(v) => *v,
        ExprKind::Var(n) => env.get(&n.text).copied().unwrap_or(0),
        ExprKind::Not(a) => u32::from(value(a, env) == 0),
        ExprKind::Shift(ShiftOp::Left, a, k) => value(a, env).checked_shl(*k).unwrap_or(0),
        ExprKind::Shift(ShiftOp::Right, a, k) => value(a, env).checked_shr(*k).unwrap_or(0),
        ExprKind::Bin(op, a, b) => {
            let (a, b) = (value(a, env), value(b, env));
            match op {
                BinOp::Mul => a.wrapping_mul(b),
                BinOp::Lt => u32::from(a < b),
                BinOp::And => a & b,
                BinOp::Sub => a.wrapping_sub(b),
                op => panic!("no word for {op:?}"),
            }
        }
    }
}

/// `t` after the shift steps of `a << n` at width `w`, both words 0
/// before (R-MIR: a rotation turns by the low five bits).
fn shl_word(w: u32, a: u32, n: u32) -> u32 {
    let (va, vn) = (ops::var("a"), ops::var("n"));
    let steps = recant_lift::rules::shift_steps(
        Bin::Shl,
        w,
        &Arg { e: va, k: None },
        &Arg { e: vn, k: None },
        "m",
        "t",
    );
    let mut env = HashMap::from([("a".to_string(), a), ("n".to_string(), n)]);
    for s in &steps {
        let StmtKind::Update { op, x, e } = &s.kind else {
            panic!("a shift step is an update");
        };
        let k = value(e, &env);
        let v = env.entry(x.text.clone()).or_insert(0);
        *v = match op {
            UpdateOp::Xor => *v ^ k,
            UpdateOp::Rotl => v.rotate_left(k & 31),
            op => panic!("no step {op:?}"),
        };
    }
    env["t"]
}

/// The table's 64-bit `shl` steps give the low word of the 64-bit shift at
/// every amount below 64 (LLVM: 64 and up are poison), the run-time check
/// of what recant-smt's lemma proves; the 32-bit steps (the near miss of
/// the rule) differ at every amount from 32 to 63.
#[test]
fn the_64_bit_shl_steps_give_the_low_word_of_the_shift() {
    let ws = words(24, 64);
    for n in 0..64u32 {
        let low = |a: u32| (u64::from(a) << n) as u32;
        for &a in &ws {
            assert_eq!(shl_word(64, a, n), low(a), "{a:#x} << {n}");
        }
        let differs = ws.iter().any(|&a| shl_word(32, a, n) != low(a));
        assert_eq!(differs, n >= 32, "the 32-bit steps at {n}");
    }
}

/// The near misses, rustc's IR with one line changed (each refusal keeps
/// the first reading's `type `i64``, then the low-word check's reason):
/// the high word read (`lshr`), an `i64` `add`, and `fix16_div`'s loop
/// shift `%3 = shl i32 %bit, 1` as its low-word `i64` steps in the loop.
/// A 64-bit value read by a 32-bit `xor` is IR that LLVM rejects: since
/// #566 the gate's name table refuses it first (the low-word check's rule
/// of a value read outside `shl i64` or `trunc` stays behind it as that
/// reading's own condition). The real program lifts.
#[test]
fn near_misses_of_the_low_word_form_are_refused() {
    let (ir, path) = &copies()[1];
    let at = "rounding_divide_by_pot";
    let shl = "%notmask = shl nsw i64 -1, %1";
    for (old, new, why) in [
        (shl, "%notmask = lshr i64 -1, %1", None),
        (
            shl,
            "%notmask = add i64 -1, %1",
            Some("64-bit instruction `%notmask`"),
        ),
    ] {
        let c = refusal(&edited(ir, at, old, new), path);
        assert!(c.starts_with("type `i64`"), "{new}: {c}");
        match why {
            Some(w) => assert!(c.contains(w), "{w:?} not in {c:?}"),
            None => assert!(!c.contains("low-word"), "{new}: {c}"),
        }
    }
    let xor = edited(
        ir,
        at,
        "%mask = xor i32 %2, -1",
        "%mask = xor i32 %notmask, -1",
    );
    let c = refusal(&xor, path);
    assert!(c.contains("a local name used at another type than its definition's: `%notmask` is `i64`, used as `i32`"), "{c}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../recant-lift-suite/src/lib.rs");
    let suite = &ir::compile_crate_host(root.to_str().expect("utf8"), "suite", 0);
    let low = "%w3 = zext i32 %bit.sroa.0.031 to i64\n  %s3 = shl i64 %w3, 1\n  %3 = trunc i64 %s3 to i32";
    let looped = edited(suite, "fix16_div", "%3 = shl i32 %bit.sroa.0.031, 1", low);
    let c = refusal(&looped, "suite::arith::fix16_div");
    assert!(
        c.contains("a loop in a function with a 64-bit value"),
        "{c}"
    );
    assert!(recant_lift::lift(suite, "suite::arith::fix16_div").is_ok());
    assert!(recant_lift::lift(ir, path).is_ok());
}

/// The near misses that reach the phi checks, which both readers name: a
/// 64-bit phi (a diamond on the guard); a 64-bit value into an `i32` phi
/// is IR that LLVM rejects, which since #566 the gate's name table
/// refuses first. An `i64` parameter (the shift amount) is refused as the lifter
/// reads the signature (`type i64`), so its low-word check of a parameter,
/// and of a return word, is not reached; the checker's is
/// (`tests/certs/low64.rs`).
#[test]
fn near_misses_of_the_phi_and_parameter_checks_are_refused() {
    let (ir, path) = &copies()[1];
    let [phi64, phi32, param] = low64_ir::phi_and_param(ir);
    let c = refusal(&phi64.1, path);
    assert!(c.contains("64-bit `phi` `%notmask`"), "{}: {c}", phi64.0);
    let c = refusal(&phi32.1, path);
    assert!(c.contains("a local name used at another type than its definition's: `%notmask` is `i64`, used as `i32`"), "{}: {c}", phi32.0);
    let c = refusal(&param.1, path);
    assert!(
        c.starts_with("type `i64`") && !c.contains("low-word"),
        "{}: {c}",
        param.0
    );
    // `%""` is no name of the alphabet: the gate refuses it by name (#509)
    let e = recant_lift::lift(&low64_ir::unnamed(ir), path).expect_err("unnamed");
    assert!(
        e.to_string()
            .contains("a name outside [-$._A-Za-z0-9]: `%\"\"`"),
        "{e}"
    );
}
