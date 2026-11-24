//! The closed-form erase (#762, `recant_lift::erase`): a lifted program of
//! one counted in-place loop ends with an erase half in place of `inv(C)`.
//! `recant_workloads::crc32::checksum` (the scorecard's entry, RV32IM at
//! cap 43), `kernels::crc32::checksum` (cap 43) and
//! `suite::checksum::crc32c_word` are erased, and run forward and backward
//! on R-MIR and PISA-T against the native function; `chacha20::rounds`
//! (stored words, store-through) is not.

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::FUEL;
use recant_lift::{Contract, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_syntax::ast::{Stmt, StmtKind};
use std::path::Path;

use recant_workloads::crc32 as native;

const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");
const KERNELS: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
const CAP: u32 = 43;
/// The slice's padded data-memory slots at [`CAP`] (#773).
const SLOTS: u32 = 64;

fn sym(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .unwrap_or_else(|| panic!("{at}"));
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// `crates/recant-workloads/src/crc32.rs` alone as the crate
/// `recant_workloads` for RV32IM, as the scorecard compiles it.
fn workloads_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("erase-crc32-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temporary directory");
        let src = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../recant-workloads/src/crc32.rs")
            .canonicalize()
            .expect("crc32.rs");
        let lib = dir.join("lib.rs");
        let root = format!("#![no_std]\n#[path = {src:?}]\npub mod crc32;\n");
        std::fs::write(&lib, root).expect("lib.rs");
        let lib = lib.to_str().expect("utf-8 path");
        let ir = crate::support::ir::compile_crate_default(lib, "recant_workloads", 0);
        std::fs::remove_dir_all(&dir).ok();
        ir
    })
}

fn updates(body: &[Stmt]) -> usize {
    body.iter()
        .map(|s| match &s.kind {
            StmtKind::Update { .. } => 1,
            StmtKind::If { t, f, .. } => updates(t) + updates(f),
            StmtKind::Loop { b, r, .. } => updates(b) + updates(r),
            _ => 0,
        })
        .sum()
}

/// Is there a loop anywhere in `body`?
fn has_loop(body: &[Stmt]) -> bool {
    body.iter().any(|s| match &s.kind {
        StmtKind::Loop { .. } => true,
        StmtKind::If { t, f, .. } => has_loop(t) || has_loop(f),
        _ => false,
    })
}

/// `l`'s erase half: the statements after the copy into `out`.
fn erase_half(l: &Lifted) -> &[Stmt] {
    let body = &l.program.procs[0].body;
    let at = body
        .iter()
        .position(|s| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == "out"))
        .expect("the copy");
    &body[at + 1..]
}

/// Forward and backward on R-MIR and PISA-T, from `start` to `end`.
fn both_ways(
    c: &recant_mir::wf::Checked<'_>,
    b: &recant_backend::Compiled,
    start: &[u32],
    end: &[u32],
    what: &str,
) {
    assert_eq!(
        run(c, Dir::Forward, FUEL, 64, start),
        Ok(end.to_vec()),
        "{what}"
    );
    assert_eq!(
        run(c, Dir::Backward, FUEL, 64, end),
        Ok(start.to_vec()),
        "{what}"
    );
    for (from, to, dir) in [
        (start, end, EmuDir::Forward),
        (end, start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 2_000_000) {
            Outcome::Done(m) => assert_eq!(m, to, "{what} {dir:?}"),
            o => panic!("{what} {dir:?}: {o:?}"),
        }
    }
}

/// The checksum at cap 43 on inputs of 0, 1, 9 and 43 bytes (unused tail
/// words `0xa5`), forward and backward on both machines.
fn check_checksum(l: &Lifted) {
    assert!(l.erased, "erased");
    assert_eq!(l.contract, Contract::Copy);
    assert!(!has_loop(erase_half(l)), "the erase half has no loop");
    assert_eq!(l.stats.uncompute, updates(erase_half(l)));
    assert!(l.stats.uncompute * 4 < l.stats.compute, "{:?}", l.stats);
    let w = l.memory.as_ref().expect("the data memory");
    // #773: the slice pads to 64 slots, so its masked loads need no
    // bounds guard; the padding holds garbage (`0xa5`) the run never reads
    assert_eq!(w.msize(), SLOTS);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    assert!(b.stubs().is_empty(), "no bounds-guard stubs");
    let fox = b"The quick brown fox jumps over the lazy dog";
    for input in [&b""[..], b"a", b"123456789", fox] {
        let mut mem = vec![0xa5u32; SLOTS as usize];
        for (m, &byte) in mem.iter_mut().zip(input) {
            *m = u32::from(byte);
        }
        let mut start = w.store(l, &[input.len() as u32]);
        start.extend_from_slice(&mem);
        let mut end = start.clone();
        end[l.outputs[0]] = native::checksum(input);
        both_ways(&c, &b, &start, &end, &format!("{} bytes", input.len()));
    }
}

#[test]
fn crc32_checksum_at_cap_43_is_erased_and_runs_both_ways() {
    let ir = workloads_ir();
    let s = sym(ir, "16recant_workloads5crc328checksum(");
    let l = recant_lift::lift_with(ir, &s, &[("data.0", CAP)]).expect("lifts");
    check_checksum(&l);
    let k = sym(KERNELS, "7kernels5crc328checksum(");
    let l = recant_lift::lift_with(KERNELS, &k, &[("data.0", CAP)]).expect("lifts");
    check_checksum(&l);
}

#[test]
fn crc32c_word_is_erased_and_runs_both_ways() {
    let s = sym(SUITE, "5suite8checksum11crc32c_word(");
    let l = recant_lift::lift(SUITE, &s).expect("lifts");
    assert!(l.erased);
    assert!(!has_loop(erase_half(&l)));
    // the inputs kept: `C` writes neither input
    let ins = &l.module.vars[..2];
    assert!(
        !l.program.procs[0]
            .body
            .iter()
            .any(|s| matches!(&s.kind, StmtKind::Update { x, .. } if ins.contains(&x.text))),
        "an input is updated"
    );
    let c = l.checked().expect("checked");
    let b = recant_backend::compile(&c).expect("compiles");
    let native = recant_lift_suite::checksum::crc32c_word;
    for (crc, word) in [
        (0xffff_ffff, 0),
        (0, 0),
        (0x1234_5678, 0x9abc_def0),
        (7, u32::MAX),
    ] {
        let start = l.store(&[crc, word]);
        let mut end = start.clone();
        end[l.out()] = native(crc, word);
        both_ways(&c, &b, &start, &end, &format!("{crc:#x} {word:#x}"));
    }
}

#[test]
fn chacha20_rounds_keeps_its_uncompute_half_and_store_through() {
    let s = sym(KERNELS, "7kernels8chacha206rounds(");
    let l = recant_lift::lift_copy(KERNELS, &s).expect("lifts");
    assert!(!l.erased, "stored words: never erased");
    assert_eq!(l.stats.uncompute, l.stats.compute);
    let w = l.memory.as_ref().expect("the data memory");
    assert!(w.outputs.len() >= 2, "{:?}", w.outputs);
    assert!(
        w.outputs.iter().all(|o| *o == w.outputs[0]),
        "store-through: one scratch word"
    );
}
