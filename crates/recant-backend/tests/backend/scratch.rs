//! The scratch layout (#1046, `recant_backend::scratch`): with 28
//! variables and no branch, r29 is a temporary, 0 again at every statement
//! boundary either way; a module with anything that names a condition
//! register (an `if`, a loop, a call, a `CSWAP` select, a guarded memory
//! access) keeps the condition register and spills as before. Each runs as
//! in R-MIR forward and backward on the emulator.

use recant_backend::exec::Outcome;
use recant_backend::size::Sizes;
use recant_backend::{Compiled, compile_mem};
use recant_emu::encoding::decode;
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir as EmuDir, Res, Trap};
use recant_emu::step::run_seen;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;
use std::collections::BTreeSet;

/// 28 variables `v0 ..= v27` and a program text after them.
fn source(rest: &str) -> String {
    let vars: Vec<String> = (0..28).map(|i| format!("v{i}")).collect();
    format!("{}\n{rest}", vars.join(" "))
}

/// `src` lowered, and compiled with `msize` words of data memory.
fn build(src: &str, msize: u32) -> (Module, Compiled) {
    let p = recant_syntax::parse(src).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let c = wf::check(&m).unwrap_or_else(|e| panic!("{e:?}"));
    let b = compile_mem(&c, msize).unwrap_or_else(|e| panic!("{e}"));
    (m, b)
}

/// The store of `n` words `k * 0x9e37_79b9 + seed`, with `zero` 0.
fn store(n: usize, seed: u32, zero: &[usize]) -> Vec<u32> {
    (0..n as u32)
        .map(|k| match zero.contains(&(k as usize)) {
            true => 0,
            false => k.wrapping_mul(0x9e37_79b9).wrapping_add(seed),
        })
        .collect()
}

/// `p` runs from `start` (then `msize` words of memory, 0) forward to
/// R-MIR's end store and from there backward to that start, each a clean
/// end (every register but the variables', r29 included, and every frame
/// word 0).
fn agrees_both_ways(c: &wf::Checked, p: &Compiled, start: &[u32], msize: usize) {
    let start = [start, &vec![0; msize]].concat();
    let end = run(c, Dir::Forward, 64, 64, &start).unwrap_or_else(|e| panic!("{e}"));
    let fwd = p.run(p.load(&start, EmuDir::Forward), 1_000_000);
    assert_eq!(fwd, Outcome::Done(end.clone()), "forward from {start:x?}");
    assert_eq!(run(c, Dir::Backward, 64, 64, &end), Ok(start.clone()));
    let bwd = p.run(p.load(&end, EmuDir::Backward), 1_000_000);
    assert_eq!(bwd, Outcome::Done(start.clone()), "backward from {end:x?}");
}

/// The instructions of `p` that name register `r`.
fn naming(p: &Compiled, r: u32) -> usize {
    p.asm
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with(';') && !l.starts_with('.') && !l.ends_with(':'))
        .filter(|l| {
            l.split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|w| w == format!("r{r}"))
        })
        .count()
}

/// 28 variables, branch-free, with 32-bit constant adds (each needs one
/// temporary; ADDI takes 16 bits) among ChaCha-like ARX steps: the
/// registers-only layout leaves none (r29 is its condition register), the
/// scratch layout takes r29 as the one temporary. No spill, no frame, no
/// `EXCH`; r29 is 0 at every statement boundary, run forward and backward,
/// and the program runs as R-MIR both ways. `Sizes` counts it as compiled.
#[test]
fn twenty_eight_variables_without_a_branch_take_r29_as_a_temporary() {
    let body = [
        "v12 ^= 0x61707865",
        "v12 += v16",
        "v24 ^= v12",
        "v24 rotl= 16",
        "v12 += 0x61707865",
        "v13 += 0x3320646e",
        "v27 -= 0x79622d32",
        "v0 += v1 + 0x6b206574",
        "v5 <=> v6",
    ];
    let text = source(&format!("procedure main\n  {}\n", body.join(";\n  ")));
    let (m, p) = build(&text, 0);
    let c = wf::check(&m).expect("checked");
    let l = p.layout;
    assert!(l.is_scratch() && !l.is_spilled(), "{l}");
    assert_eq!((l.vars(), l.resident_vars(), l.temp_regs()), (28, 28, 1));
    assert_eq!((l.cond(), l.first_temp()), (Reg::ZERO, 29));
    assert!((0..=31).all(|r| !l.is_cond_reg(Reg::from_bits(r))));
    assert_eq!(l.frame(), 0);
    let ops: Vec<Instr> = p.program.machine.prog.iter().map(|w| decode(*w)).collect();
    assert!(recant_backend::scratch::plain(&p.program));
    assert!(!ops.iter().any(|i| matches!(i, Instr::Exch { .. })));
    assert!(naming(&p, 29) >= 8, "the constant adds use r29:\n{}", p.asm);
    assert!(p.asm.contains("no condition register"), "{}", p.asm);
    let size = Sizes::of(&c).expect("sizes");
    assert_eq!(size.len(), p.program.machine.prog.len());
    for seed in [0, 1, 0xffff_fffe, 0x8000_0000] {
        let s = store(28, seed, &[]);
        agrees_both_ways(&c, &p, &s, 0);
        // r29 is 0 at every statement's start, either way
        let at: BTreeSet<u32> = (0..body.len())
            .filter_map(|j| p.program.labels.get(&format!("main_b0_s{j}")).copied())
            .collect();
        assert_eq!(at.len(), body.len());
        let end = run(&c, Dir::Forward, 1, 1, &s).expect("runs");
        for (from, dir, stop) in [
            (&s, EmuDir::Forward, Trap::THalt),
            (&end, EmuDir::Backward, Trap::TPc),
        ] {
            let mut seen = 0;
            let r = run_seen(10_000, Res::Run(p.load(from, dir)), |m| {
                if at.contains(&m.pc) {
                    assert_eq!(m.regs[29], 0, "{dir:?} at {}", m.pc);
                    seen += 1;
                }
            });
            assert!(matches!(r, Res::Stop(t, _) if t == stop), "{dir:?}");
            assert!(seen >= body.len(), "{dir:?}: {seen}");
        }
    }
}

/// Each 28-variable module with something that names a condition
/// register keeps it (r29 is the spilled layout's address register,
/// never a temporary) and runs as R-MIR both ways: an `if`, a loop, a
/// `CSWAP` select, a branch-free `main` calling a procedure with an `if`
/// (and one calling a branch-free procedure: no call takes the scratch
/// layout), and a guarded memory access.
#[test]
fn a_condition_anywhere_keeps_the_condition_register() {
    let add = "v1 += 0x61707865";
    let cases: [(&str, String, u32, &[usize]); 6] = [
        (
            "if",
            format!("procedure main\n  if v0 == 0 then {add} else skip fi v0 == 0\n"),
            0,
            &[],
        ),
        (
            "loop",
            format!(
                "procedure main\n  from v0 == 0 do\n    v0 += 1;\n    {add}\n  loop\n    skip\n  until v0 == 3\n"
            ),
            0,
            &[0],
        ),
        (
            "cswap",
            format!("procedure main\n  {add};\n  v2 ^= v3 ^ ((!!v4) * (v5 ^ v3))\n"),
            0,
            &[],
        ),
        (
            "call of an if",
            format!(
                "procedure f\n  if v0 == 0 then v2 += 1 else skip fi v0 == 0\nprocedure main\n  {add};\n  call f\n"
            ),
            0,
            &[],
        ),
        (
            "call",
            format!("procedure f\n  v2 += 1\nprocedure main\n  {add};\n  call f\n"),
            0,
            &[],
        ),
        (
            "memory",
            format!("procedure main\n  {add};\n  v2 <=> m[v3 & 3]\n"),
            4,
            &[],
        ),
    ];
    for (what, text, msize, zero) in cases {
        let (m, p) = build(&source(&text), msize);
        let c = wf::check(&m).expect("checked");
        let l = p.layout;
        assert!(l.is_spilled() && !l.is_scratch(), "{what}: {l}");
        assert!(l.cond().bits() >= 1 && l.cond().bits() < 29, "{what}");
        assert!(!recant_backend::scratch::free(&m) || what == "cswap");
        if what == "cswap" {
            assert!(!recant_backend::scratch::plain(&p.program));
        }
        // r29 only ever the address of a spill move: `XORI r29` or `EXCH _, [r29]`
        for line in p.asm.lines().map(str::trim).filter(|l| !l.starts_with(';')) {
            let named = line
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|w| w == "r29");
            let addr = line.starts_with("XORI r29,") || line.ends_with("[r29]");
            assert!(!named || addr, "{what}: {line}");
        }
        for seed in [0, 1, 0xffff_fffe] {
            let mut s = store(28, seed, zero);
            s[0] = s[0].min(1) * u32::from(what != "loop");
            agrees_both_ways(&c, &p, &s, msize as usize);
        }
    }
}

#[test]
fn unused_branching_procedure_does_not_disqualify_scratch_layout() {
    let text = source(
        "procedure unused\n  if v0 == 0 then v2 += 1 else skip fi v0 == 0\n\
         procedure main\n  v0 += 0x61707865; v1 += 0x3320646e; v2 ^= v0\n",
    );
    let (m, p) = build(&text, 0);
    let c = wf::check(&m).expect("checked");
    assert!(
        p.layout.is_scratch() && !p.layout.is_spilled(),
        "{}",
        p.layout
    );
    assert_eq!(p.layout.frame(), 0);
    assert!(recant_backend::scratch::plain(&p.program));
    assert!(!p.asm.contains("EXCH "), "{}", p.asm);
    let size = Sizes::of(&c).expect("sizes");
    assert_eq!(size.len(), p.program.machine.prog.len());
    agrees_both_ways(&c, &p, &store(28, 11, &[]), 0);
}
