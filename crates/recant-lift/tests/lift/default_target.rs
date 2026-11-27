//! The default target (#543): RV32IM (`riscv32im-unknown-none-elf`), the
//! CMOS baseline's target, is `recant_lift::llvm::RUSTC_TARGET`, the target
//! of the product path (`energy.lock`, the bank's traces, the CLI, the core
//! model); x86-64 is `recant_lift::llvm::HOST_TARGET`, which the tests of a
//! reader form, a certificate or a pipeline stage name. Both readers take
//! both. Pinned here, with no solver: the functions that lift on each
//! target, per fixture crate and per workloads module the tests compile as
//! a crate; and the statistics on both targets of the 16 functions whose
//! programs differ between them in their statistics (of the 146 that lift
//! on both, 106 are byte-identical and 13 differ in names or in the memory
//! map only). Each crate is compiled at test time by the toolchain's
//! rustc, so a default that is not RV32IM fails here.

use crate::ir;
use crate::target32_ir;

use recant_lift::lift_with_gated;
use recant_lift::llvm::{HOST_TARGET, RUSTC_TARGET};
use recant_lift::target::Target;
use std::path::Path;

/// The crates: the four fixture crates and the arrays fixture, then each
/// workloads module the tests compile as a crate of its own (the
/// workloads' `deflate` with `huffman`, `inflate` and `lz77`, as
/// `target32.rs` compiles it).
const CRATES: [&str; 12] = [
    "kernels", "suite", "gaps", "outputs", "arrays", "adler32", "q16", "quant", "fir", "iir",
    "chacha20", "deflate",
];

/// The functions that lift on the default target, RV32IM, per crate of
/// [`CRATES`].
const DEFAULT_LIFTS: [(&str, usize); 12] = [
    ("kernels", 34),
    ("suite", 61),
    ("gaps", 14),
    ("outputs", 4),
    ("arrays", 17),
    ("adler32", 2),
    ("q16", 1),
    ("quant", 2),
    ("fir", 1),
    ("iir", 1),
    ("chacha20", 4),
    ("deflate", 2),
];

/// The functions that lift on the host, x86-64, per crate of [`CRATES`].
const HOST_LIFTS: [(&str, usize); 12] = [
    ("kernels", 33),
    ("suite", 61),
    ("gaps", 14),
    ("outputs", 4),
    ("arrays", 16),
    ("adler32", 2),
    ("q16", 1),
    ("quant", 2),
    ("fir", 1),
    ("iir", 1),
    ("chacha20", 3),
    ("deflate", 1),
];

/// A function's statistics (`recant_lift::Stats`): LLVM instructions,
/// ancillas, compute steps, R-MIR instructions.
type Stats = [usize; 4];

/// The 16 functions whose statistics differ between the targets: crate,
/// a part of the `define` line, the statistics on the host and on the
/// default target. The causes, from the lines: x86-64's LLVM unrolls a
/// loop (by 2 in `adler32`, by 4 in `crc32c_word`, by 8 with remainder
/// loops in `ops_loops`, with 3 table lookups in `checksum_table`, wholly
/// in `qr_rounds_a`, `wrong_bound` and `count_lengths`) where RV32IM keeps
/// it and the lifter unrolls or folds it; on RV32IM a table's `i32` index
/// is an instruction (`checksum`, `store_index`, `lookup`); since #545 a `zext` to `i32` whose only use
/// is an access index is part of the access, as the host's `zext` to
/// `i64` (`update_block` and `sub_bytes_table` left this table: their
/// statistics are now the host's, and `checksum_table`'s and
/// `count_lengths`' fell: 84, 92, 217 to 76, 84, 201 and 48, 80, 272 to
/// the host's 32, 64, 240, one LLVM instruction more); `srem i64` is `sdiv`, `mul` and `sub` (`wrap_angle`), and
/// `urem i32` by a value is `udiv`, `mul` and `sub` (`ops_divide`); a
/// branch is a `select` (`ops_signed`, `ops_unsigned`).
/// Since #749 RV32IM's loops of `crc32::checksum` and `crc32c_word` lift
/// in place (a reflected-CRC step, a read-only slice load): 220, 228, 473
/// and 162, 258, 517 fell to 9, 48, 101 and 4, 8, 17; the host's stay
/// unrolled (an `i64` length; an unrolled body that reads earlier bits).
const DIFFER: [(&str, &str, Stats, Stats); 16] = [
    (
        "kernels",
        "7kernels10ops_signed(",
        [30, 17, 28, 57],
        [27, 16, 25, 51],
    ),
    (
        "kernels",
        "7kernels11qr_rounds_a(",
        [57, 16, 61, 123],
        [24, 8, 21, 43],
    ),
    (
        "kernels",
        "7kernels12ops_unsigned(",
        [21, 10, 19, 39],
        [18, 9, 17, 35],
    ),
    (
        "kernels",
        "7kernels9ops_loops(",
        [119, 51, 119, 239],
        [40, 20, 32, 65],
    ),
    (
        "kernels",
        "7kernels3q1610wrap_angle(",
        [10, 317, 415, 831],
        [11, 196, 249, 499],
    ),
    (
        "kernels",
        "7kernels5crc3214checksum_table(",
        [57, 57, 68, 177],
        [21, 52, 68, 169],
    ),
    (
        "kernels",
        "7kernels5crc328checksum(",
        [67, 227, 227, 471],
        // the closed-form erase (#762): `inv(C)`'s 48 updates are 6; the
        // byte step (#765): 8 steps' 40 statements are 33; #777 hoists
        // `kp` out of the loop and loads the byte straight into the
        // state (no `b`: 9 ancillas are 8, 41 compute statements 40);
        // #787's countdown adds `rem ^= len` before the loop (41)
        [67, 8, 41, 48],
    ),
    (
        "suite",
        "5suite7adler326update(",
        // #797: each `% 65521` of a bounded dividend runs 1 or 2
        // restoring steps, not 32 (2431 and 2182 compute statements)
        [47, 73, 207, 433],
        [22, 80, 202, 421],
    ),
    (
        "suite",
        "5suite7adler328checksum(",
        // #797: 1 restoring step per `% 65521` (2704 and 2180)
        [49, 80, 224, 469],
        [20, 80, 196, 409],
    ),
    (
        "suite",
        "5suite8checksum11crc32c_word(",
        [28, 66, 114, 229],
        // the closed-form erase (#762): the inputs kept, `%0` an ancilla
        [13, 5, 8, 13],
    ),
    (
        "gaps",
        "4gaps10ops_divide(",
        [18, 9, 469, 939],
        [19, 9, 339, 679],
    ),
    (
        "gaps",
        "4gaps11wrong_bound(",
        [43, 295, 720, 1441],
        [13, 200, 297, 595],
    ),
    (
        "gaps",
        "4gaps14ops_const_loop(",
        [31, 81, 88, 177],
        [11, 202, 280, 561],
    ),
    (
        "arrays",
        "6arrays7huffman13count_lengths(",
        [128, 32, 64, 240],
        [129, 32, 64, 240],
    ),
    (
        "arrays",
        "6arrays11store_index(",
        [5, 2, 2, 30],
        [4, 2, 2, 30],
    ),
    ("arrays", "6arrays6lookup(", [5, 1, 1, 3], [4, 1, 1, 3]),
];

/// The root of crate `name` of [`CRATES`] and its crate name: a fixture's
/// own root, or a crate root written to `dir` that holds the workloads
/// module (or, for `deflate`, `target32_ir::deflate_crate`'s four).
fn root(name: &str, dir: &Path) -> (String, &'static str) {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let fixture = |f: &str| (format!("{manifest}/../{f}"), name_of(name));
    match name {
        "kernels" => fixture("recant-lift-kernels/src/lib.rs"),
        "suite" => fixture("recant-lift-suite/src/lib.rs"),
        "gaps" => fixture("recant-lift-kernels/src/gaps.rs"),
        "outputs" => fixture("recant-lift-kernels/src/outputs.rs"),
        "arrays" => fixture("recant-lift-kernels/src/arrays.rs"),
        m => {
            let src = Path::new(manifest)
                .join("../recant-workloads/src")
                .canonicalize()
                .expect("the workloads source");
            let src = src.to_str().expect("utf8");
            let text = match m {
                "deflate" => target32_ir::deflate_crate(src),
                _ => format!(
                    "#![no_std]\nextern crate alloc;\n#[path = {:?}]\npub mod {m};\n",
                    format!("{src}/{m}.rs")
                ),
            };
            std::fs::create_dir_all(dir).expect("tmpdir");
            let lib = dir.join("lib.rs");
            std::fs::write(&lib, text).expect("the crate root");
            (lib.to_str().expect("utf8").to_string(), "workloads")
        }
    }
}

/// The crate name a fixture is compiled as.
fn name_of(fixture: &str) -> &'static str {
    match fixture {
        "kernels" => "kernels",
        "suite" => "suite",
        "gaps" => "gaps",
        "outputs" => "outputs",
        _ => "arrays",
    }
}

/// The IR of crate `CRATES[i]` for the default target (`default`) or the
/// host, compiled once per test binary.
fn crate_ir(i: usize, default: bool) -> &'static str {
    static IRS: [recant_meter::Once<String>; 24] = [const { recant_meter::Once::new() }; 24];
    let (target, tag) = match default {
        true => (RUSTC_TARGET, 0),
        false => (HOST_TARGET, 12),
    };
    IRS[i + tag].get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "default-target-{}-{target}-{}",
            CRATES[i],
            std::process::id()
        ));
        let (src, name) = root(CRATES[i], &dir);
        let text = ir::compile_crate_for(&src, name, 0, target);
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

/// The lift of `sym` in `ir`, each slice the lifter names placed at
/// capacity 8 (as the scan and `target32.rs` do), or the refusal.
fn lifted(ir: &str, sym: &str) -> Result<recant_lift::Lifted, String> {
    let mut slices: Vec<String> = Vec::new();
    let gated = recant_lift::gate(ir).map_err(|(line, construct)| {
        recant_lift::Error::Unsupported {
            func: sym.to_string(),
            line,
            construct,
        }
        .to_string()
    })?;
    loop {
        let caps: Vec<(&str, u32)> = slices.iter().map(|s| (s.as_str(), 8)).collect();
        let e = match lift_with_gated(&gated, sym, &caps) {
            Ok(l) => return Ok(l),
            Err(e) => e.to_string(),
        };
        let named = e
            .split("a slice parameter `%")
            .nth(1)
            .and_then(|r| r.split_once("` of run-time length"))
            .map(|(n, _)| n.to_string());
        match named {
            Some(n) if !slices.contains(&n) => slices.push(n),
            _ => return Err(e),
        }
    }
}

/// The functions of `ir` that lift, each from a module of its own
/// (`target32_ir::small_modules`, the scan's), in 8 shares on 8 threads:
/// the arrays fixture's `aes128::ginv` and `aes128::sbox` take about 1.2 s
/// each in a debug build, so they must not run one after the other.
fn lifts(ir: &str) -> usize {
    let smalls = target32_ir::small_modules(ir);
    let smalls = &smalls;
    std::thread::scope(|s| {
        let shares: Vec<_> = (0..8)
            .map(|k| {
                s.spawn(recant_meter::carry(move || {
                    smalls
                        .iter()
                        .skip(k)
                        .step_by(8)
                        .filter(|(sym, m)| lifted(m, sym).is_ok())
                        .count()
                }))
            })
            .collect();
        shares.into_iter().map(|h| h.join().expect("a share")).sum()
    })
}

/// The counts of every crate of [`CRATES`] on one target, a thread each.
fn counts(default: bool) -> Vec<(&'static str, usize)> {
    counts_in(default, false)
}

/// The counts of the selected crates of [`CRATES`] on one target, a thread each.
fn counts_in(default: bool, skip_arrays: bool) -> Vec<(&'static str, usize)> {
    let indices: Vec<usize> = (0..CRATES.len())
        .filter(|&i| !skip_arrays || CRATES[i] != "arrays")
        .collect();
    std::thread::scope(|s| {
        let workers: Vec<_> = indices
            .iter()
            .map(|&i| s.spawn(recant_meter::carry(move || lifts(crate_ir(i, default)))))
            .collect();
        indices
            .into_iter()
            .zip(workers)
            .map(|(i, w)| (CRATES[i], w.join().expect("a crate's count")))
            .collect()
    })
}

/// The default target is RV32IM's and the host x86-64's, both targets the
/// readers take (`recant_lift::target`).
#[test]
fn the_default_target_is_rv32im_and_the_host_is_x86_64() {
    assert_eq!(Target::of_rustc(RUSTC_TARGET), Some(Target::Riscv32));
    assert_eq!(Target::of_rustc(HOST_TARGET), Some(Target::X86_64));
}

/// The functions that lift on the default target across the sample crates
/// (all except `arrays`, whose `aes128` functions run in
/// `tier2_the_default_target_lifts_per_crate`).
#[test]
fn the_default_target_lifts_sample_crates() {
    let want: Vec<(&'static str, usize)> = DEFAULT_LIFTS
        .iter()
        .copied()
        .filter(|(n, _)| *n != "arrays")
        .collect();
    assert_eq!(counts_in(true, true), want);
}

/// The functions that lift on the host across the sample crates;
/// `tier2_the_host_lifts_per_crate` includes `arrays`.
#[test]
fn the_host_lifts_sample_crates() {
    let want: Vec<(&'static str, usize)> = HOST_LIFTS
        .iter()
        .copied()
        .filter(|(n, _)| *n != "arrays")
        .collect();
    assert_eq!(counts_in(false, true), want);
}

/// The functions that lift on the default target, per crate.
#[test]
#[ignore = "tier2"]
fn tier2_the_default_target_lifts_per_crate() {
    let _budget = recant_meter_budgets::budget!();
    assert_eq!(counts(true), DEFAULT_LIFTS);
}

/// The functions that lift on the host, per crate: x86-64 keeps its
/// whole-fixture count.
#[test]
#[ignore = "tier2"]
fn tier2_the_host_lifts_per_crate() {
    let _budget = recant_meter_budgets::budget!();
    assert_eq!(counts(false), HOST_LIFTS);
}

/// The 16 functions whose statistics differ, on both targets side by side.
#[test]
fn the_functions_that_differ_have_their_statistics_on_both_targets() {
    let stats = |default: bool, krate: &str, at: &str| -> Stats {
        let i = CRATES.iter().position(|c| *c == krate).expect("a crate");
        let ir = crate_ir(i, default);
        let line = ir
            .lines()
            .find(|l| l.starts_with("define ") && l.contains(at))
            .unwrap_or_else(|| panic!("{at}"));
        let rest = &line[line.find(" @").expect("@") + 2..];
        let sym = &rest[..rest.find('(').expect("(")];
        let s = lifted(ir, sym)
            .unwrap_or_else(|e| panic!("{at}: {e}"))
            .stats;
        [
            s.llvm_instructions,
            s.ancillas,
            s.compute,
            s.rmir_instructions,
        ]
    };
    for (krate, at, host, default) in DIFFER {
        assert_ne!(host, default, "{at}");
        assert_eq!(
            (stats(false, krate, at), stats(true, krate, at)),
            (host, default),
            "{at}"
        );
    }
}
