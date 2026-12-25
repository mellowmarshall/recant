//! Production `recant_workloads::q16::div` (#1224) on RV32IM LLVM IR
//! from the whole `recant-workloads` library (`key_gen_ir::ir`,
//! `opt-level=1`, `debuginfo=0`) and from `q16.rs` alone (`debuginfo=0`
//! and `2`), its sound near misses and semantic IR mutants. Every edit
//! finds its line by its shape (no compiler-chosen SSA name is written
//! here) and is sliced to the function (`key_gen_ir::edit`), so each test
//! reads the same under `CARGO_INCREMENTAL=0` and `1`. Shared between
//! `recant-lift/tests/lift/q16_div.rs` and
//! `recant-smt/tests/certs/q16_div.rs`.

use crate::key_gen_ir;
use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

/// `q16.rs` alone, compiled as module `q16` of crate `recant_workloads`
/// for RV32IM with the product flags and `-C debuginfo={dbg}`.
fn standalone(manifest_dir: &str, tmp_dir: &str, dbg: u8) -> String {
    let tag = format!("workloads-q16-standalone-d{dbg}");
    crate::ir::cached_build(
        &tag,
        &[recant_lift::llvm::RUSTC_TARGET.as_bytes(), &[dbg]],
        || {
            let dir = Path::new(tmp_dir).join(format!("q16-div-dbg{dbg}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("temporary directory");
            let q16 = Path::new(manifest_dir)
                .join("../recant-workloads/src/q16.rs")
                .canonicalize()
                .expect("q16.rs");
            let lib = dir.join("lib.rs");
            std::fs::write(
                &lib,
                format!("#![no_std]\n#[path = {q16:?}]\npub mod q16;\n"),
            )
            .expect("lib.rs");
            let out = dir.join("q16.ll");
            let mut remap = OsString::from("--remap-path-prefix=");
            remap.push(&dir);
            remap.push("=/recant-tmp");
            let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
            let status = Command::new(rustc)
                .current_dir(Path::new(manifest_dir).join("../.."))
                .args(["--crate-type=lib", "--crate-name", "recant_workloads"])
                .args([
                    "--emit=llvm-ir",
                    "--target",
                    recant_lift::llvm::RUSTC_TARGET,
                ])
                .args(recant_lift::llvm::RUSTC_FLAGS)
                .args(["-C", &format!("debuginfo={dbg}"), "-o"])
                .arg(&out)
                .arg(&remap)
                .arg(&lib)
                .status()
                .expect("rustc runs");
            assert!(
                status.success(),
                "rustc --emit=llvm-ir (q16.rs, debuginfo={dbg}) failed"
            );
            let text = std::fs::read_to_string(&out).expect("read IR");
            let _ = std::fs::remove_dir_all(&dir);
            text
        },
    )
}

/// `q16.rs` alone at `debuginfo=0`, once per test binary.
pub fn standalone_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| standalone(manifest_dir, tmp_dir, 0))
}

/// `q16.rs` alone at `debuginfo=2`, once per test binary.
pub fn standalone_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| standalone(manifest_dir, tmp_dir, 2))
}

/// `q16::div`'s symbol in `ir`.
pub fn div(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "q16", "div")
}

/// The one line of `body` that `pred` takes.
fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let ls: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(ls.len(), 1, "one `{what}` line, found {}", ls.len());
    ls[0]
}

/// `ir` with line `line` of function `sym` changed from `from` to `to`
/// (once), sliced to the function.
fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

/// `ir` with two lines of function `sym` changed, sliced to it.
fn edit2(ir: &str, sym: &str, a: (&str, (&str, &str)), b: (&str, (&str, &str))) -> String {
    let one = key_gen_ir::edit_whole(ir, sym, a.0, |l| l.replacen(a.1.0, a.1.1, 1));
    let two = key_gen_ir::edit_whole(&one, sym, b.0, |l| l.replacen(b.1.0, b.1.1, 1));
    key_gen_ir::slice(&two, &[sym])
}

/// The value a line defines (`%v` of `%v = ...`).
fn def(line: &str) -> &str {
    line.trim_start().split_once(" = ").expect("a definition").0
}

/// The return slot `%s` of `q16::div` (its `define` line's first
/// parameter) and its lines: the `Err(DivisionByZero)` arm's
/// pointer and store (byte 1 = 1), the `Err(Overflow)` arm's (byte 1 =
/// 0), the `Ok` arm's (bytes 4 to 7), the tag phi and the tag store; and
/// the four-word lines a test edits: `a << 16`, the division, the
/// rounding compare `r >= d - r` and the range check of `narrow`.
pub struct DivLines<'a> {
    pub slot: String,
    pub head: &'a str,
    pub dbz_gep: &'a str,
    pub dbz_store: &'a str,
    pub ovf_gep: &'a str,
    pub ok_gep: &'a str,
    pub tag_phi: &'a str,
    pub tag_store: &'a str,
    pub shl16: &'a str,
    pub sdiv: &'a str,
    pub sge: &'a str,
    pub range: &'a str,
}

/// [`DivLines`] of `q16::div`'s `body`.
pub fn div_lines(body: &str) -> DivLines<'_> {
    let head = unique(body, "define", |l| l.starts_with("define "));
    // the first parameter's name: the first local of the `define` line
    // (its `initializes((0, 1))` holds a comma)
    let slot = head
        .split_whitespace()
        .find(|w| w.starts_with('%'))
        .expect("slot")
        .trim_end_matches(',')
        .to_string();
    let gep = |k: u32| format!("getelementptr inbounds nuw i8, ptr {slot}, i32 {k}");
    let (g1, g4) = (gep(1), gep(4));
    let geps1: Vec<&str> = body.lines().filter(|l| l.contains(&g1)).collect();
    assert_eq!(geps1.len(), 2, "two arms write byte 1");
    let store_of = |g: &str| {
        let p = def(g).to_string();
        unique(body, "payload store", move |l| {
            l.trim_start().starts_with("store ") && l.contains(&format!(", ptr {p},"))
        })
    };
    let (mut dbz, mut ovf) = (None, None);
    for g in geps1 {
        match store_of(g).trim_start().split(',').next() {
            Some("store i8 1") => dbz = Some(g),
            Some("store i8 0") => ovf = Some(g),
            other => panic!("unexpected byte-1 store {other:?}"),
        }
    }
    let dbz_gep = dbz.expect("DivisionByZero");
    DivLines {
        head,
        dbz_gep,
        dbz_store: store_of(dbz_gep),
        ovf_gep: ovf.expect("Overflow"),
        ok_gep: unique(body, "Ok GEP", |l| l.contains(&g4)),
        tag_phi: unique(body, "tag phi", |l| l.contains(" = phi i8 ")),
        tag_store: unique(body, "tag store", |l| {
            l.trim_start().starts_with("store i8 ") && l.contains(&format!(", ptr {slot},"))
        }),
        shl16: unique(body, "shl by 16", |l| {
            l.contains(" = shl nsw i128 ") && l.trim_end().ends_with(", 16")
        }),
        sdiv: unique(body, "sdiv", |l| l.contains(" = sdiv i128 ")),
        sge: unique(body, "rounding compare", |l| {
            l.contains(" = icmp sge i128 ")
        }),
        range: unique(body, "range check", |l| l.contains(" = icmp ult i128 ")),
        slot,
    }
}

/// A sound near miss: the edited IR, the function read and the text the
/// refusal names (both readers refuse it). With `lowered`, the name is
/// the four-word reading's (`wide128_arith::lowered` of each reader): the
/// lifter and the checker give the first reading's refusal when the
/// four-word reading refuses too.
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub names: String,
    pub lowered: bool,
}

/// The near misses of `q16::div`: its three-arm tagged slot's join, its
/// division and its compares.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let s = div(ir);
    let body = key_gen_ir::body(ir, &s);
    let q = div_lines(body);
    let slot = q.slot.clone();
    let (n, d) = q
        .sdiv
        .split_once(" = sdiv i128 ")
        .expect("sdiv")
        .1
        .split_once(", ")
        .expect("operands");
    let no_payload = format!("a tagged return slot `{slot}` arm with no exclusive payload");
    let nm = |what, ir: String, names: String| NearMiss {
        what,
        ir,
        read: s.clone(),
        names,
        lowered: false,
    };
    vec![
        nm(
            "missing Err(DivisionByZero) payload (its pointer and store gone)",
            edit2(
                ir,
                &s,
                (q.dbz_gep, (q.dbz_gep, "")),
                (q.dbz_store, (q.dbz_store, "")),
            ),
            no_payload.clone(),
        ),
        nm(
            "all-zero tag phi",
            key_gen_ir::edit(ir, &s, q.tag_phi, |l| l.replace("[ 1, ", "[ 0, ")),
            "a tagged return slot that lacks a distinct branch tag".to_string(),
        ),
        nm(
            "missing exit tag store",
            edit(ir, &s, q.tag_store, (q.tag_store, "")),
            // neither join takes it (no tag store), so the four-word
            // reading refuses its slot writes and the first refusal stands
            "type `i128`".to_string(),
        ),
        nm(
            "sret([6 x i8]): the Ok payload past the slot",
            key_gen_ir::edit(ir, &s, q.head, |l| {
                l.replacen("sret([8 x i8])", "sret([6 x i8])", 1).replacen(
                    "dereferenceable(8)",
                    "dereferenceable(6)",
                    1,
                )
            }),
            format!("an access of 4 bytes at offset 4 of `{slot}`, past its 6 bytes"),
        ),
        nm(
            "the Ok payload misaligned at byte 2",
            edit(ir, &s, q.ok_gep, (", i32 4", ", i32 2")),
            format!("a misaligned payload at byte 2 of `{slot}`"),
        ),
        nm(
            "the two Err arms write other bytes (1 and 2)",
            edit(ir, &s, q.ovf_gep, (", i32 1", ", i32 2")),
            no_payload,
        ),
        nm(
            "initializes((0, 2)): the walk's own refusal of the nested join",
            edit(
                ir,
                &s,
                q.head,
                ("initializes((0, 1))", "initializes((0, 2))"),
            ),
            "a branch that joins at an outer branch's join".to_string(),
        ),
        nm(
            "sdiv i128 by the dividend itself (self-division)",
            edit(ir, &s, q.sdiv, (&format!(", {d}"), &format!(", {n}"))),
            "`sdiv i128`".to_string(),
        ),
        nm(
            "sdiv i128 by the constant 0",
            edit(ir, &s, q.sdiv, (&format!(", {d}"), ", 0")),
            "`sdiv i128`".to_string(),
        ),
        nm(
            "sdiv exact i128",
            edit(ir, &s, q.sdiv, ("sdiv i128", "sdiv exact i128")),
            "`sdiv i128`".to_string(),
        ),
        nm(
            "udiv i128 (no four-word production)",
            edit(ir, &s, q.sdiv, ("sdiv i128", "udiv i128")),
            "`udiv i128`".to_string(),
        ),
        nm(
            "icmp sgt i128 (unsupported predicate)",
            edit(ir, &s, q.sge, ("icmp sge i128", "icmp sgt i128")),
            "`icmp i128`".to_string(),
        ),
    ]
}

/// A semantic IR mutant: it lifts, both readers read it to one text, and
/// it disagrees with the native function.
pub struct Mutant {
    pub what: &'static str,
    pub sym: String,
    pub ir: String,
}

/// The semantic mutants of `q16::div`.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let s = div(ir);
    let q = div_lines(key_gen_ir::body(ir, &s));
    let shifted = def(q.shl16);
    let (n, _) = q
        .sdiv
        .split_once(" = sdiv i128 ")
        .expect("sdiv")
        .1
        .split_once(", ")
        .expect("operands");
    let m = |what, ir| Mutant {
        what,
        sym: s.clone(),
        ir,
    };
    vec![
        m(
            "q16::div rounds on r < d - r (sge -> slt)",
            edit(ir, &s, q.sge, ("icmp sge i128", "icmp slt i128")),
        ),
        m(
            "q16::div shifts a by 15, not 16",
            edit(ir, &s, q.shl16, (", 16", ", 15")),
        ),
        m(
            "q16::div DivisionByZero discriminant 1 -> 2",
            edit(ir, &s, q.dbz_store, ("store i8 1,", "store i8 2,")),
        ),
        m(
            "q16::div divides a << 16 unnegated for b < 0",
            edit(
                ir,
                &s,
                q.sdiv,
                (&format!("i128 {n},"), &format!("i128 {shifted},")),
            ),
        ),
        m(
            "q16::div range check one short at the bottom",
            edit(ir, &s, q.range, (", -4294967296", ", -4294967295")),
        ),
    ]
}
