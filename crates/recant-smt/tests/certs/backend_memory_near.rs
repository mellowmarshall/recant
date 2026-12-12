//! Near misses of the compiled code with memory and park flags (#332),
//! each refuted by the backend certificates: the code the backend emits
//! for a memory example, changed in one place and assembled again.
//!
//! - the bounds guard off by one (`a ≤ msize`: `msize + 1` built in `m`);
//! - the second trap stub left out (the backward run's check before the
//!   access): the forward claim still proves, the backward one is refuted;
//! - `EXCH` without its write-back (`MXOR`: the word is read, the memory
//!   not written);
//! - `PARKZ` without its zero check (`PARK`, and `WAKE` for its `WAKEZ`, so
//!   the modes still agree);
//! - the frame below `msize` (a spill slot moved into the program's
//!   memory). A call stack moved there is refused rather than refuted: the
//!   link word read back from the array is a term, and the encoding takes a
//!   `SWAPBR` of a constant only;
//! - a `TMem` outside a trap stub (an instruction put before the guard, so
//!   the stubs' recorded positions miss the trapping `EXCH`): `SMem` is a
//!   `TMem` on a stub only;
//! - double-fault (b) without its `BURN w` (`burn a; wake a`): a backward
//!   run meets `BURN a` with `a` parked and stops with `TPark` where the
//!   core stops with `SHorizon`; the backward claim refutes it;
//! - and, on the encoding itself, an access at a term address between
//!   `msize` and the physical end stops with `Unmodelled` and reads no
//!   array word.

use crate::support::{memory_examples, prove, solved, z3};
use recant_backend::{Compiled, compile, compile_mem};
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::backend_cert::{backend, backend_back, backend_backward};
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::pisa::{self, Image, Mach, Why};
use recant_smt::pisa_state::Data;
use recant_smt::pisa_word::{Val, Words};
use recant_smt::smtlib::{Script, Sort, and, eq, lit};

/// The memory example `file`'s module.
pub fn module(file: &str) -> recant_mir::ir::Module {
    memory_examples()
        .into_iter()
        .find(|e| e.file == file)
        .unwrap_or_else(|| panic!("{file}"))
        .module
}

/// `p` with its assembly text changed by `edit` and assembled again.
pub fn changed(p: &Compiled, edit: &dyn Fn(&str) -> String) -> Compiled {
    let asm = edit(&p.asm);
    assert_ne!(asm, p.asm, "the edit changes the code");
    let program = recant_emu::asm::assemble(&asm).expect("assembles");
    Compiled {
        asm,
        program,
        ..p.clone()
    }
}

/// Each line of `asm` that is `from` replaced by `to`.
pub fn lines(asm: &str, from: &str, to: &str) -> String {
    asm.lines()
        .map(|l| match l.trim() == from {
            true => format!("    {to}"),
            false => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

pub fn outcome(c: &Certificate) -> Outcome {
    prove(&z3(), c)
        .unwrap_or_else(|e| panic!("{}: {e}", c.name))
        .outcome
}

pub fn refuted(c: &Certificate) {
    let o = outcome(c);
    assert!(matches!(o, Outcome::Refuted(_)), "{}: {o:?}", c.name);
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_guard_off_by_one_is_refuted() {
    let m = module("parked_bounds.rc");
    let c = wf::check(&m).expect("checked");
    let p4 = compile_mem(&c, 4).expect("compiles");
    let near4 = changed(&p4, &|a| lines(a, "SRLX r5, r2, 2", "SRLX r5, r2, 3"));
    refuted(&backend(&c, &near4, "near: pow2 guard shift too large").expect("built"));
    let p5 = compile_mem(&c, 5).expect("compiles");
    let near5 = changed(&p5, &|a| lines(a, "XORI r6, 5", "XORI r6, 6"));
    refuted(&backend(&c, &near5, "near: guard a <= msize").expect("built"));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_missing_backward_stub_is_refuted() {
    let m = module("parked_bounds.rc");
    let c = wf::check(&m).expect("checked");
    let p5 = compile_mem(&c, 5).expect("compiles");
    let near5 = changed(&p5, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        let at = ls
            .iter()
            .position(|l| l.trim() == "MXOR r1, [r2]")
            .expect("the access");
        let mut out: Vec<&str> = ls[..=at].to_vec();
        out.extend(&ls[at + 6..]);
        out.join("\n") + "\n"
    });
    let fwd5 = backend(&c, &near5, "near: no backward stub").expect("built");
    assert_eq!(outcome(&fwd5), Outcome::Proved, "the forward claim holds");
    refuted(&backend_backward(&c, &near5, "near: no backward stub").expect("built"));

    let p1 = compile_mem(&c, 1).expect("compiles");
    let near1 = changed(&p1, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        let at = ls
            .iter()
            .position(|l| l.trim() == "MXOR r1, [r6]")
            .expect("the access");
        assert_eq!(ls[at + 1].trim(), "ORX r6, r2, r5");
        let mut out: Vec<&str> = ls[..=at].to_vec();
        out.extend(&ls[at + 2..]);
        out.join("\n") + "\n"
    });
    let fwd1 = backend(&c, &near1, "near: pow2 msize 1 missing trailing ORX").expect("built");
    assert_eq!(outcome(&fwd1), Outcome::Proved, "forward msize 1 holds");
    refuted(
        &backend_backward(&c, &near1, "near: pow2 msize 1 missing trailing ORX").expect("built"),
    );
}

/// `MXOR` for the exchange of `t` with `m[a]`: `t` gets the word, the
/// memory keeps it.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_exch_without_write_back_is_refuted() {
    let m = module("call_memory.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 3).expect("compiles");
    let near = changed(&p, &|a| lines(a, "EXCH r3, [r2]", "MXOR r3, [r2]"));
    refuted(&backend(&c, &near, "near: exch without write-back").expect("built"));
}

/// `PARK` for `PARKZ` (and `WAKE` for `WAKEZ`): a nonzero `c` is parked
/// where the core stops with `SNull`.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_parkz_without_its_zero_check_is_refuted() {
    let m = module("call_park.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 0).expect("compiles");
    let near = changed(&p, &|a| {
        lines(&lines(a, "PARKZ r3", "PARK r3"), "WAKEZ r3", "WAKE r3")
    });
    refuted(&backend(&c, &near, "near: parkz without zero check").expect("built"));
}

/// The spill frame below `msize`: `v29`'s spill slot (data word 11, past
/// the program's two words) moved to word 0, so the spill moves read and
/// write the program's memory.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_frame_below_msize_is_refuted() {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let pin = "v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1; v0 += v1; v0 -= v1; v2 += v3; v2 -= v3; v4 += v5; v4 -= v5; v6 += v7; v6 -= v7; v8 += v9; v8 -= v9; v10 += v11; v10 -= v11; v12 += v13; v12 -= v13; v14 += v15; v14 -= v15; v16 += v17; v16 -= v17; v18 += v19; v18 -= v19; v20 += 1; v20 -= 1";
    let src = format!(
        "{}\n\nprocedure main\n  v29 ^= m[1];\n  v0 += v29;\n  v29 ^= m[1];\n  {pin}\n",
        vars.join(" ")
    );
    let prog = recant_syntax::parse(&src).expect("parses");
    let m = recant_mir::lower::lower(&prog).expect("lowers");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 2).expect("compiles");
    assert!(p.asm.contains("XORI r29, 11"), "v29 is spilled to word 11");
    let good = backend(&c, &p, "a spilled variable with memory").expect("built");
    assert_eq!(outcome(&good), Outcome::Proved, "the real code proves");
    let near = changed(&p, &|a| lines(a, "XORI r29, 11", "XORI r29, 0"));
    refuted(&backend(&c, &near, "near: frame below msize").expect("built"));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_tmem_outside_a_trap_stub_is_refuted() {
    let m = module("parked_bounds.rc");
    let c = wf::check(&m).expect("checked");
    let p4 = compile_mem(&c, 4).expect("compiles");
    let near4 = changed(&p4, &|a| {
        a.replacen(
            "    SRLX r5, r2, 2\n",
            "    XORI r7, 0\n    SRLX r5, r2, 2\n",
            1,
        )
    });
    refuted(&backend(&c, &near4, "near: pow2 TMem outside a trap site").expect("built"));
    let p5 = compile_mem(&c, 5).expect("compiles");
    let near5 = changed(&p5, &|a| {
        a.replacen("    XORI r6, 5\n", "    XORI r7, 0\n    XORI r6, 5\n", 1)
    });
    refuted(&backend(&c, &near5, "near: TMem outside a stub").expect("built"));
}

/// Double-fault (b): without `BURN w`, a backward run meets `BURN a` with
/// `a` parked (the inverse of `wake a` parks it): `TPark`, where the core's
/// inverse of `burn` stops with `SHorizon`. The real code proves.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn double_fault_b_without_its_second_burn_is_refuted() {
    let prog = recant_syntax::parse("a b\nprocedure main\n  burn a;\n  wake a").expect("parses");
    let m = recant_mir::lower::lower(&prog).expect("lowers");
    let c = wf::check(&m).expect("checked");
    let p = compile(&c).expect("compiles");
    assert!(p.asm.contains("    BURN r1\n    BURN r4\n"), "{}", p.asm);
    for cert in [
        backend(&c, &p, "double fault (b)"),
        backend_backward(&c, &p, "double fault (b)"),
        backend_back(&p, "double fault (b)"),
    ] {
        let cert = cert.expect("built");
        assert_eq!(outcome(&cert), Outcome::Proved, "{}", cert.name);
    }
    let near = changed(&p, &|a| a.replace("    BURN r4\n", ""));
    refuted(&backend_backward(&c, &near, "near: double fault (b), no BURN w").expect("built"));
}

/// The encoding of an access at a term address `a`, the program's memory 4
/// words of 8: at `a` = 4 (`msize`), 5 and 7 it stops with `Unmodelled`
/// (the array is not read: no path runs on), at 3 it reads the array and
/// halts, at 8 (the physical end) and 9 it stops with `TMem`; at each
/// address the other two outcomes' guards are false.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_access_between_msize_and_the_physical_end_is_unmodelled() {
    let prog = recant_emu::asm::assemble("    MXOR r1, [r2]\n    HALT\n").expect("assembles");
    let mut s = Script::new();
    let a = s.declare("a", Sort::Bv(32));
    let array = s.declare("arr", Sort::Mem);
    let mut w = Words::new(&mut s);
    let mut regs = vec![Val::C(0); 32];
    regs[2] = Val::T(a.clone());
    let mut m = Mach::new(0, regs);
    m.data = Some(Data { array, size: 4 });
    let img = Image {
        prog: &prog.machine.prog,
        mem: 8,
        free: &[],
    };
    let stops =
        pisa::run(&mut w, img, Dir::Forward, vec![("true".to_string(), m)]).expect("encoded");
    let guard = |why: Why| {
        let g: Vec<String> = stops
            .iter()
            .filter(|t| t.why == why)
            .map(|t| t.guard.clone())
            .collect();
        assert_eq!(g.len(), 1, "one {why:?} stop");
        g[0].clone()
    };
    let (unmodelled, mem, halt) = (guard(Why::Unmodelled), guard(Why::TMem), guard(Why::THalt));
    // at each address its outcome's guard holds and the other two do not,
    // at the edges too: 4 is msize, 8 the physical end
    let all = [&halt, &unmodelled, &mem];
    let mut q = s.text().to_string();
    let cases = [
        (3, &halt),
        (4, &unmodelled),
        (5, &unmodelled),
        (7, &unmodelled),
        (8, &mem),
        (9, &mem),
    ];
    for (at, want) in cases {
        for g in all {
            let wrong = match g == want {
                true => format!("(not {g})"),
                false => g.clone(),
            };
            q.push_str(&format!(
                "(push 1)\n(assert {})\n(check-sat)\n(pop 1)\n",
                and(&[eq(&a, &lit(32, at)), wrong])
            ));
        }
    }
    let out = solved(&q).expect("solved").stdout;
    let answers: Vec<&str> = out.lines().filter(|l| l.ends_with("sat")).collect();
    assert_eq!(
        answers,
        vec!["unsat"; 3 * cases.len()],
        "each address takes its outcome and no other: {out}"
    );
}
