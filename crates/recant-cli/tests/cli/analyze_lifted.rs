//! `recant analyze --lift` on real lifted kernels (#266): each lifted
//! statement names the `.ll` line of the LLVM instruction it comes from
//! (crates/recant-lift/src/position.rs states which), and, with debug
//! info, its Rust file and line; without debug info, `.ll` lines only;
//! and N_CMOS measured on RV32IM (`--cmos-rv32`).

use crate::lift_support::ir as lift_ir;
use crate::profile::{LIFT_BUDGET, opts};
use crate::support::{Temp, recant, recant_in};
use recant_ast::ast::{Stmt, StmtKind, UpdateOp};
use recant_ast::runs::DEFAULT_FUEL;
use recant_ast::span::{Lines, Span};
use recant_cli::analyze::{analyze, sites};
use recant_cli::exit::Exit;
use recant_energy::{Reference, default_set};
use recant_lift::position::{Debug, RustLine};
use recant_mir::lower::lower;
use recant_syntax::print::print;

/// The kernels crate's root, compiled as the crate `kernels`.
const KERNELS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/lib.rs"
);

/// The kernels' IR with debug info (`-C debuginfo=2`) and without,
/// compiled once per test binary each.
pub(crate) fn kernels_ir(debuginfo: u8) -> &'static str {
    static WITH: recant_meter::Once<String> = recant_meter::Once::new();
    static WITHOUT: recant_meter::Once<String> = recant_meter::Once::new();
    let once = if debuginfo == 0 { &WITHOUT } else { &WITH };
    once.get_or_init(|| lift_ir::compile_crate_default(KERNELS, "kernels", debuginfo))
}

/// The ChaCha source the kernels include.
const CHACHA: &str = include_str!("../../../recant-workloads/src/chacha20.rs");

/// A quarter-round input (the RFC 8439 §2.1.1 test vector).
const QR_IN: [u32; 4] = [0x1111_1111, 0x0102_0304, 0x9b8d_6f43, 0x0123_4567];

/// Every statement of `body`, those inside `if`s and loops included.
fn all(body: &[Stmt]) -> Vec<&Stmt> {
    let mut out = Vec::new();
    for s in body {
        out.push(s);
        match &s.kind {
            StmtKind::If { t, f, .. } => out.extend(all(t).into_iter().chain(all(f))),
            StmtKind::Loop { b, r, .. } => out.extend(all(b).into_iter().chain(all(r))),
            _ => {}
        }
    }
    out
}

/// The 1-based lines of `ir` from `define ... @<sym of func>` to its `}`.
fn body_lines(ir: &str, mangled_part: &str) -> std::ops::RangeInclusive<u32> {
    let lines: Vec<&str> = ir.lines().collect();
    let start = lines
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(mangled_part))
        .expect("the define line");
    let end = start + lines[start..].iter().position(|l| *l == "}").expect("}");
    (start as u32 + 1)..=(end as u32 + 1)
}

/// The LLVM opcode of an instruction line (`tail call @llvm.fshl` as
/// `fshl`), or the terminator's name.
fn opcode(line: &str) -> String {
    let t = line.trim();
    let rhs = t.split_once(" = ").map_or(t, |(_, r)| r);
    let rhs = rhs
        .trim_start_matches("tail call ")
        .trim_start_matches("call ");
    match rhs.find("@llvm.") {
        Some(i) => rhs[i + 6..].split('.').next().unwrap_or("").to_string(),
        None => rhs.split_whitespace().next().unwrap_or("").to_string(),
    }
}

/// ChaCha's quarter round lifted from IR with debug info: every
/// statement of the compute half sits on a line of `qr_a`'s body whose
/// opcode is the statement's own (an in-place `rotl=` on an `fshl` line,
/// `^=` on an `xor`, `+=` on an `add`); the first rotate names the IR's
/// first `fshl` of `qr_a`, and its Rust line is the source's first
/// `.rotate_left(` in chacha20.rs, both found here by text; without its
/// positions the program prints and lowers alike.
#[test]
fn lifted_statements_name_their_llvm_and_rust_lines() {
    let ir = kernels_ir(2);
    let l = recant_lift::lift(ir, "kernels::qr_a").expect("qr_a lifts");
    let index = Lines::new(ir);
    let line = |s: &Span| index.pos(s.start).line;
    let body = body_lines(ir, "7kernels4qr_a");
    let stmts = all(&l.program.procs[0].body);
    assert!(
        stmts.iter().all(|s| s.span != Span::default()),
        "a statement with no line"
    );
    let text = |n: u32| ir.lines().nth(n as usize - 1).expect("a line");
    let mut rotates = Vec::new();
    for s in &stmts {
        let n = line(&s.span);
        assert!(body.contains(&n), "line {n} is outside qr_a");
        let StmtKind::Update { op, .. } = &s.kind else {
            continue;
        };
        let want = match op {
            UpdateOp::Rotl | UpdateOp::Rotr => &["fshl", "fshr"][..],
            UpdateOp::Xor => &["xor", "ret", "add", "fshl"],
            UpdateOp::Add | UpdateOp::Sub => &["add", "sub"],
        };
        let got = opcode(text(n));
        assert!(
            want.contains(&got.as_str()),
            "{op:?} on line {n} `{}`",
            text(n)
        );
        if matches!(op, UpdateOp::Rotl) {
            rotates.push(n);
        }
    }
    let first_fshl = body
        .clone()
        .find(|n| opcode(text(*n)) == "fshl")
        .expect("an fshl in qr_a");
    assert_eq!(rotates.first(), Some(&first_fshl), "the first rotate");
    let rot = CHACHA
        .lines()
        .position(|t| t.contains(".rotate_left("))
        .expect("a rotate");
    let want = RustLine {
        file: "crates/recant-workloads/src/chacha20.rs".to_string(),
        line: rot as u32 + 1,
    };
    assert_eq!(Debug::of(ir).rust_line(first_fshl as usize), Some(want));
    // positions are metadata: without them the program prints and
    // lowers alike
    let mut bare = l.program.clone();
    bare.procs[0].name.span = Span::default();
    strip(&mut bare.procs[0].body);
    assert_ne!(bare, l.program, "the lift carries positions");
    assert_eq!(print(&bare), print(&l.program));
    assert_eq!(lower(&bare).expect("lowers"), l.module);
}

/// `body` with every statement's and condition's span removed.
fn strip(body: &mut [Stmt]) {
    for s in body {
        s.span = Span::default();
        match &mut s.kind {
            StmtKind::If { c, t, f, d } => {
                (c.span, d.span) = (Span::default(), Span::default());
                strip(t);
                strip(f);
            }
            StmtKind::Loop { a, b, r, c } => {
                (a.span, c.span) = (Span::default(), Span::default());
                strip(b);
                strip(r);
            }
            _ => {}
        }
    }
}

/// The analyzer's sites of the lifted quarter round name `.ll` lines with
/// their text and, with debug info, a Rust line in chacha20.rs (the
/// `define` and `ret` lines: `qr_a`'s own lines in the kernels' lib.rs);
/// the same
/// function from IR without debug info names `.ll` lines only. N_CMOS 1
/// makes the round Tier B, so every line is a site.
#[test]
fn lifted_sites_name_ll_lines_and_rust_lines_with_debug_info() {
    for debuginfo in [2, 0] {
        let ir = kernels_ir(debuginfo);
        let file = Temp::with(&format!("qr-{debuginfo}.ll"), ir);
        let f = file.path().to_str().expect("UTF-8 path");
        let o = opts(&QR_IN, DEFAULT_FUEL, LIFT_BUDGET);
        let (a, _) = analyze(f, Some("kernels::qr_a"), false, &o).expect("analyzes");
        assert!(a.lines_of.contains(f), "{}", a.lines_of);
        let ss = sites(
            &a.pisa,
            &a.texts,
            None,
            &default_set(),
            (1, Reference::Given),
        )
        .expect("sites");
        assert!(!ss.is_empty());
        let body = body_lines(ir, "7kernels4qr_a");
        let src = std::fs::read_to_string(KERNELS).expect("the kernels' source");
        let wrapper = 1 + src
            .lines()
            .position(|l| l.starts_with("pub fn qr_a("))
            .expect("qr_a");
        for s in &ss {
            assert!(body.contains(&s.line), "site line {} outside qr_a", s.line);
            let t = &a.texts[&s.line];
            let ll = ir.lines().nth(s.line as usize - 1).expect("a line").trim();
            assert_eq!(t.text, ll, "the site's text is its .ll line");
            match debuginfo {
                0 => assert_eq!(t.rust, None, "no debug info, no Rust line"),
                _ => {
                    let r = t.rust.as_deref();
                    let r = r.unwrap_or_else(|| panic!("line {} `{ll}`: no Rust line", s.line));
                    // the `define` line (main's start and end) and the
                    // `ret` (the result's copy) name the wrapper's own
                    // lines, `fn` to `}`; every other, the ChaCha source
                    let own = (wrapper..wrapper + 3)
                        .map(|n| format!("crates/recant-lift-kernels/src/lib.rs:{n}"))
                        .collect::<Vec<_>>();
                    match ll.starts_with("define ") || ll.starts_with("ret ") {
                        true => assert!(own.iter().any(|w| r == w), "line {}: {r}", s.line),
                        false => assert!(
                            r.starts_with("crates/recant-workloads/src/chacha20.rs:"),
                            "line {}: {r}",
                            s.line
                        ),
                    }
                }
            }
        }
    }
}

/// `--cmos-rv32` against `--cmos-ops`, and without `--lift`: usage
/// errors, before any build.
#[test]
fn cmos_rv32_usage_errors() {
    let f = Temp::with("cmos-usage.ll", "");
    let p = f.path().to_str().expect("UTF-8 path");
    let both = recant(&[
        "analyze",
        p,
        "--lift",
        "f",
        "--cmos-ops",
        "3",
        "--cmos-rv32",
        KERNELS,
    ]);
    assert_eq!(both.code, Exit::Usage, "{both:?}");
    assert!(both.err.contains("measured or given"), "{both:?}");
    let native = recant(&["analyze", p, "--cmos-rv32", KERNELS]);
    assert_eq!(native.code, Exit::Usage, "{native:?}");
    assert!(native.err.contains("needs `--lift`"), "{native:?}");
}

/// The IR must be of the `--cmos-rv32` crate root (src/profile_cmos.rs):
/// the kernels' IR with debug info names its root, so the suite's root is
/// refused; the kernels' IR without debug info names its crate,
/// `kernels`, so a `suite::` function is refused. Both usage errors come
/// before any build.
#[test]
fn cmos_rv32_refuses_ir_of_another_crate() {
    let suite = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../recant-lift-suite/src/lib.rs"
    );
    let dbg = Temp::with("qr-other-root.ll", kernels_ir(2));
    let p = dbg.path().to_str().expect("UTF-8 path");
    let r = recant(&["analyze", p, "--lift", "kernels::qr", "--cmos-rv32", suite]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(
        r.err.contains("was compiled from") && r.err.contains("recant-lift-kernels"),
        "{r:?}"
    );
    let plain = Temp::with("qr-other-crate.ll", kernels_ir(0));
    let p = plain.path().to_str().expect("UTF-8 path");
    let r = recant(&[
        "analyze",
        p,
        "--lift",
        "suite::bits::pop",
        "--cmos-rv32",
        suite,
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(
        r.err
            .contains("of the crate Some(\"kernels\"), not `suite`"),
        "{r:?}"
    );
}

/// The IR must be of the count's target, the default one (#543,
/// src/profile_cmos.rs): the kernels' x86-64 IR, of the right crate and
/// root, is refused by its data layout, a usage error before any build;
/// the same crate's default-target IR passes that check and stops at the
/// next one, a `--store` of 1 word for 4 arguments (also before any build).
#[test]
fn cmos_rv32_refuses_ir_of_another_target() {
    let host = Temp::with(
        "qr-host.ll",
        &lift_ir::compile_crate_host(KERNELS, "kernels", 0),
    );
    let p = host.path().to_str().expect("UTF-8 path");
    let r = recant(&[
        "analyze",
        p,
        "--lift",
        "kernels::qr",
        "--cmos-rv32",
        KERNELS,
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    let want = "is not IR for riscv32im-unknown-none-elf, the target the count is measured on";
    assert!(r.err.contains(want), "{r:?}");
    let default = Temp::with("qr-default.ll", kernels_ir(0));
    let p = default.path().to_str().expect("UTF-8 path");
    let r = recant(&[
        "analyze",
        p,
        "--lift",
        "kernels::qr",
        "--store",
        "1",
        "--cmos-rv32",
        KERNELS,
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("--store has 1 words"), "{r:?}");
}

/// The whole quarter round (`kernels::qr`, RFC 8439 §2.1.1's vector)
/// with N_CMOS measured: 25, the count crates/recant-baseline's
/// `quarter_round_count_is_checked_by_hand` checks by hand, its source
/// `"measured"` at both levels in `analyze --json` (and `"cmos"`) and in
/// `profile --energy --json`, and in `profile --energy`'s text. The crate
/// root is given relative to the working directory, as a user may.
#[test]
#[ignore = "needs Icarus Verilog (Baseline A's tools, scripts/baseline/setup.sh)"]
fn whole_quarter_round_uses_the_measured_count() {
    let f = Temp::with("qr-measured.ll", kernels_ir(0));
    let p = f.path().to_str().expect("UTF-8 path");
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = std::path::Path::new(KERNELS)
        .strip_prefix(here)
        .expect("under the crate");
    let root = root.to_str().expect("UTF-8 path");
    assert!(root.starts_with(".."), "{root}");
    let store = "0x11111111,0x1020304,0x9b8d6f43,0x1234567";
    let common = [
        "--lift",
        "kernels::qr",
        "--store",
        store,
        "--cmos-rv32",
        root,
    ];
    let run = |head: &[&str]| recant_in(here, &[head, &common[..]].concat());
    let measured = "\"n_cmos\":25,\"n_cmos_from\":\"measured\"";
    let a = run(&["analyze", p, "--json"]);
    assert_eq!(a.code, Exit::Ok, "{a:?}");
    assert!(a.out.contains("\"cmos\":\"measured\""), "{}", a.out);
    assert_eq!(a.out.matches(measured).count(), 2, "{}", a.out);
    let j = run(&["profile", p, "--energy", "--json"]);
    assert_eq!(j.code, Exit::Ok, "{j:?}");
    assert_eq!(j.out.matches(measured).count(), 2, "{}", j.out);
    let e = run(&["profile", p, "--energy"]);
    assert_eq!(e.code, Exit::Ok, "{e:?}");
    assert_eq!(
        e.out.matches("N_CMOS = 25 (measured").count(),
        2,
        "{}",
        e.out
    );
}

/// The arrays fixture (`recant-lift-kernels/src/arrays.rs`), compiled once
/// for the default RV32IM target.
const ARRAYS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-kernels/src/arrays.rs"
);

fn arrays_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| lift_ir::compile_crate_default(ARRAYS, "arrays", 0))
}

/// Check one memory-backed lifted array kernel through `recant profile --lift`,
/// `recant analyze --lift` (human and `--json`), and the library `analyze` API:
/// both levels finish cleanly with `Class::Memory > 0`, `Class::Burn == 0`,
/// and empty `erasure_sites`.
fn check_lifted_array_kernel(f: &str, func: &str, cmos_ops: &str) {
    // Profile CLI check (including run-time index stores like arrays::store_index)
    let pr = recant(&["profile", f, "--lift", func, "--budget", "64", "--json"]);
    assert_eq!(pr.code, Exit::Ok, "{func} profile: {pr:?}");
    assert!(
        pr.out.contains(r#""schema":"recant-profile/4""#),
        "{func}: {}",
        pr.out
    );

    // Human table output
    let tbl = recant(&[
        "analyze",
        f,
        "--lift",
        func,
        "--budget",
        "64",
        "--cmos-ops",
        cmos_ops,
    ]);
    assert_eq!(tbl.code, Exit::Ok, "{func} table: {tbl:?}");
    assert!(tbl.out.contains(func), "{func}: {}", tbl.out);
    assert!(
        tbl.out.contains("erasure sites: none (0 burn steps)"),
        "{func}: {}",
        tbl.out
    );
    assert!(
        tbl.out.contains("memory "),
        "{func}: expected memory steps in:\n{}",
        tbl.out
    );

    // JSON output
    let js = recant(&[
        "analyze",
        f,
        "--lift",
        func,
        "--budget",
        "64",
        "--cmos-ops",
        cmos_ops,
        "--json",
    ]);
    assert_eq!(js.code, Exit::Ok, "{func} json: {js:?}");
    assert!(
        js.out.contains(&format!("\"lift\":\"{func}\"")),
        "{func}: {}",
        js.out
    );
    assert!(
        js.out.contains("\"erasure_sites\":[]"),
        "{func}: {}",
        js.out
    );
    assert!(js.out.contains("\"eta_breakeven\":"), "{func}: {}", js.out);

    // Profile API check: both levels finish, memory > 0, burn == 0
    let o = recant_cli::args::RunOpts {
        store: None,
        backward: false,
        engine: recant_cli::args::Engine::Mir,
        fuel: DEFAULT_FUEL,
        budget: LIFT_BUDGET,
        steps: recant_emu::step::DEFAULT_STEPS,
    };
    let (a, exit) = analyze(f, Some(func), false, &o).expect(func);
    assert_eq!(exit, Exit::Ok, "{func}");
    assert!(
        a.profile.rmir.finished() && a.profile.pisa.finished(),
        "{func}"
    );
    assert!(
        a.profile.rmir.get(recant_cli::profile::Class::Memory) > 0,
        "{func}"
    );
    assert!(
        a.profile.pisa.get(recant_cli::profile::Class::Memory) > 0,
        "{func}"
    );
    assert_eq!(
        a.profile.rmir.get(recant_cli::profile::Class::Burn),
        0,
        "{func}"
    );
    assert_eq!(
        a.profile.pisa.get(recant_cli::profile::Class::Burn),
        0,
        "{func}"
    );
    assert!(recant_cli::analyze::erasure_sites(&a).is_empty(), "{func}");
}

/// Fast Tier 1 representative memory-backed lifted kernel (`arrays::store_index`),
/// plus `--cmos-rv32` store-decoding parity checks (before any simulator build).
#[test]
fn lifted_array_kernel_profiles_and_analyzes_with_data_memory() {
    let ir = Temp::with("arrays-mem-tier1.ll", arrays_ir());
    let f = ir.path().to_str().expect("UTF-8 path");
    check_lifted_array_kernel(f, "arrays::store_index", "10");
    // Store-through (#685) kernel classifies both Forward and Uncompute halves
    // and compiles with zero spilled variables.
    check_lifted_array_kernel(f, "arrays::mix", "10");
    let o = recant_cli::args::RunOpts {
        store: None,
        backward: false,
        engine: recant_cli::args::Engine::Mir,
        fuel: DEFAULT_FUEL,
        budget: LIFT_BUDGET,
        steps: recant_emu::step::DEFAULT_STEPS,
    };
    let (a, exit) = analyze(f, Some("arrays::mix"), false, &o).expect("mix");
    assert_eq!(exit, Exit::Ok);
    assert!(a.profile.rmir.u().is_some_and(|u| u > 0.0), "rmir u");
    assert!(a.profile.pisa.u().is_some_and(|u| u > 0.0), "pisa u");
    assert_eq!(a.profile.ancillas.spilled_vars, 0, "mix has no spills");

    // Wrong --store length on a memory-backed function produces the exact same
    // usage error under --cmos-rv32 as under profile/analyze.
    let bad_len = recant(&[
        "analyze",
        f,
        "--lift",
        "arrays::crc32::update_block",
        "--store",
        "1,2",
        "--cmos-rv32",
        ARRAYS,
    ]);
    assert_eq!(bad_len.code, Exit::Usage, "{bad_len:?}");
    assert!(
        bad_len
            .err
            .contains("takes 1 integer arguments (or 9 with 8 array words)"),
        "{bad_len:?}"
    );

    // Non-zero parameter array word is refused before running the RTL harness.
    let nonzero_mem = recant(&[
        "analyze",
        f,
        "--lift",
        "arrays::crc32::update_block",
        "--store",
        "0x12345678,1,0,0,0,0,0,0,0",
        "--cmos-rv32",
        ARRAYS,
    ]);
    assert_eq!(nonzero_mem.code, Exit::Compile, "{nonzero_mem:?}");
    assert!(
        nonzero_mem
            .err
            .contains("non-zero memory inputs are not supported by --cmos-rv32"),
        "{nonzero_mem:?}"
    );
}

/// `--cmos-rv32` on a memory-backed function (`arrays::crc32::update_block`)
/// accepts both integer-only `--store` (implicit zero array) and explicit
/// all-zero array words, matching `profile`/`analyze` store decoding.
#[test]
#[ignore = "needs Icarus Verilog (Baseline A's tools, scripts/baseline/setup.sh)"]
fn cmos_rv32_measures_memory_backed_kernel_with_integer_only_store() {
    let ir = Temp::with("arrays-cmos-measured.ll", arrays_ir());
    let f = ir.path().to_str().expect("UTF-8 path");
    let int_only = recant(&[
        "analyze",
        f,
        "--lift",
        "arrays::crc32::update_block",
        "--store",
        "0x12345678",
        "--cmos-rv32",
        ARRAYS,
        "--json",
    ]);
    assert_eq!(int_only.code, Exit::Ok, "{int_only:?}");
    assert!(
        int_only.out.contains("\"n_cmos_from\":\"measured\""),
        "{}",
        int_only.out
    );
    let with_zeros = recant(&[
        "analyze",
        f,
        "--lift",
        "arrays::crc32::update_block",
        "--store",
        "0x12345678,0,0,0,0,0,0,0,0",
        "--cmos-rv32",
        ARRAYS,
        "--json",
    ]);
    assert_eq!(with_zeros.code, Exit::Ok, "{with_zeros:?}");
    assert_eq!(int_only.out, with_zeros.out);
}

/// Full Tier 2 metered check across all memory-backed lifted beachhead kernels
/// (`arrays::chacha20::rounds`, `arrays::crc32::update_block`,
/// `arrays::aes128::sub_bytes_table`, and `arrays::store_index`).
#[test]
#[ignore = "tier2"]
fn tier2_lifted_array_kernels_profile_and_analyze_with_data_memory() {
    let _budget = recant_meter_budgets::budget!();
    let ir = Temp::with("arrays-mem.ll", arrays_ir());
    let f = ir.path().to_str().expect("UTF-8 path");

    for (func, cmos_ops) in [
        ("arrays::chacha20::rounds", "250"),
        ("arrays::crc32::update_block", "60"),
        ("arrays::aes128::sub_bytes_table", "50"),
        ("arrays::store_index", "10"),
    ] {
        check_lifted_array_kernel(f, func, cmos_ops);
    }
}
