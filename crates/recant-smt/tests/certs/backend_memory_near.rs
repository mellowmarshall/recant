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
//!   `SWAPBR` of a constant only.

use crate::support::{memory_examples, prove, z3};
use recant_backend::{Compiled, compile_mem};
use recant_mir::wf;
use recant_smt::backend_cert::{backend, backend_backward};
use recant_smt::cert::{Certificate, Outcome};

/// The memory example `file`'s module.
fn module(file: &str) -> recant_mir::ir::Module {
    memory_examples()
        .into_iter()
        .find(|e| e.file == file)
        .unwrap_or_else(|| panic!("{file}"))
        .module
}

/// `p` with its assembly text changed by `edit` and assembled again.
fn changed(p: &Compiled, edit: &dyn Fn(&str) -> String) -> Compiled {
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
fn lines(asm: &str, from: &str, to: &str) -> String {
    asm.lines()
        .map(|l| match l.trim() == from {
            true => format!("    {to}"),
            false => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn outcome(c: &Certificate) -> Outcome {
    prove(&z3(), c)
        .unwrap_or_else(|e| panic!("{}: {e}", c.name))
        .outcome
}

fn refuted(c: &Certificate) {
    let o = outcome(c);
    assert!(matches!(o, Outcome::Refuted(_)), "{}: {o:?}", c.name);
}

/// A guard `a ≤ msize` lets the access run at `a = msize`, a word past the
/// program's memory: the R-MIR run stops with `SMem` there.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_guard_off_by_one_is_refuted() {
    let m = module("parked_bounds.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 4).expect("compiles");
    let near = changed(&p, &|a| lines(a, "XORI r6, 4", "XORI r6, 5"));
    refuted(&backend(&c, &near, "near: guard a <= msize").expect("built"));
}

/// Without the second trap stub, a forward run is unchanged, but a
/// backward run reaches the access with an address past the memory.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_missing_backward_stub_is_refuted() {
    let m = module("parked_bounds.rc");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem(&c, 4).expect("compiles");
    let near = changed(&p, &|a| {
        let ls: Vec<&str> = a.lines().collect();
        let at = ls
            .iter()
            .position(|l| l.trim() == "MXOR r1, [r2]")
            .expect("the access");
        let mut out: Vec<&str> = ls[..=at].to_vec();
        out.extend(&ls[at + 6..]);
        out.join("\n") + "\n"
    });
    let fwd = backend(&c, &near, "near: no backward stub").expect("built");
    assert_eq!(outcome(&fwd), Outcome::Proved, "the forward claim holds");
    refuted(&backend_backward(&c, &near, "near: no backward stub").expect("built"));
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
    let src = format!(
        "{}\n\nprocedure main\n  v29 ^= m[1];\n  v0 += v29;\n  v29 ^= m[1]\n",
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
