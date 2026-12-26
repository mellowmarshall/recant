//! C99 results written through scalar pointers (#51) through the clang
//! front: real C99 kernels compiled by clang for RV32IM (`clang -std=c99
//! -O1 --target=riscv32 -march=rv32im -S -emit-llvm`) whose results leave
//! through `uint32_t q[static restrict 1]`, `int32_t acc[static restrict
//! 1]` and `int16_t acc[static restrict 1]` (clang's `noalias`
//! `dereferenceable(N)` pointers: write-only out-parameters with `void`
//! and beside a returned word, read-modify-writes), checked against the
//! compiled C (`clang -std=c99 -O0`) on the R-MIR interpreter and as
//! PISA-T on the backend, forward and backward. A plain `uint32_t *q`
//! (C's pointer that may alias and may be null), `[static 1]` without
//! `restrict` and `restrict` without `[static 1]` are refused by name.
//!
//! Default Tier 1 tests run offline against the committed clang `.ll` and
//! compiled-C golden fixtures under `tests/data/clang_c99/`; live `clang`
//! verification stays inside `#[ignore = "needs clang (host C99 RV32IM
//! parity)"]`.

#[path = "support/clang_c99_golden.rs"]
mod clang_golden;
#[path = "support/clang_c99_mem.rs"]
mod clang_mem;
#[path = "support/clang_c99.rs"]
mod clang_support;

use clang_golden::{parse_golden, wrapped_start_and_expect};
#[cfg(feature = "opt-in")]
use clang_mem::run_reference;
use clang_mem::{assert_inputs_match_golden, check_mem, mask};
use clang_support::refused;
#[cfg(feature = "opt-in")]
use clang_support::{Scratch, compile_native, rv32im_ir};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
#[cfg(feature = "opt-in")]
use recant_lift::clang::normalize_ir;
use recant_lift::clang_golden::parse_inputs;
use recant_lift::clang_golden_suites::SCALARS_SUITE;
use recant_lift::{Lifted, lift_clang};

#[cfg(feature = "opt-in")]
const KERNELS_C: &str = include_str!("data/clang_c99/scalars.c");
#[cfg(feature = "opt-in")]
const REFUSED_C: &str = include_str!("data/clang_c99/scalars_refused.c");

const INPUTS: &str = include_str!("data/clang_c99/scalars_inputs.tsv");
const IR: &str = include_str!("data/clang_c99/scalars_rv32im.ll");
const GOLDEN: &str = include_str!("data/clang_c99/scalars_golden.tsv");
const REFUSED_IR: &str = include_str!("data/clang_c99/scalars_refused_rv32im.ll");

/// `(name, integer inputs' widths, pointer words, results' widths)`: each
/// pointer is one data word, every one stored.
type Spec = (&'static str, &'static [u32], u32, &'static [u32]);

const SPECS: [Spec; 5] = [
    ("divmod10_c", &[32, 32, 32], 2, &[32, 32]),
    ("add_carry_c", &[32, 32, 32, 32], 1, &[32, 32]),
    ("xorshift32_c", &[32], 1, &[32, 32]),
    ("mac_q15_c", &[16, 16, 32], 1, &[32]),
    ("ema_q15_c", &[16, 16], 1, &[16]),
];

fn check_spec(l: &Lifted, (name, inputs, words, outs): Spec) {
    assert_eq!((&l.inputs[..], &l.out_widths[..]), (inputs, outs), "{name}");
    let w = l.memory.as_ref().expect("wrapped data memory");
    assert_eq!(
        (w.msize(), w.memory.words.len() as u32),
        (words, words),
        "{name}"
    );
    assert!(w.memory.words.iter().all(|x| x.stored), "{name}");
}

/// The backend's run of `l` (PISA-T on the emulator) from `args`/`mem`,
/// forward to the compiled C's end and backward to the start.
fn check_backend(l: &Lifted, name: &str, args: &[u32], mem: &[u32], rets: &[u32], stored: &[u32]) {
    let w = l.memory.as_ref().expect("wrapped data memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    let (start, end) = wrapped_start_and_expect(l, name, args, mem, rets, stored);
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 1_000_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{name} {dir:?}"),
            o => panic!("{name} {dir:?}: {o:?}"),
        }
    }
}

fn check_refusals(ir: &str) {
    for (name, at) in [
        ("divmod10_plain", "@divmod10_plain("),
        ("divmod10_static", "@divmod10_static("),
        ("divmod10_restrict", "@divmod10_restrict("),
    ] {
        refused(
            ir,
            name,
            "pointer parameter `%1` that is not `noalias` and `dereferenceable`",
            at,
        );
    }
    let ok = lift_clang(ir, "xorshift32_valid").expect("the valid neighbour lifts");
    check_mem(&ok, "xorshift32_valid", &[], &[1], &[270_369], &[270_369]);
}

#[test]
fn clang_c99_scalar_pointer_kernels_match_compiled_c_both_ways() {
    let inputs = parse_inputs(INPUTS, SCALARS_SUITE.width).expect("authoritative inputs");
    let golden = parse_golden(GOLDEN);
    assert_inputs_match_golden(&inputs, &golden);
    assert_eq!(golden.len(), SPECS.len() * 16);
    for spec in SPECS {
        let name = spec.0;
        let l = lift_clang(IR, name).unwrap_or_else(|e| panic!("{name}: {e}"));
        check_spec(&l, spec);
        let rows: Vec<_> = golden.iter().filter(|r| r.0 == name).collect();
        assert_eq!(rows.len(), 16, "{name}: 16 golden vectors");
        let w = l.memory.as_ref().expect("wrapped data memory");
        for (_, args, mem, rets, stored) in rows {
            for (word, v) in w.memory.words.iter().zip(mem) {
                assert_eq!(*v, mask(*v, word.width), "{name}: golden word width");
            }
            check_mem(&l, name, args, mem, rets, stored);
            check_backend(&l, name, args, mem, rets, stored);
        }
    }
}

#[test]
fn clang_c99_scalar_pointer_refusals_fail_closed_by_name() {
    check_refusals(REFUSED_IR);
}

/// Live end-to-end verification using the host's `clang`: recompiles the
/// RV32IM IR and the native C99 reference, checks exact parity against both
/// committed `.ll` fixtures and the golden table, lifts every kernel
/// forward and backward against the live reference, and checks the
/// refusals live.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs clang (host C99 RV32IM parity)"]
fn live_clang_c99_scalars_match_committed_ir_and_native_c() {
    let s = Scratch::new("scalars", "live");
    let ir = rv32im_ir(&s, "scalars.c", KERNELS_C, "-march=rv32im", &[]);
    let ref_ir = rv32im_ir(&s, "scalars_refused.c", REFUSED_C, "-march=rv32im", &[]);
    assert_eq!(
        normalize_ir(&ir),
        normalize_ir(IR),
        "scalars_rv32im.ll drifted"
    );
    assert_eq!(
        normalize_ir(&ref_ir),
        normalize_ir(REFUSED_IR),
        "scalars_refused_rv32im.ll drifted"
    );
    s.file(SCALARS_SUITE.src, KERNELS_C);
    let harness_src = s.file("harness.c", SCALARS_SUITE.harness);
    let exe = compile_native(&s, &harness_src);
    let inputs = parse_inputs(INPUTS, SCALARS_SUITE.width).expect("authoritative inputs");
    let golden = parse_golden(GOLDEN);
    let got = run_reference(&exe, &inputs, SCALARS_SUITE.width);
    assert_eq!(got.len(), golden.len());
    for spec in SPECS {
        let name = spec.0;
        let l = lift_clang(&ir, name).unwrap_or_else(|e| panic!("live {name}: {e}"));
        check_spec(&l, spec);
        for (row, (rets, stored)) in golden.iter().zip(&got).filter(|(r, _)| r.0 == name) {
            assert_eq!((&row.3, &row.4), (rets, stored), "golden drifted at {name}");
            check_mem(&l, name, &row.1, &row.2, rets, stored);
        }
    }
    check_refusals(&ref_ir);
}
