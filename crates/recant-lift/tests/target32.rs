//! The second target (#511) on the lifter's side: the fixture crates'
//! RV32IM IR (`recant-lift-kernels/ir32`, rustc's, committed under a
//! marker line by `recant-ir32`) lifts with the existing forms, the
//! readers taking each width that follows from the
//! pointer from the module's target (`recant_lift::target`). The host's
//! lifts of the same crates are pinned by the other tests; here the RV32IM
//! lifts are pinned, with each function whose verdict differs from the
//! host's named with its reason, and the near misses of the target lines
//! and of each production alternative RV32IM added are refused by name
//! (`tests/support/target32_ir.rs`, which recant-smt's twin reads too).

#[path = "support/edit.rs"]
mod edit;
#[path = "support/grammar_ir.rs"]
#[allow(dead_code)] // the line mutants and near misses serve grammar.rs
mod grammar_ir;
#[path = "support/ir.rs"]
mod ir;
#[path = "support/target32_ir.rs"]
mod target32_ir;

use recant_lift::{Error, lift, lift_with};
use target32_ir::{KERNELS32, OTHERS32, near_misses32, near_misses64};

/// The symbol of the function whose `define` line holds `at`.
fn symbol(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// The lift of `sym`, each slice the lifter names placed at capacity 8
/// (as the scan does), or the refusal.
fn lifted(ir: &str, sym: &str) -> Result<Vec<String>, String> {
    let mut slices: Vec<String> = Vec::new();
    loop {
        let caps: Vec<(&str, u32)> = slices.iter().map(|s| (s.as_str(), 8)).collect();
        let e = match lift_with(ir, sym, &caps) {
            Ok(_) => return Ok(slices),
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

/// The functions of `ir` that lift, each lifted from a module of its own
/// (`target32_ir::small_modules`, the scan's).
fn lifts(ir: &str) -> usize {
    let smalls = target32_ir::small_modules(ir);
    smalls.iter().filter(|(s, m)| lifted(m, s).is_ok()).count()
}

/// The kernels fixture's RV32IM IR: 33 of its 80 functions lift (the
/// host: 33 of 76), and each that lifts on one target only, with its
/// reason.
#[test]
fn the_rv32im_kernels_lift_with_the_existing_forms() {
    assert_eq!(lifts(KERNELS32), 33);
    // the slices are placed, the tables and the local arrays read
    let slices = lifted(KERNELS32, &symbol(KERNELS32, "5crc328checksum("));
    assert_eq!(slices, Ok(vec!["data.0".to_string()]));
    for at in [target32_ir::BLOCK, target32_ir::STATE, target32_ir::POT] {
        assert_eq!(
            lifted(KERNELS32, &symbol(KERNELS32, at)),
            Ok(vec![]),
            "{at}"
        );
    }
    // lifts on RV32IM only: its `usize` result is an `i32` there
    let size = "TrustedRandomAccessNoCoerce4size";
    assert_eq!(lifted(KERNELS32, &symbol(KERNELS32, size)), Ok(vec![]));
    // lifts on the host only: LLVM splits RV32IM's `srem i64` into `sdiv`,
    // `mul` and `sub`, and the two-word form takes no `sub i64`
    let wrap = lifted(KERNELS32, &symbol(KERNELS32, "3q1610wrap_angle("));
    assert!(wrap.is_err_and(|e| e.contains("type `i64`")));
}

/// The suite's, gaps' and outputs' RV32IM IR: 59, 14 and 4 functions lift
/// (the host: 61, 14 and 4); the two of the suite that lift on the host
/// only are refused by name.
#[test]
fn the_rv32im_suite_gaps_and_outputs_lift_with_the_existing_forms() {
    let counts: Vec<(&str, usize)> = OTHERS32.iter().map(|(n, ir)| (*n, lifts(ir))).collect();
    assert_eq!(counts, [("suite", 59), ("gaps", 14), ("outputs", 4)]);
    // the pointer-iterator form reads x86-64's 64-bit offsets, refused by
    // name on a 32-bit target
    let suite = OTHERS32[0].1;
    for at in ["7adler326update(", "7adler328checksum("] {
        let e = lifted(suite, &symbol(suite, at)).expect_err(at);
        assert!(
            e.contains("pointer-iterator values over a slice on a 32-bit target"),
            "{e}"
        );
    }
}

/// Each committed fixture starts with its generated-file marker (PLAYBOOK
/// §4, #533): an LLVM comment that names the crate's root (a file of the
/// repository) and the generator, then rustc's own first line.
#[test]
fn the_rv32im_fixtures_carry_their_generation_marker() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (name, ir) in [("kernels", KERNELS32)].into_iter().chain(OTHERS32) {
        let mut lines = ir.lines();
        let marker = lines.next().expect("a first line");
        let root = marker
            .strip_prefix("; GENERATED from ")
            .and_then(|m| m.strip_suffix(" by crates/recant-lift (recant-ir32); do not edit"))
            .unwrap_or_else(|| panic!("{name}: no marker: `{marker}`"));
        assert!(repo.join(root).is_file(), "{name}: `{root}` is not a file");
        let rustc = lines.next().expect("a second line");
        assert!(
            rustc.starts_with(&format!("; ModuleID = '{name}.")),
            "{name}: `{rustc}`"
        );
    }
}

/// The near misses of the target lines and of each production alternative
/// the 32-bit target added, on RV32IM's IR and on the host's: each refused
/// by name; the functions as rustc wrote them lift.
#[test]
fn near_misses_of_the_second_target_are_refused() {
    let host = ir::ir();
    let ats = [target32_ir::BYTE, target32_ir::STATE, target32_ir::POT];
    for (ir, at) in ats.iter().flat_map(|at| [(KERNELS32, *at), (host, *at)]) {
        assert!(lift(ir, &symbol(ir, at)).is_ok(), "{at} as rustc wrote it");
    }
    let misses32 = near_misses32();
    assert_eq!(misses32.len(), 14);
    let misses64 = near_misses64(host);
    assert_eq!(misses64.len(), 5);
    for (ir, nm) in misses32
        .iter()
        .map(|nm| (KERNELS32, nm))
        .chain(misses64.iter().map(|nm| (host, nm)))
    {
        match lift(&nm.ir, &symbol(ir, nm.at)) {
            Ok(_) => panic!("{}: lifted", nm.what),
            Err(e @ Error::Unsupported { .. }) => {
                assert!(e.to_string().contains(nm.want), "{}: {e}", nm.what)
            }
            Err(e) => panic!("{}: {e}", nm.what),
        }
    }
}
