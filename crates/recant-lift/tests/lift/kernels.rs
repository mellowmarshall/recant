//! The workload kernels and the operator-coverage functions, lifted from
//! the IR rustc emits for the fixture crate and run on the R-MIR
//! interpreter: each result equals the native function's, every ancilla
//! ends zero, and the backward run restores the input state.
//!
//! The `ops_*` functions are real Rust written to reach every operator
//! family of the subset: `sub`, `mul`, `shl`/`lshr`/`ashr` by constants and
//! by run-time amounts at 8 and 32 bits, all ten compares, `select`, the
//! min/max and funnel-shift intrinsics (rotations and true funnel shifts),
//! `sext`/`zext`/`trunc` on `i1`/`i8`/`i16` values, `if` joins with phis,
//! loops inside branches, and both loop-exit polarities.
//! `the_fixture_reaches_every_operator_family` checks that the IR still
//! holds each of them.

#[path = "kernels_ops.rs"]
mod ops;

use crate::support;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift_kernels as k;
use recant_mir::interp::Stop;
use recant_mir::ir::Dir;
use support::{check, check_words, exec, lifted, lifted_gated, words};

/// Every function of the fixture that lifts.
const LIFTED: &[&str] = &[
    "kernels::qr",
    "kernels::qr_a",
    "kernels::qr_b",
    "kernels::qr_c",
    "kernels::qr_d",
    "kernels::crc32_step",
    "kernels::crc32_byte",
    "kernels::qr_rounds_a",
    "kernels::ops_signed",
    "kernels::ops_unsigned",
    "kernels::ops_narrow",
    "kernels::ops_compare",
    "kernels::ops_loop",
    "kernels::ops_shift8",
    "kernels::ops_funnel",
    "kernels::ops_sext",
    "kernels::ops_minmax",
    "kernels::ops_branches",
    "kernels::ops_loops",
    "kernels::ops_join_loop",
    "kernels::ops_inplace",
];

/// A quarter-round wrapper: four words in, one out.
type Word = fn(u32, u32, u32, u32) -> u32;

#[test]
fn quarter_round_words_match_native() {
    let fs: [(&str, Word); 4] = [
        ("kernels::qr_a", k::qr_a),
        ("kernels::qr_b", k::qr_b),
        ("kernels::qr_c", k::qr_c),
        ("kernels::qr_d", k::qr_d),
    ];
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    let w = words(400, 1);
    for (name, native) in fs {
        let l = lifted_gated(&gated, name);
        for i in 0..w.len() {
            let a = [
                w[i],
                w[(i * 7 + 1) % w.len()],
                w[(i * 13 + 2) % w.len()],
                w[(i * 31 + 3) % w.len()],
            ];
            check(&l, name, &a, native(a[0], a[1], a[2], a[3]), 1);
        }
        for e in support::EDGES {
            check(&l, name, &[e; 4], native(e, e, e, e), 1);
        }
    }
}

/// RFC 8439 §2.1.1: the quarter round's test vector.
#[test]
fn quarter_round_rfc_vector() {
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    let input = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];
    let want = [0xea2a_92f4, 0xcb1c_f8ce, 0x4581_472e, 0x5881_c4bb];
    for (name, w) in [
        "kernels::qr_a",
        "kernels::qr_b",
        "kernels::qr_c",
        "kernels::qr_d",
    ]
    .iter()
    .zip(want)
    {
        check(&lifted_gated(&gated, name), name, &input, w, 1);
    }
}

#[test]
fn crc32_step_matches_native() {
    let l = lifted("kernels::crc32_step");
    for crc in words(600, 2) {
        for bit in [false, true] {
            check(
                &l,
                "crc32_step",
                &[crc, u32::from(bit)],
                k::crc32_step(crc, bit),
                1,
            );
        }
    }
}

/// The backward run from any output word `y` gives `y ^ f(x)`: the copy
/// is the only step that touches the output.
#[test]
fn crc32_step_backward_from_another_output() {
    let l = lifted("kernels::crc32_step");
    for (crc, y) in words(200, 3)
        .into_iter()
        .zip(words(200, 4).into_iter().rev())
    {
        let mut s = l.store(&[crc, 1]);
        s[l.out()] = y;
        let back = exec(&l, Dir::Backward, &s, 1).expect("the backward run finishes");
        let mut want = l.store(&[crc, 1]);
        want[l.out()] = y ^ k::crc32_step(crc, true);
        assert_eq!(back, want, "crc {crc:#x}, y {y:#x}");
    }
}

#[test]
fn crc32_byte_matches_native() {
    let l = lifted("kernels::crc32_byte");
    for crc in words(24, 5) {
        for byte in 0..=255u8 {
            check(
                &l,
                "crc32_byte",
                &[crc, u32::from(byte)],
                k::crc32_byte(crc, byte),
                1,
            );
        }
    }
}

/// The entry contract of `crc32_byte(crc: u32, byte: u8)`: no bit of
/// `crc` is known 0, `byte`'s bits from 8 up are, and every other
/// variable (the output and the ancillas) is 0.
#[test]
fn crc32_byte_entry_contract() {
    let l = lifted("kernels::crc32_byte");
    let want: Vec<u32> = [0, 0xffff_ff00]
        .into_iter()
        .chain(std::iter::repeat(u32::MAX))
        .take(l.module.vars.len())
        .collect();
    assert_eq!(l.contract(), want);
}

/// CRC-32 of "123456789" is 0xCBF43926 (the catalogue check value), with
/// every byte through the lifted program, forward.
#[test]
fn crc32_check_value_through_the_lifted_byte_step() {
    let l = lifted("kernels::crc32_byte");
    let mut crc = 0xffff_ffff;
    for b in *b"123456789" {
        let end = exec(&l, Dir::Forward, &l.store(&[crc, u32::from(b)]), 1).expect("finishes");
        crc = end[l.out()];
    }
    assert_eq!(!crc, 0xcbf4_3926);
}

#[test]
fn quarter_round_loop_matches_native() {
    let l = lifted("kernels::qr_rounds_a");
    let w = words(40, 6);
    let ns = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 16, 31, 64, 101];
    for (i, n) in ns.iter().copied().enumerate() {
        for j in 0..w.len() / 4 {
            let s = [
                w[4 * j],
                w[4 * j + 1],
                w[4 * j + 2],
                w[(4 * j + 3 + i) % w.len()],
            ];
            let want = k::qr_rounds_a(s[0], s[1], s[2], s[3], n);
            check(&l, "qr_rounds_a", &[s[0], s[1], s[2], s[3], n], want, n + 1);
        }
    }
}

/// The loop's iteration budget is real: the least budget that lets the
/// run finish is below the trip count (rustc unrolls the loop), and one
/// unit less stops it with `SFuel`.
#[test]
fn quarter_round_loop_needs_its_budget() {
    let l = lifted("kernels::qr_rounds_a");
    let s = l.store(&[1, 2, 3, 4, 20]);
    let least = (0..=20)
        .find(|&b| exec(&l, Dir::Forward, &s, b).is_ok())
        .expect("a budget of the trip count is enough");
    assert!(least > 0, "the loop returns to its top");
    assert_eq!(exec(&l, Dir::Forward, &s, least - 1), Err(Stop::Fuel));
}

/// Every kernel's costs, printed for the record; the uncompute half
/// mirrors the compute half step for step (none under the consuming
/// contract).
#[test]
fn stats() {
    let gated = recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    for name in LIFTED {
        let l = lifted_gated(&gated, name);
        let s = &l.stats;
        let (unc, outs) = match l.contract {
            recant_lift::Contract::Copy => (s.compute, l.outputs.len()),
            recant_lift::Contract::Consume => (0, 0),
        };
        assert_eq!(s.uncompute, unc, "{name}");
        assert_eq!(s.ancillas, l.roles.len(), "{name}");
        assert_eq!(
            l.module.vars.len(),
            l.inputs.len() + outs + s.ancillas,
            "{name}"
        );
        println!("{name}: {s:?}");
    }
}

/// One kernel through the whole compiler: the lifted quarter round on
/// recant-backend and the recant-emu emulator, forward and backward.
#[test]
fn quarter_round_on_the_emulator() {
    let l = lifted("kernels::qr_a");
    let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
    for a in words(60, 7).chunks(4).filter(|a| a.len() == 4) {
        let start = l.store(a);
        let mut end = start.clone();
        end[l.out()] = k::qr_a(a[0], a[1], a[2], a[3]);
        assert_eq!(
            c.run(c.load(&start, EmuDir::Forward), 100_000),
            Outcome::Done(end.clone())
        );
        assert_eq!(
            c.run(c.load(&end, EmuDir::Backward), 100_000),
            Outcome::Done(start)
        );
    }
}

/// Debug info (`-C debuginfo=2`: `#dbg_` records and `!dbg` attachments)
/// does not change what lifts or how: the same R-MIR (value names aside,
/// which rustc numbers differently) and the same costs.
#[test]
fn debug_info_does_not_change_the_lift() {
    let ir = support::ir::ir_host_dbg();
    assert!(ir.contains("#dbg_"), "rustc wrote debug records");
    let gated_with = recant_lift::gate(ir).expect("debug IR passes the gate");
    let gated_without =
        recant_lift::gate(support::ir::ir_host()).expect("fixture IR passes the gate");
    for name in LIFTED {
        let with = recant_lift::lift_gated(&gated_with, name).unwrap_or_else(|e| panic!("{e}"));
        let without = lifted_gated(&gated_without, name);
        assert_eq!(with.module.main, without.module.main, "{name}");
        assert_eq!(with.stats, without.stats, "{name}");
    }
}

#[test]
fn ir_cache_keys_distinguish_debuginfo_and_path_targets() {
    let target = recant_lift::llvm::HOST_TARGET;
    let tmp = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    let base = tmp.join(format!("ir-cache-key-test-{}", std::process::id()));
    let dir_a = base.join("a");
    let dir_b = base.join("b");
    std::fs::create_dir_all(&dir_a).expect("dir_a");
    std::fs::create_dir_all(&dir_b).expect("dir_b");
    let mod_file = base.join("helper.rs");
    let src1 = "pub fn f(x: u32) -> u32 { x.wrapping_add(1) }\n";
    std::fs::write(&mod_file, src1).expect("helper");
    let mod_canon = std::fs::canonicalize(&mod_file).expect("canon helper");
    let body = "pub fn root_add(x: u32) -> u32 { x.wrapping_add(3) }\n";
    let wrapper = format!("#![no_std]\n#[path = {mod_canon:?}]\npub mod helper;\n{body}");
    let lib_a = dir_a.join("lib.rs");
    let lib_b = dir_b.join("lib.rs");
    std::fs::write(&lib_a, &wrapper).expect("lib_a");
    std::fs::write(&lib_b, &wrapper).expect("lib_b");
    let a = lib_a.to_str().expect("utf8");
    let b = lib_b.to_str().expect("utf8");

    let hash_of = |p: &std::path::Path| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.rsplit_once('-'))
            .map(|(_, h)| h.to_string())
            .expect("cache hash")
    };
    let k_a0 = support::ir::cache_path_for(a, "cache_probe", 0, target);
    let k_b0 = support::ir::cache_path_for(b, "cache_probe", 0, target);
    let k_a2 = support::ir::cache_path_for(a, "cache_probe", 2, target);
    let k_b2 = support::ir::cache_path_for(b, "cache_probe", 2, target);
    assert_eq!(k_a0, k_b0, "same temp wrappers share key");
    assert_eq!(k_a2, k_b2, "same dbg2 wrappers share key");
    assert_ne!(k_a0, k_a2, "dbg0 and dbg2 paths differ");
    assert_ne!(hash_of(&k_a0), hash_of(&k_a2), "dbg0/dbg2 hash");

    let ir_a = support::ir::compile_crate_host(a, "cache_probe", 2);
    let ir_b = support::ir::compile_crate_host(b, "cache_probe", 2);
    assert!(k_a2.is_file(), "temp wrapper populates ir cache");
    assert_eq!(ir_a, ir_b, "second wrapper hits cached IR");
    let dir_a_canon = std::fs::canonicalize(&dir_a).expect("canon dir_a");
    let dir_a_str = dir_a_canon.to_str().expect("utf8");
    assert!(!ir_a.contains(dir_a_str), "remapped IR drops tmp dir");
    assert!(ir_a.contains("/recant-tmp"), "remapped IR uses /recant-tmp");

    let src2 = "pub fn f(x: u32) -> u32 { x.wrapping_add(2) }\n";
    std::fs::write(&mod_file, src2).expect("edit");
    let k_a0_edited = support::ir::cache_path_for(a, "cache_probe", 0, target);
    assert_ne!(k_a0, k_a0_edited, "#[path] edit changes key");

    let _ = std::fs::remove_file(&k_a2);
    let _ = std::fs::remove_file(k_a2.with_extension("lock"));
    let _ = std::fs::remove_dir_all(&base);
}

// Functions of several result words (#263), from the third fixture
// (`crates/recant-lift-kernels/src/outputs.rs`, compiled alone as the
// crate `outputs`): the consuming contract for a bijection made of updates
// in place (`recant_lift::consume`), and the near misses that keep the
// copy contract. Each result matches native, and the backward run gives
// the start back.

#[path = "../../../recant-lift-kernels/src/outputs.rs"]
mod outputs_native;
use outputs_native as native;
use recant_lift::{Contract, Lifted};

/// The fixture's IR, compiled once per test binary.
fn outputs_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let src = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../recant-lift-kernels/src/outputs.rs"
        );
        support::ir::compile_crate_host(src, "outputs", 0)
    })
}

fn outputs_lifted(name: &str) -> Lifted {
    recant_lift::lift(outputs_ir(), name).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// `swap_add` (`{ i32, i32 }` in registers) is a bijection of updates in
/// place: lifted consuming, with the output map `[1, 0]` (word 0 is `b`,
/// held by `b`'s variable).
#[test]
fn a_bijection_in_registers_is_consumed_with_its_output_map() {
    let l = outputs_lifted("outputs::swap_add");
    assert_eq!(
        (l.contract, l.outputs.clone()),
        (Contract::Consume, vec![1, 0])
    );
    assert_eq!((l.stats.ancillas, l.stats.uncompute), (0, 0));
    let w = words(300, 41);
    for i in 0..w.len() {
        let (a, b) = (w[i], w[(i * 7 + 1) % w.len()]);
        let (x, y) = native::swap_add(a, b);
        check_words(&l, "swap_add", &[a, b], &[x, y], 1);
    }
}

/// The near misses keep the copy contract, and match native: a word that
/// is a truncation (`drop_bits`: an ancilla), three words to two
/// (`three_to_two`: every update in place, but no permutation), and an
/// input returned twice through a return slot (`twice`).
#[test]
fn near_misses_keep_the_copy_contract() {
    let w = words(200, 43);
    let pick = |i: usize, k: usize| w[(i * (2 * k + 1) + k) % w.len()];
    let l = outputs_lifted("outputs::drop_bits");
    assert_eq!(
        (l.contract, l.outputs.clone()),
        (Contract::Copy, vec![2, 3])
    );
    for i in 0..w.len() {
        let (a, b) = (pick(i, 0), pick(i, 1));
        let (x, y) = native::drop_bits(a, b);
        check_words(&l, "drop_bits", &[a, b], &[x, y], 1);
    }
    let l = outputs_lifted("outputs::three_to_two");
    assert_eq!((l.contract, l.stats.ancillas), (Contract::Copy, 0));
    for i in 0..w.len() {
        let (a, b, c) = (pick(i, 0), pick(i, 1), pick(i, 2));
        let (x, y) = native::three_to_two(a, b, c);
        check_words(&l, "three_to_two", &[a, b, c], &[x, y], 1);
    }
    let l = outputs_lifted("outputs::twice");
    assert_eq!((l.contract, l.stats.ancillas), (Contract::Copy, 0));
    assert_eq!(l.outputs, [3, 4, 5]);
    for i in 0..w.len() {
        let (a, b, c) = (pick(i, 0), pick(i, 1), pick(i, 2));
        let (x, y, z) = native::twice(a, b, c);
        check_words(&l, "twice", &[a, b, c], &[x, y, z], 1);
    }
}
