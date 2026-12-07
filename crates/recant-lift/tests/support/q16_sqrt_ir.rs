//! Production `recant_workloads::q16::sqrt_round` (with `q16::isqrt`
//! inlined) and `recant_workloads::q16::sqrt` (#1211) on RV32IM LLVM IR
//! from the whole `recant-workloads` library (`key_gen_ir::ir`,
//! `opt-level=1`, `debuginfo=0`) and from `q16.rs` alone (`debuginfo=0`
//! and `2`), their sound near misses and semantic IR mutants. Every edit
//! finds its line by its shape (no compiler-chosen SSA name is written
//! here) and is sliced to its function (`key_gen_ir::edit`), so each test
//! reads the same under `CARGO_INCREMENTAL=0` and `1`. Shared between
//! `recant-lift/tests/lift/q16_sqrt.rs` and
//! `recant-smt/tests/certs/q16_sqrt.rs`.

use crate::key_gen_ir;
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
            let dir = Path::new(tmp_dir).join(format!("q16-sqrt-dbg{dbg}-{}", std::process::id()));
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

/// `q16::sqrt_round`'s symbol in `ir`.
pub fn sqrt_round(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "q16", "sqrt_round")
}

/// `q16::sqrt`'s symbol in `ir`.
pub fn sqrt(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "q16", "sqrt")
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

/// `sqrt_round`'s rounding compare `v - r*r > r`: the `icmp ugt i128`
/// whose first operand a `sub i128` defines.
fn rounding(body: &str) -> &str {
    unique(body, "rounding compare", |l| {
        let Some((_, rest)) = l.split_once(" = icmp ugt i128 ") else {
            return false;
        };
        let lhs = rest.split(',').next().unwrap_or("");
        body.lines()
            .any(|m| m.trim_start().starts_with(&format!("{lhs} = sub ")) && m.contains(" i128 "))
    })
}

/// The return slot `%s` of `q16::sqrt` (its `define` line's last word of
/// its first parameter) and its lines: the `Err(NotPositiveDefinite)`
/// arm's pointer and store (byte 1 = 2), the `Err(Overflow)` arm's (byte
/// 1 = 0), the `Ok` arm's (bytes 4 to 7), the tag phi and the tag store.
pub struct SqrtLines<'a> {
    pub slot: String,
    pub npd_gep: &'a str,
    pub npd_store: &'a str,
    pub ovf_gep: &'a str,
    pub ok_gep: &'a str,
    pub ok_store: &'a str,
    pub tag_phi: &'a str,
    pub tag_store: &'a str,
    pub shl16: &'a str,
}

/// [`SqrtLines`] of `q16::sqrt`'s `body`.
pub fn sqrt_lines(body: &str) -> SqrtLines<'_> {
    let head = unique(body, "define", |l| l.starts_with("define "));
    let first = head
        .split_once('(')
        .expect("params")
        .1
        .split(',')
        .next()
        .expect("param");
    let slot = first.split_whitespace().last().expect("slot").to_string();
    let gep = |k: u32| format!("getelementptr inbounds nuw i8, ptr {slot}, i32 {k}");
    let (g1, g4) = (gep(1), gep(4));
    let geps1: Vec<&str> = body.lines().filter(|l| l.contains(&g1)).collect();
    assert_eq!(geps1.len(), 2, "two arms write byte 1");
    let store_of = |g: &str, ty: &str| {
        let p = def(g).to_string();
        unique(body, "payload store", move |l| {
            l.trim_start().starts_with(&format!("store {ty} "))
                && l.contains(&format!(", ptr {p},"))
        })
    };
    let (mut npd, mut ovf) = (None, None);
    for g in geps1 {
        match store_of(g, "i8").trim_start().split(',').next() {
            Some("store i8 2") => npd = Some(g),
            Some("store i8 0") => ovf = Some(g),
            other => panic!("unexpected byte-1 store {other:?}"),
        }
    }
    let (npd_gep, ovf_gep) = (npd.expect("NotPositiveDefinite"), ovf.expect("Overflow"));
    let ok_gep = unique(body, "Ok GEP", |l| l.contains(&g4));
    SqrtLines {
        npd_store: store_of(npd_gep, "i8"),
        ok_store: store_of(ok_gep, "i32"),
        tag_phi: unique(body, "tag phi", |l| l.contains(" = phi i8 ")),
        tag_store: unique(body, "tag store", |l| {
            l.trim_start().starts_with("store i8 ") && l.contains(&format!(", ptr {slot},"))
        }),
        shl16: unique(body, "shl by 16", |l| {
            l.contains(" = shl nuw nsw i128 ") && l.trim_end().ends_with(", 16")
        }),
        slot,
        npd_gep,
        ovf_gep,
        ok_gep,
    }
}

/// A sound near miss: the edited IR, the function read, the text the
/// refusal names, and whether the checker refuses it too (the checker
/// reads the unrolling the lifter states, so a loop the lifter cannot
/// bound is the lifter's refusal alone).
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub names: String,
    pub both: bool,
}

/// The near misses of `q16::sqrt` (its tagged slot's join) and of
/// `q16::sqrt_round` (its four-word loops and lines).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let (s, r) = (sqrt(ir), sqrt_round(ir));
    let (sb, rb) = (key_gen_ir::body(ir, &s), key_gen_ir::body(ir, &r));
    let q = sqrt_lines(sb);
    let slot = q.slot.clone();
    let head = unique(sb, "define", |l| l.starts_with("define "));
    let arg = head
        .rsplit_once("i32 noundef ")
        .expect("i32 a")
        .1
        .split(')')
        .next()
        .expect("a");
    let shift2 = unique(rb, "first loop's shift", |l| {
        l.contains(" = lshr i128 ") && l.trim_end().ends_with(", 2") && {
            let src = l.split_once("lshr i128 ").map(|x| x.1).unwrap_or("");
            let src = src.split(',').next().unwrap_or("");
            rb.lines()
                .any(|m| m.contains(&format!(" {src}, ")) && m.contains(" = icmp ugt i128 "))
        }
    });
    let ugt = rounding(rb);
    let (ul, ur) = ugt
        .split_once(" = icmp ugt i128 ")
        .expect("ugt")
        .1
        .split_once(", ")
        .expect("operands");
    let no_payload = format!("a tagged return slot `{slot}` arm with no exclusive payload");
    let nm = |what, read: &String, ir: String, names: String, both| NearMiss {
        what,
        ir,
        read: read.clone(),
        names,
        both,
    };
    let no_tag = "a tagged return slot that lacks a distinct branch tag".to_string();
    vec![
        nm(
            "missing Err(NotPositiveDefinite) payload (its pointer and store gone)",
            &s,
            edit2(
                ir,
                &s,
                (q.npd_gep, (q.npd_gep, "")),
                (q.npd_store, (q.npd_store, "")),
            ),
            no_payload.clone(),
            true,
        ),
        nm(
            "all-zero tag phi",
            &s,
            key_gen_ir::edit(ir, &s, q.tag_phi, |l| l.replace("[ 1, ", "[ 0, ")),
            no_tag.clone(),
            true,
        ),
        nm(
            "a run-time tag (trunc i32 to i8) on one arm",
            &s,
            edit2(
                ir,
                &s,
                (
                    q.npd_store,
                    (
                        q.npd_store.trim_start(),
                        &format!(
                            "%tag.dyn = trunc i32 {arg} to i8\n  {}",
                            q.npd_store.trim_start()
                        ),
                    ),
                ),
                (q.tag_phi, ("[ 1, ", "[ %tag.dyn, ")),
            ),
            no_tag,
            true,
        ),
        nm(
            "missing exit tag store",
            &s,
            edit(ir, &s, q.tag_store, (q.tag_store, "")),
            // each reader's own refusal of a slot write outside the return
            "the block that returns".to_string(),
            true,
        ),
        nm(
            "sret([6 x i8]): the Ok payload past the slot",
            &s,
            key_gen_ir::edit(ir, &s, head, |l| {
                l.replacen("sret([8 x i8])", "sret([6 x i8])", 1).replacen(
                    "dereferenceable(8)",
                    "dereferenceable(6)",
                    1,
                )
            }),
            format!("an access of 4 bytes at offset 4 of `{slot}`, past its 6 bytes"),
            true,
        ),
        nm(
            "the Ok payload misaligned at byte 2",
            &s,
            edit(ir, &s, q.ok_gep, (", i32 4", ", i32 2")),
            format!("a misaligned payload at byte 2 of `{slot}`"),
            true,
        ),
        nm(
            "Err(NotPositiveDefinite) payload at byte 5 shares a byte with Ok",
            &s,
            edit(ir, &s, q.npd_gep, (", i32 1", ", i32 5")),
            no_payload.clone(),
            true,
        ),
        nm(
            "the two Err arms write other bytes (1 and 2)",
            &s,
            edit(ir, &s, q.ovf_gep, (", i32 1", ", i32 2")),
            no_payload,
            true,
        ),
        nm(
            "a tag byte overwritten in an arm",
            &s,
            edit(
                ir,
                &s,
                q.ok_store,
                (
                    q.ok_store.trim_start(),
                    &format!(
                        "{}\n  store i8 1, ptr {slot}, align 4",
                        q.ok_store.trim_start()
                    ),
                ),
            ),
            format!("a write into `{slot}` outside the join's arms"),
            true,
        ),
        nm(
            "a non-terminating loop: lshr i128 by 0",
            &r,
            edit(ir, &r, shift2, (", 2", ", 0")),
            "no trip-count bound the lifter can state".to_string(),
            false,
        ),
        nm(
            "a loop that shifts its four-word value left",
            &r,
            edit(ir, &r, shift2, ("lshr i128", "shl i128")),
            "no trip-count bound the lifter can state".to_string(),
            false,
        ),
        nm(
            "icmp sgt i128 (unsupported predicate)",
            &r,
            edit(ir, &r, ugt, ("icmp ugt i128", "icmp sgt i128")),
            "`icmp i128`".to_string(),
            true,
        ),
        nm(
            "icmp ugt i128 of a value with itself",
            &r,
            edit(
                ir,
                &r,
                ugt,
                (&format!("{ul}, {ur}"), &format!("{ul}, {ul}")),
            ),
            "`icmp i128`".to_string(),
            true,
        ),
        nm(
            "udiv i128 (no four-word production)",
            &r,
            edit(ir, &r, shift2, ("lshr i128", "udiv i128")),
            "`udiv i128`".to_string(),
            true,
        ),
    ]
}

/// A semantic IR mutant: it lifts, both readers read it to one text, and
/// it disagrees with the native function.
pub struct Mutant {
    pub what: &'static str,
    pub fn_name: &'static str,
    pub sym: String,
    pub ir: String,
}

/// The semantic mutants of `q16::sqrt_round` and `q16::sqrt`.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let (s, r) = (sqrt(ir), sqrt_round(ir));
    let (sb, rb) = (key_gen_ir::body(ir, &s), key_gen_ir::body(ir, &r));
    let q = sqrt_lines(sb);
    let ugt = rounding(rb);
    let square = unique(rb, "r * r", |l| l.contains(" = mul i128 "));
    vec![
        Mutant {
            what: "q16::sqrt_round rounds on v - r*r < r (ugt -> ult)",
            fn_name: "q16::sqrt_round",
            sym: r.clone(),
            ir: edit(ir, &r, ugt, ("icmp ugt i128", "icmp ult i128")),
        },
        Mutant {
            what: "q16::sqrt_round squares by r + r (mul -> add)",
            fn_name: "q16::sqrt_round",
            sym: r.clone(),
            ir: edit(ir, &r, square, ("mul i128", "add i128")),
        },
        Mutant {
            what: "q16::sqrt NotPositiveDefinite discriminant 2 -> 0",
            fn_name: "q16::sqrt",
            sym: s.clone(),
            ir: edit(ir, &s, q.npd_store, ("store i8 2,", "store i8 0,")),
        },
        Mutant {
            what: "q16::sqrt shifts a by 15, not 16",
            fn_name: "q16::sqrt",
            sym: s.clone(),
            ir: edit(ir, &s, q.shl16, (", 16", ", 15")),
        },
    ]
}
