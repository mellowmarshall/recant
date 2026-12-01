//! Pure scalar module calls (#1026) on real programs: RV32IM IR of the
//! real `aes128.rs` (its `sbox` never inlined) with callers of `sbox` and
//! of a two-argument helper (`support/aes_call_src.rs`). Each callee is
//! lifted once, as a procedure of the module, and each call is an R-MIR
//! `call`/`uncall` pair at its site; the lifted programs run forward and
//! backward on R-MIR and PISA-T bit-exact against the same callers run
//! natively, every byte through `sbox`. The near misses (recursion, a
//! callee no function of the module, arguments or a result not the
//! callee's) are refused by name. And `aes128::round`,
//! `aes128::expand_key` and `aes128::encrypt_block` in the whole
//! `recant-workloads` IR call `sbox` instead of inlining it.

use crate::aes_call_ir as aes;
use crate::aes_call_src as native;
use crate::key_gen_ir;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Instr};
use recant_workloads::aes128;

fn ir() -> &'static str {
    aes::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lift(ir: &str, sym: &str) -> Lifted {
    recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("{sym}: {e}"))
}

/// The procedures of `l`'s module by name, and the R-MIR `call` and
/// `uncall` instructions of its `main`.
fn shape(l: &Lifted) -> (Vec<String>, usize, usize) {
    let procs = l.module.procs.iter().map(|p| p.name.clone()).collect();
    let (mut calls, mut uncalls) = (0, 0);
    for i in l.module.main.blocks.iter().flat_map(|b| &b.body) {
        if let Instr::Call { dir, .. } = i {
            match dir {
                Dir::Forward => calls += 1,
                Dir::Backward => uncalls += 1,
            }
        }
    }
    (procs, calls, uncalls)
}

/// Run `l` on each argument list of `cases` forward and backward on R-MIR,
/// and on every `stride`-th of them on PISA-T too: each backward run
/// gives the start back, each PISA-T end is the R-MIR one, the output is
/// `want` of the arguments, every other variable but the inputs ends 0.
/// The least and most forward R-MIR steps and PISA-T instructions, as
/// recant-meter counts them.
fn sweep(
    l: &Lifted,
    (cases, stride): (&[Vec<u32>], usize),
    want: impl Fn(&[u32]) -> u32 + Sync,
) -> [(u64, u64); 2] {
    let c = l.checked().expect("checked");
    let p = recant_backend::compile(&c).expect("compiles");
    let fuel = l.fuel();
    let idx: Vec<usize> = (0..cases.len()).collect();
    let stats = recant_meter::par::each(&idx, |&k| {
        let args = &cases[k];
        let start = l.store(args);
        let (end, w) = recant_meter::measure(|| run(&c, Dir::Forward, fuel, 64, &start));
        let end = end.unwrap_or_else(|e| panic!("{args:x?}: {e:?}"));
        assert_eq!(end[l.out()], want(args), "{args:x?}");
        let n = l.inputs.len();
        assert_eq!(end[..n], start[..n], "inputs kept on {args:x?}");
        let dirty: Vec<&String> = (n + 1..end.len())
            .filter(|&j| end[j] != 0)
            .map(|j| &l.module.vars[j])
            .collect();
        assert!(dirty.is_empty(), "{args:x?}: nonzero {dirty:?}");
        assert_eq!(run(&c, Dir::Backward, fuel, 64, &end), Ok(start.clone()));
        let r = w.get(recant_meter::Unit::Interp);
        let mut e = None;
        if k % stride == 0 {
            for (from, to, dir) in [
                (&start[..], &end[..], EmuDir::Forward),
                (&end[..], &start[..], EmuDir::Backward),
            ] {
                let (o, w) = recant_meter::measure(|| p.run(p.load(from, dir), 50_000_000));
                match o {
                    Outcome::Done(m) => assert_eq!(m, to, "PISA-T {dir:?} on {args:x?}"),
                    o => panic!("PISA-T {dir:?} on {args:x?}: {o:?}"),
                }
                if dir == EmuDir::Forward {
                    e = Some(w.get(recant_meter::Unit::Emu));
                }
            }
        }
        (r, e)
    });
    let (mut rmir, mut pisa) = ((u64::MAX, 0), (u64::MAX, 0));
    for (r, e) in stats {
        rmir = (rmir.0.min(r), rmir.1.max(r));
        if let Some(w) = e {
            pisa = (pisa.0.min(w), pisa.1.max(w));
        }
    }
    [(rmir.0, pisa.0), (rmir.1, pisa.1)]
}

/// Words whose bytes are each of the 256 byte values in every lane, then
/// edge and splitmix words.
fn byte_words() -> Vec<u32> {
    let mut out: Vec<u32> = (0..=255u32).map(|b| b * 0x0101_0101).collect();
    out.extend(crate::support::words(24, 1026));
    out
}

fn print(what: &str, l: &Lifted, steps: [(u64, u64); 2]) {
    let (procs, calls, uncalls) = shape(l);
    let sizes: Vec<usize> = l
        .module
        .procs
        .iter()
        .map(|p| p.blocks.iter().map(|b| b.body.len()).sum())
        .collect();
    println!(
        "{what}: {} procedure(s) {sizes:?} R-MIR instructions, main {} ({calls} call, {uncalls} uncall), fuel {}; R-MIR {}..{} steps, PISA-T {}..{} instructions",
        procs.len(),
        l.stats.rmir_instructions,
        l.fuel(),
        steps[0].0,
        steps[1].0,
        steps[0].1,
        steps[1].1
    );
}

#[test]
fn sub_word_lifts_to_one_sbox_procedure_and_four_call_sites() {
    let ir = ir();
    let s = aes::call_sym(ir, "sub_word");
    let call = format!("call noundef i8 @{}(", aes::sbox(ir));
    assert_eq!(
        aes::body(ir, &s).matches(&call).count(),
        4,
        "four calls in the IR"
    );
    let l = lift(ir, &s);
    let sbox = recant_lift::scall::proc_name(&aes::sbox(ir));
    let (procs, calls, uncalls) = shape(&l);
    // four sites, each `call; uncall` in `C` and again in `inv(C)`
    assert_eq!((procs, calls, uncalls), (vec![sbox.clone()], 8, 8));
    assert_eq!(l.callees.len(), 1);
    assert_eq!(l.callees[0].proc, sbox);
    assert!(l.callees[0].lifted.callees.is_empty());
    assert!(l.stats.llvm_instructions < recant_lift::embed::MAX_UNROLLED);
    let alone = lift(ir, &aes::sbox(ir));
    // `C` of sbox's own `C; out ^= r; inv(C)`
    let proc: usize = l.module.procs[0].blocks.iter().map(|b| b.body.len()).sum();
    assert_eq!(
        2 * proc + 1,
        alone.stats.rmir_instructions,
        "sbox's compute half"
    );
    assert!(l.stats.rmir_instructions < alone.stats.rmir_instructions);
    let mut cases: Vec<Vec<u32>> = byte_words().into_iter().map(|t| vec![t, 0x01]).collect();
    cases.extend([0x02, 0x1b, 0x36, 0x80, 0xff].map(|r| vec![0x0915_cf4f, r]));
    let steps = sweep(&l, (&cases, 1), |a| native::sub_word(a[0], a[1] as u8));
    // FIPS-197 Appendix A.1, i = 4: w[3] = 09cf4f3c (bytes in memory
    // order), after RotWord, SubWord and Rcon[1] 8b84eb01
    assert_eq!(native::sub_word(0x3c4f_cf09, 0x01), 0x01eb_848b);
    print("calls::sub_word", &l, steps);
    println!(
        "aes128::sbox alone: {} R-MIR instructions, {} LLVM instructions",
        alone.stats.rmir_instructions, alone.stats.llvm_instructions
    );
}

#[test]
fn rcon_chain_unrolls_its_loop_around_forty_call_sites() {
    let ir = ir();
    let l = lift(ir, &aes::call_sym(ir, "rcon_chain"));
    let (procs, calls, uncalls) = shape(&l);
    assert_eq!(procs.len(), 1);
    assert_eq!((calls, uncalls), (80, 80), "40 sites");
    assert_eq!(l.unrolled.len(), 1, "the in-place lift refuses its calls");
    assert_eq!(l.unrolled[0].times, 10);
    // edge and splitmix words, and words of one byte repeated
    let mut cases: Vec<Vec<u32>> = crate::support::words(12, 0x1026)
        .into_iter()
        .map(|w| vec![w])
        .collect();
    cases.extend([0x00, 0x52, 0xff].map(|b| vec![b * 0x0101_0101]));
    let steps = sweep(&l, (&cases, 5), |a| native::rcon_chain(a[0]));
    print("calls::rcon_chain", &l, steps);
}

#[test]
fn mix_row_calls_a_two_argument_helper() {
    let ir = ir();
    let l = lift(ir, &aes::call_sym(ir, "mix_row"));
    let mul = recant_lift::scall::proc_name(&aes::call_sym(ir, "mul"));
    assert_eq!(shape(&l), (vec![mul], 4, 4));
    let mut cases: Vec<Vec<u32>> = (0..=255).map(|a| vec![a, 0x6e, 0x46, 0xa6]).collect();
    cases.extend((0..=255).map(|b| vec![0xd4, b, 0xbf, 0x5d]));
    let w = crate::support::words(64, 0x1026);
    cases.extend(w.chunks(4).map(|c| c.iter().map(|x| x & 0xff).collect()));
    let steps = sweep(&l, (&cases, 1), |a| {
        u32::from(native::mix_row(
            a[0] as u8, a[1] as u8, a[2] as u8, a[3] as u8,
        ))
    });
    // FIPS-197 Appendix B, round 1 MixColumns, column 0, row 0
    assert_eq!(native::mix_row(0xd4, 0xbf, 0x5d, 0x30), 0x04);
    print("calls::mix_row", &l, steps);
}

#[test]
fn sub_mix_lifts_callees_two_calls_deep_once_each() {
    let ir = ir();
    let l = lift(ir, &aes::call_sym(ir, "sub_mix"));
    let names: Vec<String> = [
        aes::sbox(ir),
        aes::call_sym(ir, "mul"),
        aes::call_sym(ir, "sub_double"),
    ]
    .iter()
    .map(|s| recant_lift::scall::proc_name(s))
    .collect();
    let (procs, calls, uncalls) = shape(&l);
    assert_eq!((procs, calls, uncalls), (names, 6, 6));
    assert_eq!(l.fuel(), 4, "main, sub_double, then sbox or mul");
    let cases: Vec<Vec<u32>> = (0..=255).map(|a| vec![a, 255 - a]).collect();
    let steps = sweep(&l, (&cases, 16), |a| {
        u32::from(native::sub_mix(a[0] as u8, a[1] as u8))
    });
    print("calls::sub_mix", &l, steps);
}

#[test]
fn call_near_misses_are_refused_by_name() {
    for m in aes::near_misses(ir()) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }
}

/// The lines and instructions of `sym`'s body in `ir`, and its calls of
/// `callee`.
fn measured(ir: &str, sym: &str, callee: &str) -> (usize, usize, usize) {
    let body = key_gen_ir::body(ir, sym);
    let insts = body
        .lines()
        .filter(|l| l.starts_with("  ") && !l.trim_start().starts_with([';', '#']))
        .count();
    let at = format!("@{callee}(");
    let calls = body
        .lines()
        .filter(|l| l.contains(" call ") && l.contains(&at))
        .count();
    (body.lines().count(), insts, calls)
}

#[test]
fn aes128_callers_call_sbox_instead_of_inlining_it() {
    let ir = key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"));
    let sym = |f| key_gen_ir::symbol(ir, "recant_workloads", "aes128", f);
    let sbox = sym("sbox");
    let (round, expand_key) = (sym("round"), sym("expand_key"));
    for (f, callee, want) in [
        ("round", &sbox, 16),
        ("expand_key", &sbox, 4),
        ("encrypt_block", &round, 2),
        ("encrypt_block", &expand_key, 1),
    ] {
        let (lines, insts, calls) = measured(ir, &sym(f), callee);
        println!("aes128::{f}: {lines} lines, {insts} instructions, {calls} calls of `@{callee}`");
        assert_eq!(calls, want, "aes128::{f} calls `@{callee}`");
        assert!(insts < 2_000, "aes128::{f}: no inlined S-box copies");
    }
    let (_, insts, calls) = measured(ir, &sbox, &sbox);
    println!("aes128::sbox: {insts} instructions");
    assert_eq!(calls, 0);
    for b in 0..=255u8 {
        assert_eq!(aes128::SBOX[usize::from(b)], aes128::sbox(b));
    }
}

#[test]
fn a_call_on_one_arm_an_aliased_pair_and_a_call_of_a_call_run_alike() {
    let ir = ir();
    let (sbox, mul) = (
        recant_lift::scall::proc_name(&aes::sbox(ir)),
        recant_lift::scall::proc_name(&aes::call_sym(ir, "mul")),
    );
    // `sbox(a)` on one arm of a branch on `c`
    let l = lift(ir, &aes::call_sym(ir, "cond_call"));
    assert_eq!(shape(&l), (vec![sbox.clone()], 2, 2));
    // edge bytes: S-box fixed points' neighbours, the reduction bytes, the
    // ends, then a splitmix byte
    let edge: Vec<u32> = [
        0x00, 0x01, 0x02, 0x1b, 0x36, 0x52, 0x63, 0x7f, 0x80, 0x8d, 0xfe, 0xff,
    ]
    .into_iter()
    .chain(
        crate::support::words(4, 0x1031)
            .into_iter()
            .map(|w| w & 0xff),
    )
    .collect();
    let cases: Vec<Vec<u32>> = edge
        .iter()
        .flat_map(|&a| [vec![a, 0], vec![a, 1]])
        .collect();
    let steps = sweep(&l, (&cases, 3), |a| {
        u32::from(native::cond_call(a[0] as u8, a[1] == 1))
    });
    print("calls::cond_call", &l, steps);
    // one value for both of `mul`'s parameters
    let l = lift(ir, &aes::call_sym(ir, "alias_mul"));
    assert_eq!(shape(&l), (vec![mul], 2, 2));
    let cases: Vec<Vec<u32>> = edge.iter().map(|&a| vec![a]).collect();
    let steps = sweep(&l, (&cases, 3), |a| {
        u32::from(native::alias_mul(a[0] as u8))
    });
    print("calls::alias_mul", &l, steps);
    // the first site's value the second site's argument
    let l = lift(ir, &aes::call_sym(ir, "sbox_twice"));
    assert_eq!(shape(&l), (vec![sbox], 4, 4));
    let steps = sweep(&l, (&cases, 3), |a| {
        u32::from(native::sbox_twice(a[0] as u8))
    });
    assert_eq!(native::sbox_twice(0x00), aes128::sbox(0x63));
    print("calls::sbox_twice", &l, steps);
}
