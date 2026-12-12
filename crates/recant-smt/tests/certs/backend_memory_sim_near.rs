//! Near misses of the compiled code with memory and park flags, against
//! the simulation forms (#334). Each edited program is refused by the
//! structural check (its words no longer are its steps' instances), and
//! the simulation's query, which runs every word of a memory program by
//! the encoding (`sim_backend::backend_words`, `backend_back_words`),
//! refutes it; the real program proves.
//!
//! - #332's near misses: the guard `a ≤ msize`, an `EXCH` without its
//!   write-back, a `PARKZ` without its zero check, the frame below
//!   `msize`, a `TMem` outside a trap stub. (The second trap stub left out
//!   and double-fault (b) without `BURN w` change only a backward run of
//!   the program, which the whole-run `backend backward` refutes; the
//!   simulation forms state no backward run of the program.)
//! - The state at a stop (#334): `a += 1` moved above `wake b` and above
//!   `wake a`, above `a += b` with b parked, above a call whose callee
//!   stops, and a frame variable's update moved above a stopping `wake`
//!   in a 30-variable layout.
//! - The call stack moved below `msize`: refuted by `backend-sim` (the
//!   call site's base) and by the whole-run `backend` (the link word read
//!   back from the array is a term, and a `SWAPBR` of a term stops with
//!   `Unmodelled`, which the claim does not allow).
//! - A horizon that no `burn` statement made (a `BURN` of a zero temporary
//!   put in `wake b; a += 1`): `backend-back-sim` allows `THorizon` only at
//!   a `burn` statement's own `BURN`.
//! - A frame variable's update moved above a statement that swaps that
//!   word out and stops (`v29 += 1` above `v29 += v0`, v0 parked).
//! - The structural check's own holes: a `PARK` in an update's step, and a
//!   park on a register that holds the variable's word but is not its home.
//! - Not a near miss: `a += b + c` with c parked checks c before `ADD a,
//!   b` (#347), so both forms prove the real program.

use crate::backend_memory_near::{changed, lines, module, outcome, refuted};
use recant_backend::rules::Inst;
use recant_backend::{At, Compiled, Step, compile, compile_mem};
use recant_emu::isa::Reg;
use recant_mir::ir::Module;
use recant_mir::wf::{self, Checked};
use recant_smt::backend_cert;
use recant_smt::cert::Outcome;
use recant_smt::sim_backend::{backend, backend_back, backend_back_words, backend_words};

/// The module of the program text `src`.
pub fn parsed(src: &str) -> Module {
    let prog = recant_syntax::parse(src).expect("parses");
    recant_mir::lower::lower(&prog).expect("lowers")
}

/// The real program proves both simulation forms; the near miss is
/// refused by the structural check and refuted by the forward (or, with
/// `back`, the backward) simulation query.
fn near(c: &Checked, p: &Compiled, near: &Compiled, back: bool, what: &str) {
    for cert in [backend(c, p, what), backend_back(c, p, what)] {
        let cert = cert.expect("built");
        assert_eq!(outcome(&cert), Outcome::Proved, "{what}: the real code");
    }
    let refused = backend(c, near, what).err().map(|e| e.to_string());
    assert!(
        refused.is_some_and(|e| e.contains("structural check")),
        "{what}"
    );
    let q = match back {
        false => backend_words(c, near, what),
        true => backend_back_words(c, near, what),
    };
    refuted(&q.expect("built"));
}

/// The two instruction lines `a` and `b` of `asm` exchanged.
pub fn swapped(asm: &str, a: &str, b: &str) -> String {
    let swap = |l: &str| match l.trim() {
        t if t == a => l.replace(a, b),
        t if t == b => l.replace(b, a),
        _ => l.to_string(),
    };
    asm.lines().map(swap).collect::<Vec<_>>().join("\n") + "\n"
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_near_misses_of_332_are_refuted_by_the_simulation() {
    let m = module("parked_bounds.rc");
    let c = wf::check(&m).expect("checked");
    let p4 = compile_mem(&c, 4).expect("compiles");
    near(
        &c,
        &p4,
        &changed(&p4, &|a| lines(a, "SRLX r5, r2, 2", "SRLX r5, r2, 3")),
        false,
        "pow2 guard shift too large",
    );
    let stub4 = |a: &str| {
        a.replacen(
            "    SRLX r5, r2, 2\n",
            "    XORI r7, 0\n    SRLX r5, r2, 2\n",
            1,
        )
    };
    near(
        &c,
        &p4,
        &changed(&p4, &stub4),
        false,
        "pow2 TMem outside trap site",
    );
    let p5 = compile_mem(&c, 5).expect("compiles");
    near(
        &c,
        &p5,
        &changed(&p5, &|a| lines(a, "XORI r6, 5", "XORI r6, 6")),
        false,
        "guard a <= msize",
    );
    let stub5 = |a: &str| a.replacen("    XORI r6, 5\n", "    XORI r7, 0\n    XORI r6, 5\n", 1);
    near(&c, &p5, &changed(&p5, &stub5), false, "TMem outside a stub");
    let m = module("call_memory.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 3).expect("compiles");
    let wb = |a: &str| lines(a, "EXCH r3, [r2]", "MXOR r3, [r2]");
    near(&c, &p, &changed(&p, &wb), false, "exch without write-back");
    let m = module("call_park.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 0).expect("compiles");
    let z = |a: &str| lines(&lines(a, "PARKZ r3", "PARK r3"), "WAKEZ r3", "WAKE r3");
    near(&c, &p, &changed(&p, &z), false, "parkz without zero check");
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let src = format!(
        "{}\n\nprocedure main\n  v29 ^= m[1];\n  v0 += v29;\n  v29 ^= m[1];\n  v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1; v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1\n",
        vars.join(" ")
    );
    let m = parsed(&src);
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 2).expect("compiles");
    let frame = |a: &str| lines(a, "XORI r29, 11", "XORI r29, 0");
    near(&c, &p, &changed(&p, &frame), false, "frame below msize");
}

/// The code and steps of `msize` 5 under the layout of `msize` 4: every
/// word is its step's instance, but each guard is against 5. The
/// structural check refuses it (a guard against 5, not `msize` 4), and the
/// simulation refutes it (at `a` = 4 the access runs past the program's
/// memory).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_guard_against_another_size_is_refused_and_refuted() {
    let m = module("parked_bounds.rc");
    let c = wf::check(&m).expect("checked");
    let (p3, p4, p5, p8) = (
        compile_mem(&c, 3).expect("3"),
        compile_mem(&c, 4).expect("4"),
        compile_mem(&c, 5).expect("5"),
        compile_mem(&c, 8).expect("8"),
    );
    for (bad, layout, want, what) in [
        (
            p5,
            p4.layout,
            "a guard against 5, not msize 4",
            "near: a guard against msize 5",
        ),
        (
            p8,
            p4.layout,
            "a guard against 8, not msize 4",
            "near: a pow2 guard against msize 8",
        ),
        (
            p4,
            p3.layout,
            "a guard against 4, not msize 3",
            "near: a pow2 guard against msize 4 on 3",
        ),
    ] {
        let n = Compiled { layout, ..bad };
        let e = recant_smt::backend_struct::check(&c, &n)
            .err()
            .unwrap_or_default();
        assert!(e.contains(want), "{e}");
        refuted(&backend_words(&c, &n, what).expect("built"));
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_difference_in_memory_alone_is_refuted_by_the_simulation() {
    let m = parsed("t a\nprocedure main\n  burn t;\n  t <=> m[a]");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 4).expect("compiles");
    let exch_line = p
        .asm
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("EXCH r1, ["))
        .expect("EXCH line")
        .to_string();
    let mxor_line = exch_line.replacen("EXCH ", "MXOR ", 1);
    let mx = |a: &str| lines(a, &exch_line, &mxor_line);
    near(
        &c,
        &p,
        &changed(&p, &mx),
        false,
        "exch as mxor after a burn",
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn code_moved_above_a_stop_is_refuted_by_the_simulation() {
    for (src, a, b, what) in [
        (
            "a b\nprocedure main\n  wake b;\n  a += 1",
            "WAKE r2",
            "ADDI r1, 1",
            "above wake b",
        ),
        (
            "a b\nprocedure main\n  wake a;\n  a += 1",
            "WAKE r1",
            "ADDI r1, 1",
            "above wake a",
        ),
        (
            "a b\nprocedure main\n  park b;\n  a += b;\n  a += 1",
            "ADD r1, r2",
            "ADDI r1, 1",
            "above a += b, b parked",
        ),
        (
            "a b\nprocedure f\n  wake b\nprocedure main\n  call f;\n  a += 1",
            "ADDI r31, p0_entry - main_c0",
            "ADDI r1, 1",
            "above a call that stops",
        ),
    ] {
        let m = parsed(src);
        let c = wf::check(&m).expect("checked");
        let p = compile(&c).expect("compiles");
        near(&c, &p, &changed(&p, &|x| swapped(x, a, b)), false, what);
    }
    // a frame variable (v29, data word 9) updated above a stopping wake
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let pin = "v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1; v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1";
    let m = parsed(&format!(
        "{}\n\nprocedure main\n  wake v0;\n  v29 += 1;\n  {pin}\n",
        vars.join(" ")
    ));
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let moved = |a: &str| {
        let wake = "    WAKE r1\n";
        let upd = "    XORI r29, 9\n    EXCH r23, [r29]\n    ADDI r23, 1\n    EXCH r23, [r29]\n    XORI r29, 9\n";
        assert!(a.contains(wake) && a.contains(upd), "{a}");
        a.replace(upd, "").replace(wake, &format!("{upd}{wake}"))
    };
    near(
        &c,
        &p,
        &changed(&p, &moved),
        false,
        "frame update above wake",
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_call_stack_below_msize_is_refuted() {
    let m =
        parsed("x a t\nprocedure q\n  t <=> m[a]\nprocedure p\n  call q\nprocedure main\n  call p");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 3).expect("compiles");
    let low = |a: &str| {
        a.replace("    ADDI r30, 3\n", "")
            .replace("    ADDI r30, -3\n", "")
    };
    let n = changed(&p, &low);
    near(&c, &p, &n, false, "call stack below msize");
    let whole = backend_cert::backend(&c, &p, "nested calls with memory").expect("built");
    assert_eq!(outcome(&whole), Outcome::Proved, "the real code");
    refuted(&backend_cert::backend(&c, &n, "near: call stack below msize").expect("built"));
}

/// A `BURN r4` (a temporary holding 0) put after `main_b0_s1:` of `wake b;
/// a += 1`: a backward run stops with `THorizon` there, though no `burn`
/// statement ran.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_horizon_no_burn_made_is_refuted_by_the_simulation() {
    let m = parsed("a b\nprocedure main\n  wake b;\n  a += 1");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let burn = |a: &str| a.replace("main_b0_s1:\n", "main_b0_s1:\n    BURN r4\n");
    near(
        &c,
        &p,
        &changed(&p, &burn),
        true,
        "a BURN no burn statement made",
    );
}

/// 30 variables, `v29 += v0; v29 += 1; wake v1`, the `v29 += 1` code moved
/// above the `v29 += v0` code: with v0 parked, the stop is in a statement
/// that swaps v29's frame word out, and v29's word there is not the one
/// before the statement.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_update_moved_above_a_stop_that_swaps_its_word_out_is_refuted() {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let src = format!(
        "{}\n\nprocedure main\n  v29 += v0;\n  v29 += 1;\n  wake v1;\n  v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1; v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1\n",
        vars.join(" ")
    );
    let m = parsed(&src);
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    let moved = |a: &str| swapped(a, "ADD r23, r1", "ADDI r23, 1");
    near(
        &c,
        &p,
        &changed(&p, &moved),
        false,
        "update above a swapped-out stop",
    );
}

/// #347: a statement that stops does so before any effect. `a += b + c`
/// with c parked checks c (`XORI r3, 0`) before `ADD r1, r2`, so `a` at
/// the stop is the core's. Both simulation forms prove `park c; a += b +
/// c`, and `a += b + c; wake b`, whose run ends only with b parked at the
/// start (the claim's start flags are free, so a parked c, which stops
/// it, is covered too).
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_statement_that_stops_checks_its_operands_before_any_effect() {
    for src in [
        "a b c\nprocedure main\n  park c;\n  a += b + c",
        "a b c\nprocedure main\n  a += b + c;\n  wake b",
    ] {
        let m = parsed(src);
        let c = wf::check(&m).expect("checked");
        let p = compile(&c).expect("compiles");
        assert!(
            p.asm
                .contains("    XORI r3, 0\n    ADD r1, r2\n    ADD r1, r3\n"),
            "{}",
            p.asm
        );
        for cert in [backend(&c, &p, src), backend_back(&c, &p, src)] {
            let cert = cert.expect("built");
            assert_eq!(outcome(&cert), Outcome::Proved, "{src}");
        }
    }
}

/// `p` with the instances of statement `j` of `main`'s block 0 replaced by
/// `insts`, its code by theirs.
pub fn restepped(p: &Compiled, j: usize, insts: Vec<Inst>) -> Compiled {
    let at = p
        .steps
        .iter()
        .position(|s| s.block == 0 && s.at == At::Stmt(j) && s.target.prefix() == "main")
        .expect("the step");
    let text = |is: &[Inst]| -> Vec<String> {
        is.iter()
            .flat_map(|i| {
                let t = i.text().expect("an instance");
                t.lines()
                    .map(|l| format!("    {}", l.trim()))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let (old, new) = (text(&p.steps[at].insts), text(&insts));
    let label = format!("main_b0_s{j}:");
    let lines: Vec<&str> = p.asm.lines().collect();
    let k = lines.iter().position(|l| *l == label).expect("the label") + 1;
    assert_eq!(lines[k..k + old.len()].join("\n"), old.join("\n"));
    let mut out: Vec<String> = lines[..k].iter().map(|l| l.to_string()).collect();
    out.extend(new);
    out.extend(lines[k + old.len()..].iter().map(|l| l.to_string()));
    let asm = out.join("\n") + "\n";
    let mut steps = p.steps.clone();
    steps[at] = Step {
        insts,
        ..steps[at].clone()
    };
    Compiled {
        program: recant_emu::asm::assemble(&asm).expect("assembles"),
        asm,
        steps,
        ..p.clone()
    }
}

pub fn inst(rule: &str, regs: &[u32]) -> Inst {
    Inst {
        rule: rule.into(),
        regs: regs.iter().map(|r| Reg::from_bits(*r)).collect(),
        k: 0,
    }
}

/// `park b; a += 1` with a `PARK r2` in the update's step (its words are
/// the step's instances): no step but a memory or flag statement's may
/// have a memory or flag instance. And `park b` done on r5 (`SWAP r5, r2;
/// PARK r5; SWAP r5, r2`): the word parked is b's, but its flag is not on
/// b's home register, where the relation reads it.
#[test]
fn the_structural_check_refuses_a_flag_instance_out_of_place() {
    let m = parsed("a b\nprocedure main\n  park b;\n  a += 1");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    recant_smt::backend_struct::check(&c, &p).expect("the real code passes");
    let extra = restepped(&p, 1, vec![inst("park", &[2]), inst("addi", &[1])]);
    let e = recant_smt::backend_struct::check(&c, &extra)
        .err()
        .unwrap_or_default();
    assert!(e.contains("no memory or flag statement"), "{e}");
    let moved = restepped(
        &p,
        0,
        vec![
            inst("swap", &[5, 2]),
            inst("park", &[5]),
            inst("swap", &[5, 2]),
        ],
    );
    let e = recant_smt::backend_struct::check(&c, &moved)
        .err()
        .unwrap_or_default();
    assert!(e.contains("are not the statement's"), "{e}");
}

/// #490: computed addresses whose unsigned range reaches or exceeds `msize`
/// when their bounds guard is omitted.
/// 1. `32 + (a & 15)` has range `[32, 47]`: unguarded at `msize` 48, guarded
///    at `msize` 47; putting `msize` 48's unguarded code under `msize` 47's
///    layout is refused by `backend_struct` and refuted forward and backward.
/// 2. `(1 + (a & 3)) & (1 + (b & 7))` has operands in `[1, 4]` and `[1, 8]`,
///    whose four interval corners (`1&1=1`, `1&8=0`, `4&1=0`, `4&8=0`) are all
///    below `msize` 2, while interior `a = 2, b = 2` gives `3 & 3 = 3 >= 2`:
///    putting `msize` 5's unguarded code under `msize` 2's layout is refused
///    by `backend_struct` and refuted forward and backward.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_unguarded_computed_address_at_msize_one_too_small_is_refused_and_refuted() {
    use recant_smt::sim_backend::{backend_backward, backend_backward_words};
    for (src, safe_msize, small_msize, what) in [
        (
            "a x\nprocedure main\n  x ^= m[32 + (a & 15)]",
            48,
            47,
            "32 + (a & 15) at msize 47",
        ),
        (
            "a b x\nprocedure main\n  x ^= m[(1 + (a & 3)) & (1 + (b & 7))]",
            5,
            2,
            "non-monotonic bitwise and at msize 2",
        ),
        (
            "a b x\nprocedure main\n  x ^= m[5 - ((1 + (a & 1)) & (1 + (b & 1)))]",
            6,
            5,
            "and lower bound in sub at msize 5",
        ),
        (
            "a b x\nprocedure main\n  x ^= m[(3000000005 - (((a & 1) + 1500000000) << 1)) + (3000000005 - (((b & 1) + 1500000000) << 1))]",
            11,
            10,
            "sum constant wrap +2^32 at msize 10",
        ),
        (
            "a b x\nprocedure main\n  x ^= m[((((a & 1) + 1500000000) << 1) - 2999999995) + ((((b & 1) + 1500000000) << 1) - 2999999995)]",
            15,
            14,
            "sum constant wrap -2*2^32 at msize 14",
        ),
    ] {
        let m = parsed(src);
        let c = wf::check(&m).expect("checked");
        let p_safe = compile_mem(&c, safe_msize).expect("safe msize compiles");
        let p_small = compile_mem(&c, small_msize).expect("small msize compiles");
        assert!(
            p_safe.stubs().is_empty(),
            "{what}: unguarded at {safe_msize}"
        );
        assert!(
            !p_small.stubs().is_empty(),
            "{what}: guarded at {small_msize}"
        );
        for (tag, p) in [("safe", &p_safe), ("small", &p_small)] {
            for cert in [
                backend(&c, p, what),
                backend_back(&c, p, what),
                backend_backward(&c, p, what),
            ] {
                assert_eq!(
                    outcome(&cert.expect("built")),
                    Outcome::Proved,
                    "{what} ({tag})"
                );
            }
        }
        let stripped = Compiled {
            layout: p_small.layout,
            ..p_safe
        };
        let err = recant_smt::backend_struct::check(&c, &stripped)
            .err()
            .unwrap_or_default();
        assert!(err.contains("not proven below msize"), "{what}: {err}");
        refuted(&backend_words(&c, &stripped, what).expect("words built"));
        refuted(&backend_backward_words(&c, &stripped, what).expect("backward words built"));
    }
}
