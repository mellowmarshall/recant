//! The range contract (#793): `crc32::checksum` at cap 43
//! (`crate::crc32_rv32`) compiled under the contract `[!63, MAX, ...]`
//! (its length below 64, every other scalar 0 at entry) leaves out its
//! loop's index mask `i & 63`: the access is one `MXOR r6, [r5]`.
//!
//! Tier 1: the facts and the unmasked access are the tracker's (block 3,
//! statement 1); the program passes the structural check, runs like the
//! native function both ways on both Baseline A inputs in 518 + 2,320 =
//! 2,838 PISA-T steps (3,046 plain), with no fallback in either
//! simulation form; the plain compile and a contract with no mask are as
//! before; the emulator refuses a store with `len = 64` both ways; the
//! near misses are refused: a bare `Val` address, `2^k > msize`, a
//! contract with no range, the tracker on a wider mask (`!127`) or with
//! `i += 1` before the access, and malformed lists. A spilled program of
//! the shape (its loop's variables in the frame) unmasks its access too
//! and runs like the plain program.
//! Tier 3: Z3 proves `backend-sim` and `backend-back-sim` of both
//! programs and refutes,
//! both ways, the facts without `Le(rem, n)` at the loop head, without
//! `NonZero(n)` at the pre-header, and the contract's mask widened to
//! `!127`. The forged `i += 1` before the access proves: under `!63`,
//! `i <= n < 64` there, so it is in bounds (a real off-by-one needs
//! `len = 64`, which the widened mask covers). With the facts true but
//! the access past its bound (`i += 2` before it, or `i & 31`), only the
//! access's claim fails: Z3 refutes both forms. An exchange keeps its
//! mask (it certifies), and a forged unmasked exchange is refused.
//!
//! Asserted accesses (#921): the #44 native `.rc` array kernels
//! (`fir_array`, `pid_struct`, `crc32_byte`, `array_mix_proc`) compiled
//! plainly leave out the bounds guard of each access of `main` that its
//! `if 1 skip skip fi (i < n)` assertions keep in bounds both ways.
//! Tier 1: each passes the structural check with no fallback in either
//! simulation form, and its backward form is refused; the near misses
//! keep their guard: a write of `i` between the assertion and the access,
//! `b + n > msize`, and a base that wraps `b + i` past 2^32; forged into
//! the lists, the last two are refused by the structural check. Tier 3:
//! Z3 proves `backend-sim` and `backend-back-sim` of each kernel, plain
//! and asserted (#1063 closed the gap where `array_mix_proc`'s and
//! `frame_struct`'s premises were unsatisfiable: a block that only stops
//! now runs to its stop), and
//! refutes both forms of the forged write of `i`, of the forged access
//! whose assertion no longer keeps it in bounds (`i < 5` at `4 + i`), and
//! of a block a run reaches forged as one no run reaches (`Dead`).

use crate::crc32_rv32::native;
use crate::support::{prove, z3};
use recant_backend::exec::{ContractError, Outcome as EmuOutcome};
use recant_backend::ranges::{self, Fact};
use recant_backend::{Compiled, compile_mem, compile_mem_under};
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{Contract, Lifted};
use recant_mir::ir::{BinOp, Expr, Instr, Module, UpdateOp, Value};
use recant_mir::wf;
use recant_smt::backend_struct;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::sim_backend::{self, Fallbacks};
use std::sync::Arc;

/// Baseline A's `crc32` inputs.
const INPUTS: [&[u8]; 2] = [b"123456789", b"The quick brown fox jumps over the lazy dog"];
/// The loop block, its access and its `i += 1`.
const LOOP: usize = 3;
const ACCESS: usize = 1;
const STEP: usize = 34;

/// The lifted function and its wrapped module.
fn lifted() -> (Lifted, Module, u32) {
    let (_, l) = crate::crc32_rv32::both(crate::crc32_rv32::rv32_ir(), crate::crc32_rv32::CAP);
    let w = l.memory.as_ref().expect("wrapped data memory");
    let (m, msize) = (w.module.clone(), w.msize());
    (l, m, msize)
}

/// The contract `[!63, MAX, ...]` (`mask` for the length).
fn contract(l: &Lifted, mask: u32) -> Vec<u32> {
    let mut k = l.memory.as_ref().expect("wrapped").contract(l);
    assert_eq!(k[0], 0, "the length is free in the lifted contract");
    k[0] = mask;
    k
}

/// The start store of `input` and the end the native function gives.
fn stores(l: &Lifted, input: &[u8]) -> (Vec<u32>, Vec<u32>) {
    let w = l.memory.as_ref().expect("wrapped");
    let mut mem = vec![0xa5u32; 64];
    for (m, &b) in mem.iter_mut().zip(input) {
        *m = u32::from(b);
    }
    let mut start = w.store(l, &[input.len() as u32]);
    start.extend_from_slice(&mem);
    let mut end = start.clone();
    if l.contract == Contract::Copy {
        for (word, x) in w.memory.words.iter().zip(&w.inputs) {
            end[*x] = mem[w.memory.address(word) as usize];
        }
    }
    end[l.outputs[0]] = native::checksum(input);
    (start, end)
}

/// Run `p` from `from` in `dir`: the end store and the steps.
fn run(p: &Compiled, from: &[u32], dir: EmuDir) -> (Vec<u32>, u64) {
    let mut steps = 0;
    let m = p.try_load(from, dir).expect("meets the contract");
    match p.run_seen(m, 2_000_000, |_| steps += 1) {
        EmuOutcome::Done(s) => (s, steps),
        o => panic!("{dir:?}: {o:?}"),
    }
}

/// The module and its program under the contract.
fn ranged() -> (Module, Compiled, Lifted) {
    let (l, m, msize) = lifted();
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, msize, &contract(&l, !63)).expect("compiles");
    (m, p, l)
}

/// The loop head's (and bridge's) facts, and the others'.
fn want_facts() -> Vec<Vec<Fact>> {
    let below = Fact::Below(0, 64);
    let head = vec![below, Fact::NonZero(6), Fact::Sum(4, 6, 0), Fact::Le(6, 0)];
    let mut f = vec![Vec::new(); 10];
    f[0] = vec![below];
    f[2] = vec![below, Fact::NonZero(0)];
    f[3] = head.clone();
    f[4] = head;
    f
}

#[test]
fn crc32_under_its_range_contract_unmasks_its_access_and_runs_alike() {
    let (m, p, l) = ranged();
    let c = wf::check(&m).expect("checked");
    assert_eq!(p.unmasked, [(LOOP, ACCESS)]);
    assert_eq!(p.facts, want_facts());
    assert_eq!(p.bits, [(0, !63)]);
    assert!(!p.layout.is_spilled(), "registers-only, the contract kept");
    let at = p.asm.find("main_b3_s1:\n").expect("the access's label");
    assert!(p.asm[at..].starts_with("main_b3_s1:\n    MXOR r6, [r5]\nmain_b3_s2:"));
    backend_struct::check(&c, &p).expect("the structural check passes");
    let plain = compile_mem(&c, 64).expect("compiles");
    let mut steps = (0, 0);
    for input in INPUTS {
        let (start, end) = stores(&l, input);
        let (got, a) = run(&p, &start, EmuDir::Forward);
        assert_eq!(got, end, "{} bytes forward", input.len());
        assert_eq!(run(&p, &end, EmuDir::Backward).0, start, "backward");
        let b = run(&plain, &start, EmuDir::Forward).1;
        steps = (steps.0 + a, steps.1 + b);
        assert_eq!(a, [518, 2320][(input.len() > 9) as usize]);
    }
    assert_eq!(steps, (2838, 3046), "under the contract, plain");
    assert_eq!(native::checksum(INPUTS[0]), 0xcbf4_3926);
    assert_eq!(native::checksum(INPUTS[1]), 0x414f_a339);
    for back in [false, true] {
        let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
        assert_eq!(f, Fallbacks::default(), "back {back}");
        assert_eq!((f.spans, f.paths), (0, 0));
    }
    let b = sim_backend::backend_backward(&c, &p, "crc32");
    assert!(
        b.is_err(),
        "the backward form is refused under the contract"
    );
}

#[test]
fn crc32_with_no_range_compiles_as_before_and_refuses_len_64() {
    let (m, p, l) = ranged();
    let c = wf::check(&m).expect("checked");
    let plain = compile_mem(&c, 64).expect("compiles");
    // the lifted contract has no mask on the length: as before
    let none = compile_mem_under(&c, 64, &contract(&l, 0)).expect("compiles");
    assert_eq!(none.asm, plain.asm);
    assert!(none.unmasked.is_empty() && none.bits.is_empty() && none.zero.is_empty());
    // a store past the contract: `len = 64`
    let (mut start, _) = stores(&l, INPUTS[1]);
    start[0] = 64;
    let e = p.try_load(&start, EmuDir::Forward).expect_err("refused");
    assert_eq!(e, ContractError { var: 0, word: 64 });
    let (_, mut end) = stores(&l, INPUTS[1]);
    end[0] = 64;
    let m = p.try_load(&end, EmuDir::Backward).expect("backward loads");
    let o = p.run(m, 2_000_000);
    assert!(matches!(o, EmuOutcome::Contract(_)), "{o:?}");
}

/// `crc32`'s module with the loop's body changed by `f`.
fn changed(m: &Module, f: impl FnOnce(&mut Vec<Instr>)) -> Module {
    let mut m = m.clone();
    let b = Arc::make_mut(&mut m.main.blocks[LOOP]);
    f(&mut b.body);
    m
}

/// The access's address set to `addr`.
fn address(m: &Module, addr: impl FnOnce(&Expr) -> Expr) -> Module {
    changed(m, |body| match &mut body[ACCESS] {
        Instr::Mem { addr: a, .. } => *a = addr(a),
        i => panic!("not the access: {i:?}"),
    })
}

/// `forged` refused by the structural check with `want` in its error.
fn refused(m: &Module, msize: u32, contract: &[u32], forged: ranges::Ranged, want: &str) {
    let c = wf::check(m).expect("checked");
    let p = ranges::forged(&c, msize, contract, forged, Vec::new()).expect("compiles");
    let e = backend_struct::check(&c, &p).expect_err("refused");
    assert!(e.contains(want), "{e}");
}

#[test]
fn range_near_misses_are_refused() {
    let (l, m, msize) = lifted();
    let k = contract(&l, !63);
    let ok = (want_facts(), vec![(LOOP, ACCESS)]);
    // 1. a bare `Val` address
    let bare = address(&m, |a| match a {
        Expr::Bin(BinOp::And, v, _) => v.as_ref().clone(),
        a => a.clone(),
    });
    refused(&bare, msize, &k, ok.clone(), "no mask below msize");
    // 2. a mask past msize: `i & 127`, 128 > 64
    let wide = address(&m, |a| match a {
        Expr::Bin(BinOp::And, v, _) => Expr::Bin(BinOp::And, v.clone(), Box::new(Expr::Lit(127))),
        a => a.clone(),
    });
    refused(&wide, msize, &k, ok.clone(), "no mask below msize");
    // 7. an unmasked access with no contract
    refused(&m, msize, &[], ok.clone(), "without a contract");
    // malformed lists
    let c = wf::check(&m).expect("checked");
    let refuse = |f: &dyn Fn(&mut Compiled), want: &str| {
        let mut p = compile_mem_under(&c, msize, &k).expect("compiles");
        f(&mut p);
        let e = backend_struct::check(&c, &p).expect_err("refused");
        assert!(e.contains(want), "{e}");
    };
    refuse(&|p| p.unmasked = vec![(LOOP, ACCESS); 2], "not sorted");
    refuse(&|p| p.unmasked = vec![(LOOP, 0)], "not an access");
    refuse(&|p| p.facts.truncate(3), "fact lists");
    refuse(&|p| p.facts[3].push(Fact::NonZero(10)), "malformed");
    refuse(&|p| p.facts[3].push(Fact::Below(0, 0)), "malformed");
    refuse(&|p| p.bits = vec![(10, 1)], "range bits");
    refuse(
        &|p| {
            p.unmasked.clear();
        },
        "facts without",
    );
    // 5. the tracker on a mask that lets `len` reach 64: masked as before
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, msize, &contract(&l, !127)).expect("compiles");
    assert!(p.unmasked.is_empty() && p.facts.is_empty());
    // 6. `i += 1` before the access: masked as before
    let early = early(&m);
    let c = wf::check(&early).expect("checked");
    let p = compile_mem_under(&c, msize, &k).expect("compiles");
    assert!(p.unmasked.is_empty());
}

/// `crc32` with its loop's `i += 1` moved before the access.
fn early(m: &Module) -> Module {
    changed(m, |body| {
        let i = body.remove(STEP);
        let Instr::Update { dst, src, .. } = i else {
            panic!("not `i += 1`: {i:?}")
        };
        body.insert(ACCESS, i);
        // the access now reads the new `i`
        let Instr::Mem { addr, .. } = &mut body[ACCESS + 1] else {
            panic!("not the access")
        };
        assert_eq!(ranges::masked(addr).map(|m| m.0), Some(src));
        *addr = Expr::Bin(
            BinOp::And,
            Box::new(Expr::Val(dst)),
            Box::new(Expr::Lit(63)),
        );
    })
}

pub(crate) fn outcome(c: &Certificate) -> Outcome {
    let v = prove(&z3(), c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
    v.outcome
}

/// Both simulation forms of `p`, each with its outcome.
pub(crate) fn both(c: &wf::Checked, p: &Compiled, name: &str) -> [(String, Outcome); 2] {
    let fwd = sim_backend::backend(c, p, name).expect("backend-sim");
    let back = sim_backend::backend_back(c, p, name).expect("backend-back-sim");
    [fwd, back].map(|x| (x.name.clone(), outcome(&x)))
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn crc32_under_its_range_contract_is_certified() {
    let (m, p, _) = ranged();
    let c = wf::check(&m).expect("checked");
    for (name, o) in both(&c, &p, "crc32 range") {
        assert!(matches!(o, Outcome::Proved), "{name}: {o:?}");
    }
}

/// A named change of the program.
type Mutant<'a> = (&'a str, &'a dyn Fn(&mut Compiled));

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn range_facts_too_weak_or_a_wider_mask_are_refuted() {
    let (m, p, _) = ranged();
    let c = wf::check(&m).expect("checked");
    let mutants: [Mutant; 3] = [
        ("no Le(rem, n)", &|p| {
            for b in [3, 4] {
                p.facts[b].retain(|f| !matches!(f, Fact::Le(..)));
            }
        }),
        ("no NonZero(n)", &|p| {
            p.facts[2].retain(|f| *f != Fact::NonZero(0));
        }),
        ("mask !127", &|p| p.bits = vec![(0, !127)]),
    ];
    for (what, f) in mutants {
        let mut q = p.clone();
        f(&mut q);
        backend_struct::check(&c, &q).expect("the structural check takes it");
        for (name, o) in both(&c, &q, what) {
            assert!(matches!(o, Outcome::Refuted(_)), "{what} {name}: {o:?}");
        }
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_forged_early_step_is_in_bounds_and_proves() {
    let (l, m, msize) = lifted();
    let early = early(&m);
    let c = wf::check(&early).expect("checked");
    let forged = (want_facts(), vec![(LOOP, ACCESS + 1)]);
    let p = ranges::forged(&c, msize, &contract(&l, !63), forged, Vec::new()).expect("compiles");
    backend_struct::check(&c, &p).expect("the structural check takes it");
    for (name, o) in both(&c, &p, "early") {
        assert!(matches!(o, Outcome::Proved), "{name}: {o:?}");
    }
}

/// A spilled program of the shape: 30 variables, `v0..v20` hot, so the
/// loop's `i` (`v21`), `rem` (`v22`) and its byte sum (`v23`) live in
/// the frame; `n` is `v24`, the flag `v25`.
const SPILLED: &str = "procedure main
  HOT;
  HOT;
  v25 ^= (v24 == 0);
  if v25 then skip else
    v22 ^= v24;
    from v21 == 0 do
      v22 -= 1;
      v23 ^= m[v21 & 63];
      v21 += 1
    loop skip until v22 == 0
  fi v25
";

/// [`SPILLED`] lowered, and its contract: `v24 < 64`, the loop's and
/// the flag's variables 0.
fn spilled() -> (Module, Vec<u32>) {
    spilled_with("^=")
}

/// [`spilled`] with the access's operator `op` (`^=` or `<=>`).
fn spilled_with(op: &str) -> (Module, Vec<u32>) {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (0..21).map(|i| format!("v{i} += 1")).collect();
    let body = SPILLED.replace("HOT", &hot.join("; "));
    let body = body.replace("v23 ^= m[", &format!("v23 {op} m["));
    let src = format!("{}\n{body}", vars.join(" "));
    let ast = recant_syntax::parse(&src).expect("parses");
    let m = recant_mir::lower::lower(&ast).expect("lowers");
    let mut k = vec![0u32; 30];
    for i in [21, 22, 23, 25, 26, 27, 28, 29] {
        k[i] = u32::MAX;
    }
    k[24] = !63;
    (m, k)
}

#[test]
fn a_spilled_loop_unmasks_its_access_and_runs_alike() {
    let (m, k) = spilled();
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, 64, &k).expect("compiles");
    let plain = compile_mem(&c, 64).expect("compiles");
    assert!(p.layout.is_spilled());
    assert_eq!(p.unmasked, [(3, 1)]);
    backend_struct::check(&c, &p).expect("the structural check passes");
    for n in [0, 1, 5, 63] {
        let mut start: Vec<u32> = (0..30).map(|i| i * 19 + 7).collect();
        for (i, w) in start.iter_mut().enumerate() {
            *w &= !k[i];
        }
        start[24] = n;
        start.extend((0..64).map(|a| a * 31 + 3));
        let (end, a) = run(&p, &start, EmuDir::Forward);
        let (want, b) = run(&plain, &start, EmuDir::Forward);
        assert_eq!(end, want, "n {n}");
        assert_eq!(run(&p, &end, EmuDir::Backward).0, start, "n {n} backward");
        assert!(a + 4 * u64::from(n) <= b, "n {n}: {a} steps, plain {b}");
    }
    for back in [false, true] {
        let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
        assert_eq!(f, Fallbacks::default(), "back {back}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_spilled_loop_under_its_range_contract_is_certified() {
    let (m, k) = spilled();
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, 64, &k).expect("compiles");
    for (name, o) in both(&c, &p, "spilled range") {
        assert!(matches!(o, Outcome::Proved), "{name}: {o:?}");
    }
}

#[test]
fn an_exchange_keeps_its_mask_and_a_forged_one_is_refused() {
    let (m, k) = spilled_with("<=>");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, 64, &k).expect("compiles");
    assert!(p.unmasked.is_empty() && p.facts.is_empty() && p.bits.is_empty());
    backend_struct::check(&c, &p).expect("the structural check passes");
    let facts = compile_mem_under(&wf::check(&spilled().0).expect("checked"), 64, &k)
        .expect("compiles")
        .facts;
    refused(&m, 64, &k, (facts, vec![(3, 1)]), "an exchange");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_exchange_with_its_mask_is_certified() {
    let (m, k) = spilled_with("<=>");
    let c = wf::check(&m).expect("checked");
    let p = compile_mem_under(&c, 64, &k).expect("compiles");
    for (name, o) in both(&c, &p, "spilled exchange") {
        assert!(matches!(o, Outcome::Proved), "{name}: {o:?}");
    }
}

/// The largest value of `m`'s `main`, plus one.
fn fresh(m: &Module) -> u32 {
    let mut top = 0;
    for b in &m.main.blocks {
        top = top.max(b.head.values().iter().map(|v| v.0).max().unwrap_or(0));
        for i in &b.body {
            if let Instr::Update { dst, .. } | Instr::Mem { dst, .. } = i {
                top = top.max(dst.0);
            }
        }
    }
    top + 1
}

/// `crc32` with `i += 2` before its access, which reads the new `i`,
/// and `i -= 2` after it: the loop head's facts still hold.
fn off_by_two(m: &Module) -> Module {
    let (a, b) = (Value(fresh(m)), Value(fresh(m) + 1));
    changed(m, |body| {
        let Instr::Mem { addr, .. } = &mut body[ACCESS] else {
            panic!("not the access")
        };
        let (i, _) = ranges::masked(addr).expect("masked");
        *addr = Expr::Bin(BinOp::And, Box::new(Expr::Val(a)), Box::new(Expr::Lit(63)));
        let Instr::Update { src, .. } = &mut body[STEP] else {
            panic!("not `i += 1`")
        };
        *src = b;
        let two = |op, dst, src| Instr::Update {
            op,
            dst,
            src,
            e: Expr::Lit(2),
        };
        body.insert(ACCESS + 1, two(UpdateOp::Sub, b, a));
        body.insert(ACCESS, two(UpdateOp::Add, a, i));
    })
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn an_access_past_its_bound_is_refuted() {
    let (l, m, msize) = lifted();
    let k = contract(&l, !63);
    // `i + 2` reads up to 65; `i & 31` with `i` up to 63 past 32
    let narrow = address(&m, |a| match a {
        Expr::Bin(BinOp::And, v, _) => Expr::Bin(BinOp::And, v.clone(), Box::new(Expr::Lit(31))),
        a => a.clone(),
    });
    let cases = [
        (off_by_two(&m), ACCESS + 1, "i + 2"),
        (narrow, ACCESS, "i & 31"),
    ];
    for (mm, at, what) in cases {
        let c = wf::check(&mm).expect("checked");
        let forged = (want_facts(), vec![(LOOP, at)]);
        let p = ranges::forged(&c, msize, &k, forged, Vec::new()).expect("compiles");
        backend_struct::check(&c, &p).expect("the structural check takes it");
        for (name, o) in both(&c, &p, what) {
            assert!(matches!(o, Outcome::Refuted(_)), "{what} {name}: {o:?}");
        }
    }
}

/// The #44 native `.rc` array kernels (#921) and the #1058 frame:
/// name, source, `msize`.
pub(crate) const KERNELS: [(&str, &str, u32); 5] = [
    (
        "fir_array",
        include_str!("../../../../spec/lang/examples/scoped/fir_array.rc"),
        8,
    ),
    (
        "pid_struct",
        include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc"),
        161,
    ),
    (
        "crc32_byte",
        include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc"),
        4,
    ),
    (
        "array_mix_proc",
        include_str!("../../../../spec/lang/examples/scoped/array_mix_proc.rc"),
        8,
    ),
    (
        "frame_struct",
        include_str!("../../../../spec/lang/examples/scoped/frame_struct.rc"),
        6,
    ),
];

/// A native kernel's R-MIR.
pub(crate) fn native_module(src: &str) -> Module {
    let ast = recant_syntax::parse(src).expect("parses");
    recant_mir::lower::lower(&ast).expect("lowers")
}

/// `src`'s R-MIR printed, with each `(from, to)` replaced once (each
/// must be there), parsed again.
pub(crate) fn edited(src: &str, edits: &[(&str, &str)]) -> Module {
    let mut text = recant_mir::print::print(&native_module(src));
    for (from, to) in edits {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        text = text.replacen(from, to, 1);
    }
    recant_mir::parse::parse(&text).expect("parses")
}

/// The access of `main` whose result is `%dst`: `(block, statement)`.
fn access_of(m: &Module, dst: u32) -> (usize, usize) {
    for (b, blk) in m.main.blocks.iter().enumerate() {
        for (j, i) in blk.body.iter().enumerate() {
            if matches!(i, Instr::Mem { dst: d, .. } if d.0 == dst) {
                return (b, j);
            }
        }
    }
    panic!("no access %{dst}")
}

/// `c` compiled with every bounds guard kept, in `main` and every
/// called code.
pub(crate) fn plain(c: &wf::Checked, msize: u32) -> Compiled {
    let none = (Vec::new(), Vec::new());
    ranges::forged(c, msize, &[], none, Vec::new()).expect("compiles")
}

/// The guarded access instances of `p`'s code.
pub(crate) fn guarded(p: &Compiled) -> usize {
    let insts = p.steps.iter().flat_map(|s| &s.insts);
    insts.filter(|i| i.rule.ends_with("-guarded")).count()
}

#[test]
fn native_array_kernels_leave_out_asserted_guards() {
    // listed accesses of main, of the called codes (#1063) and the
    // guarded ones left; array_mix_proc's `mix` (6 accesses) is called, uncalled
    // (its inverse, 6) and called again on swapped arrays (6)
    let want = [(5, 0, 0), (9, 0, 0), (2, 0, 0), (1, 18, 0), (0, 1, 0)];
    for ((name, src, msize), want) in KERNELS.into_iter().zip(want) {
        let m = native_module(src);
        let c = wf::check(&m).expect("checked");
        let p = compile_mem(&c, msize).expect("compiles");
        let plain = plain(&c, msize);
        assert!(
            p.bits.is_empty() && p.zero.is_empty(),
            "{name}: no contract"
        );
        let called: usize = p.called.iter().map(|k| k.unmasked.len()).sum();
        assert_eq!((p.unmasked.len(), called, guarded(&p)), want, "{name}");
        let left_out = want.0 + want.1;
        assert_eq!(guarded(&plain), left_out + want.2, "{name}: plain");
        let words = (p.program.lines.len(), plain.program.lines.len());
        println!("{name}: {left_out} accesses unguarded, {words:?} words");
        let per_guard = if recant_backend::rules::is_pow2_msize(msize) {
            6
        } else {
            14
        };
        assert_eq!(
            words.0 + per_guard * left_out,
            words.1,
            "{name}: {per_guard} words each"
        );
        backend_struct::check(&c, &p).expect("the structural check passes");
        for back in [false, true] {
            let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
            assert_eq!(f, Fallbacks::default(), "{name} back {back}");
        }
        let b = sim_backend::backend_backward(&c, &p, name);
        assert!(b.is_err(), "{name}: the backward form is refused");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn native_array_kernels_with_asserted_guards_left_out_are_certified() {
    let z3 = z3();
    for (name, src, msize) in KERNELS {
        let m = native_module(src);
        let c = wf::check(&m).expect("checked");
        let p = compile_mem(&c, msize).expect("compiles");
        let plain = plain(&c, msize);
        for (what, q) in [("asserted", &p), ("plain", &plain)] {
            let fwd = sim_backend::backend(&c, q, name).expect("backend-sim");
            let back = sim_backend::backend_back(&c, q, name).expect("backend-back-sim");
            for cert in [fwd, back] {
                let v = prove(&z3, &cert).unwrap_or_else(|e| panic!("{name}: {e}"));
                println!(
                    "{name} {what} {:?}: {:?} in {:.2} s, rlimit {}",
                    cert.claim, v.outcome, v.secs, v.rlimit
                );
                // every premise is satisfiable: a block that only stops
                // (`array_mix_proc`'s inverse, `frame_struct`'s constant
                // indices) runs to its stop (#1063, `sim_range::stuck`)
                let o = &v.outcome;
                assert!(
                    matches!(o, Outcome::Proved),
                    "{name} {what} {:?}: {o:?}",
                    cert.claim
                );
            }
        }
    }
}

const FIR: &str = KERNELS[0].1;
/// `fir_array`'s first `sx ^= x[i]` and its tail, `i` its `%65`.
const X_ACCESS: &str = "  %68 := %66 ^= mem %65\n  if 1 -> L16 L17 (%62, %63, %64, %65,";
/// The same with `i + 1` read and `i` restored after.
const X_WRITTEN: &str = "  %900 := %65 += 1\n  %68 := %66 ^= mem %900\n  %901 := %900 -= 1\n  if 1 -> L16 L17 (%62, %63, %64, %901,";

#[test]
fn near_misses_keep_their_guard() {
    let fir = native_module(FIR);
    let c = wf::check(&fir).expect("checked");
    let p = compile_mem(&c, 8).expect("compiles");
    let (x, h) = (access_of(&fir, 68), access_of(&fir, 124));
    assert!(p.unmasked.contains(&x) && p.unmasked.contains(&h));
    // (a) a write of `i` between the assertion and the access
    let written = edited(FIR, &[(X_ACCESS, X_WRITTEN)]);
    let c = wf::check(&written).expect("checked");
    let q = compile_mem(&c, 8).expect("compiles");
    let wx = access_of(&written, 68);
    assert!(!q.unmasked.contains(&wx) && q.unmasked.len() == 4);
    // (b) `4 + i` with `i < 4` past msize 7; `x[i]` still fits
    let c = wf::check(&fir).expect("checked");
    let q = compile_mem(&c, 7).expect("compiles");
    assert!(q.unmasked.contains(&x) && !q.unmasked.contains(&h));
    // (b) a base that wraps: `0xFFFFFFFD + i`, in 32 bits `<= 1` past i = 3
    let wrap = edited(FIR, &[("mem (4 + %121)", "mem (4294967293 + %121)")]);
    let c = wf::check(&wrap).expect("checked");
    let q = compile_mem(&c, 8).expect("compiles");
    assert!(!q.unmasked.contains(&access_of(&wrap, 124)));
    // forged into the lists, the structural check refuses both (b)s
    let forged = (p.facts.clone(), p.unmasked.clone());
    let c = wf::check(&fir).expect("checked");
    let q = ranges::forged(&c, 7, &[], forged.clone(), p.called.clone()).expect("compiles");
    let e = backend_struct::check(&c, &q).expect_err("refused");
    assert!(e.contains("not proven below msize"), "{e}");
    refused(&wrap, 8, &[], forged.clone(), "not proven below msize");
    // with no fact for its block, a listed access is refused
    let mut bare = forged;
    bare.0[h.0].clear();
    refused(&fir, 8, &[], bare, "not proven below msize");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_forged_guard_with_no_dominating_assertion_is_refuted() {
    let fir = native_module(FIR);
    let p = compile_mem(&wf::check(&fir).expect("checked"), 8).expect("compiles");
    let forged = (p.facts.clone(), p.unmasked.clone());
    // (a) forged: the access reads `i + 1` (up to 4 at `x[i]`'s m[0..4]:
    // in memory, but past the asserted bound the span claims)
    let written = edited(FIR, &[(X_ACCESS, X_WRITTEN)]);
    // the assertion of `h[i]` weakened to `i < 5`: `4 + i` reaches 8
    let weak = edited(FIR, &[("<- if (%121 < 4)", "<- if (%121 < 5)")]);
    let x = access_of(&fir, 68);
    for (m, what) in [(written, "i written"), (weak, "i < 5")] {
        // the access moved by the statements put before it
        let moved = access_of(&m, 68);
        let mut listed: Vec<_> = forged
            .1
            .iter()
            .map(|a| if *a == x { moved } else { *a })
            .collect();
        listed.sort_unstable();
        let c = wf::check(&m).expect("checked");
        let q = ranges::forged(
            &c,
            8,
            &[],
            (forged.0.clone(), listed.clone()),
            p.called.clone(),
        )
        .expect("compiles");
        assert_eq!(q.unmasked, listed, "{what}: forged");
        backend_struct::check(&c, &q).expect("the structural check takes it");
        for (name, o) in both(&c, &q, what) {
            assert!(matches!(o, Outcome::Refuted(_)), "{what} {name}: {o:?}");
        }
    }
    // a block a run reaches forged as one no run reaches: the claim
    // `false` at its edges fails where the run does reach it
    let (h, _) = access_of(&fir, 124);
    let mut lie = forged.0.clone();
    lie[h].push(Fact::Dead);
    let c = wf::check(&fir).expect("checked");
    let q =
        ranges::forged(&c, 8, &[], (lie, forged.1.clone()), p.called.clone()).expect("compiles");
    backend_struct::check(&c, &q).expect("the structural check takes it");
    for (name, o) in both(&c, &q, "dead") {
        assert!(matches!(o, Outcome::Refuted(_)), "dead {name}: {o:?}");
    }
}
