//! Production `recant_workloads::qmatrix::Fmt::fit` and
//! `recant_workloads::ekf_q16::RangeBearingQ16::innovation` (#1329) on RV32IM
//! LLVM IR from the whole `recant-workloads` library (`key_gen_ir::ir`,
//! `opt-level=1`, `debuginfo=0`) and with `-C debuginfo=2`, sound near misses,
//! and semantic IR mutants. Every lookup is structural (zero hardcoded
//! compiler-chosen SSA names) so every test behaves identically under
//! `CARGO_INCREMENTAL=0` and `1`. Shared between
//! `recant-lift/tests/lift/qmatrix_fit.rs` and
//! `recant-smt/tests/certs/qmatrix_fit.rs`.

use crate::key_gen_ir;
use std::path::Path;
use std::process::Command;

/// The whole `recant-workloads` library compiled with `-C debuginfo=2`,
/// sliced to `Fmt::fit` and `RangeBearingQ16::innovation`.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(tmp_dir).join(format!("qmatrix-fit-dbg2-{}", std::process::id()));
        let out = dir.join("recant_workloads_dbg2.ll");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let flags = recant_lift::llvm::RUSTC_FLAGS;
        let status = Command::new(cargo)
            .current_dir(Path::new(manifest_dir).join("../.."))
            .env("RUSTC_WRAPPER", "")
            .env("RUSTC_WORKSPACE_WRAPPER", "")
            .args(["rustc", "--locked", "--quiet", "-p", "recant-workloads"])
            .args(["--lib", "--no-default-features", "--target"])
            .arg(recant_lift::llvm::RUSTC_TARGET)
            .arg("--target-dir")
            .arg(dir.join("target"))
            .arg("--")
            .arg(format!("--emit=llvm-ir={}", out.display()))
            .args(flags.iter().filter(|f| !["--edition", "2024"].contains(f)))
            .args(["-C", "debuginfo=2"])
            .status()
            .expect("cargo runs");
        assert!(status.success(), "cargo rustc --emit=llvm-ir (dbg2) failed");
        let text = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        let syms = [fit(&text), innovation(&text)];
        let refs: Vec<&str> = syms.iter().map(String::as_str).collect();
        key_gen_ir::slice(&text, &refs)
    })
}

fn method_symbol(ir: &str, module: &str, ty: &str, method: &str) -> String {
    let mod_seg = format!("{}{module}", module.len());
    let tail = format!("{}{ty}{}{method}", ty.len(), method.len());
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains(&mod_seg) && s.ends_with(&tail))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected unique `{module}::{ty}::{method}`, found {matches:?}"
    );
    matches[0].to_string()
}

/// `qmatrix::Fmt::fit`'s symbol in `ir`.
pub fn fit(ir: &str) -> String {
    method_symbol(ir, "qmatrix", "Fmt", "fit")
}

/// `ekf_q16::RangeBearingQ16::innovation`'s symbol in `ir`.
pub fn innovation(ir: &str) -> String {
    method_symbol(ir, "ekf_q16", "RangeBearingQ16", "innovation")
}

fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let ls: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(ls.len(), 1, "one `{what}` line, found {}", ls.len());
    ls[0]
}

fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn edit2(ir: &str, sym: &str, a: (&str, (&str, &str)), b: (&str, (&str, &str))) -> String {
    let one = key_gen_ir::edit_whole(ir, sym, a.0, |l| l.replacen(a.1.0, a.1.1, 1));
    let two = key_gen_ir::edit_whole(&one, sym, b.0, |l| l.replacen(b.1.0, b.1.1, 1));
    key_gen_ir::slice(&two, &[sym])
}

fn def(line: &str) -> &str {
    line.trim_start().split_once(" = ").expect("a definition").0
}

/// Structural handles to the lines of `qmatrix::Fmt::fit`.
pub struct FitLines<'a> {
    pub slot: String,
    pub join_label: String,
    pub head: &'a str,
    pub sel_bias: &'a str,
    pub sel_limit: &'a str,
    pub trunc_i64: &'a str,
    pub err_gep: &'a str,
    pub err_store: &'a str,
    pub ok_gep: &'a str,
    pub ok_store: &'a str,
    pub tag_phi: &'a str,
    pub tag_store: &'a str,
}

/// Locate every key line of `qmatrix::Fmt::fit` structurally.
pub fn fit_lines(body: &str) -> FitLines<'_> {
    let head = unique(body, "define", |l| l.starts_with("define "));
    let slot = head
        .split_whitespace()
        .find(|w| w.starts_with('%'))
        .expect("slot")
        .trim_end_matches(',')
        .to_string();
    let gep = |k: u32| format!("getelementptr inbounds nuw i8, ptr {slot}, i32 {k}");
    let err_gep = unique(body, "Err GEP +1", |l| l.contains(&gep(1)));
    let ok_gep = unique(body, "Ok GEP +8", |l| l.contains(&gep(8)));
    let store_of = |g: &str, what: &str| {
        let p = def(g).to_string();
        unique(body, what, move |l| {
            l.trim_start().starts_with("store ") && l.contains(&format!(", ptr {p},"))
        })
    };
    let tag_phi = unique(body, "tag phi", |l| l.contains(" = phi i8 "));
    let mut last_label = String::new();
    let mut join_label = String::new();
    for l in body.lines() {
        if !l.starts_with(' ') && l.contains(':') {
            last_label = l.split(':').next().unwrap_or("").to_string();
        }
        if l == tag_phi {
            join_label = last_label.clone();
            break;
        }
    }
    assert!(!join_label.is_empty(), "join block label");
    FitLines {
        head,
        sel_bias: unique(body, "bias select", |l| {
            l.contains("select i1 ") && l.contains("9223372036854775808")
        }),
        sel_limit: unique(body, "limit select", |l| {
            l.contains("select i1 ") && l.contains("18446744073709551616")
        }),
        trunc_i64: unique(body, "trunc i128 to i64", |l| {
            l.contains(" = trunc ") && l.contains(" i128 ") && l.contains(" to i64")
        }),
        err_gep,
        err_store: store_of(err_gep, "Err store"),
        ok_gep,
        ok_store: store_of(ok_gep, "Ok store"),
        tag_phi,
        tag_store: unique(body, "tag store", |l| {
            l.trim_start().starts_with("store i8 ") && l.contains(&format!(", ptr {slot},"))
        }),
        slot,
        join_label,
    }
}

/// A real-IR near miss refused by name in both readers. When `wide_two` is
/// `Some(msg)`, the refusal happens inside the `WideTwo` reading (`parse_ret` /
/// `llvm_ret`) after `tag_join` succeeds, so top-level `lift`/`read` reports
/// the first reading's `names` (`type \`i128\``) while `llvm_wide128_two`
/// surfaces `msg` directly.
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub names: String,
    #[allow(dead_code)]
    pub checker_names: Option<&'static str>,
    #[allow(dead_code)]
    pub two64: Option<(&'static str, &'static str)>,
    #[allow(dead_code)]
    pub wide_two: Option<&'static str>,
}

/// Real-IR near misses for 2-arm `i64` tagged-`sret` joins and alignment padding.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let s = fit(ir);
    let body = key_gen_ir::body(ir, &s);
    let q = fit_lines(body);
    let slot = q.slot.clone();
    let ok_ptr = def(q.ok_gep).to_string();
    let ok_val = def(q.trunc_i64).to_string();
    let tag_name = def(q.tag_phi).to_string();
    let no_payload = format!("a tagged return slot `{slot}` arm with no exclusive payload");
    let nm = |what, edited: String, names: String| NearMiss {
        what,
        ir: edited,
        read: s.clone(),
        names,
        checker_names: None,
        two64: None,
        wide_two: None,
    };
    let s_innov = innovation(ir);
    let innov_body = key_gen_ir::body(ir, &s_innov);
    let innov_head = unique(innov_body, "innovation define", |l| {
        l.starts_with("define ")
    });
    let innov_slot = innov_head
        .split_whitespace()
        .find(|w| w.starts_with('%'))
        .expect("innovation slot")
        .trim_end_matches(',');
    let innov_gep4 = unique(innov_body, "innovation Ok GEP +4", |l| {
        l.contains(&format!(
            "getelementptr inbounds nuw i8, ptr {innov_slot}, i32 4"
        ))
    });
    let innov_gep8 = unique(innov_body, "innovation Ok GEP +8", |l| {
        l.contains(&format!(
            "getelementptr inbounds nuw i8, ptr {innov_slot}, i32 8"
        ))
    });
    let innov_gap_ir = {
        let e1 = key_gen_ir::edit_whole(ir, &s_innov, innov_head, |l| {
            l.replacen("sret([12 x i8])", "sret([16 x i8])", 1)
                .replacen("dereferenceable(12)", "dereferenceable(16)", 1)
        });
        let e2 = key_gen_ir::edit_whole(&e1, &s_innov, innov_gep8, |l| {
            l.replacen(", i32 8", ", i32 12", 1)
        });
        let e3 = key_gen_ir::edit_whole(&e2, &s_innov, innov_gep4, |l| {
            l.replacen(", i32 4", ", i32 8", 1)
        });
        key_gen_ir::slice(&e3, &[&s_innov])
    };
    vec![
        nm(
            "misaligned i64 Ok payload at byte 4",
            edit(ir, &s, q.ok_gep, (", i32 8", ", i32 4")),
            format!("a misaligned payload at byte 4 of `{slot}`"),
        ),
        nm(
            "sret([12 x i8]): i64 Ok payload past slot end",
            key_gen_ir::edit(ir, &s, q.head, |l| {
                l.replacen("sret([16 x i8])", "sret([12 x i8])", 1)
                    .replacen("dereferenceable(16)", "dereferenceable(12)", 1)
            }),
            format!("an access of 8 bytes at offset 8 of `{slot}`, past its 12 bytes"),
        ),
        NearMiss {
            what: "sret([24 x i8]): 8 trailing unwritten bytes after i64 payload",
            ir: key_gen_ir::edit(ir, &s, q.head, |l| {
                l.replacen("sret([16 x i8])", "sret([24 x i8])", 1)
                    .replacen("dereferenceable(16)", "dereferenceable(24)", 1)
            }),
            read: s.clone(),
            names: "type `i128`".to_string(),
            checker_names: None,
            two64: None,
            wide_two: Some("24 bytes"),
        },
        NearMiss {
            what: "3-arm tagged sret([16 x i8]) with i32 pair at bytes 8..16 (gap 2..8 refused)",
            ir: innov_gap_ir,
            read: s_innov,
            names: "i64".to_string(),
            checker_names: Some("i64"),
            two64: Some((
                "a return slot word at byte 8 (a gap, padding or an overlap)",
                "the return slot has a gap at bytes 2..8",
            )),
            wide_two: None,
        },
        nm(
            "missing Err arm payload (GEP + store dropped)",
            edit2(
                ir,
                &s,
                (q.err_gep, (q.err_gep, "")),
                (q.err_store, (q.err_store, "")),
            ),
            no_payload.clone(),
        ),
        nm(
            "Err payload at byte 8 clashes with Ok i64 payload bytes 8..16",
            edit(ir, &s, q.err_gep, (", i32 1", ", i32 8")),
            no_payload.clone(),
        ),
        nm(
            "all-zero tag phi (no distinct branch tag)",
            key_gen_ir::edit(ir, &s, q.tag_phi, |l| l.replace("[ 1, ", "[ 0, ")),
            "a tagged return slot that lacks a distinct branch tag".to_string(),
        ),
        nm(
            "missing exit tag store",
            edit(ir, &s, q.tag_store, (q.tag_store, "")),
            "type `i128`".to_string(),
        ),
        nm(
            "extra instruction inside join block",
            key_gen_ir::edit(ir, &s, q.tag_store, |l| {
                format!("{l}\n  %extra = add i8 0, 0")
            }),
            format!("a tagged return join `%{}` with other lines", q.join_label),
        ),
        nm(
            "reserved %tj.* name collides with join rewrite",
            edit2(
                ir,
                &s,
                (q.tag_phi, (&tag_name, "%tj.tag")),
                (q.tag_store, (&tag_name, "%tj.tag")),
            ),
            "a name `%tj.*` the join would make".to_string(),
        ),
        nm(
            "store i64 directly into slot offset 0",
            edit2(
                ir,
                &s,
                (q.ok_gep, (q.ok_gep, "")),
                (
                    q.ok_store,
                    (&format!("ptr {ok_ptr}"), &format!("ptr {slot}")),
                ),
            ),
            format!("a write into `{slot}` outside the join's arms"),
        ),
        nm(
            "Ok payload pointer used twice",
            key_gen_ir::edit(ir, &s, q.ok_store, |l| format!("{l}\n{l}")),
            format!("a pointer `{ok_ptr}` into `{slot}` used other than once"),
        ),
        nm(
            "invalid initializes((0, 17)) past 16-byte sret",
            edit(
                ir,
                &s,
                q.head,
                ("initializes((0, 1))", "initializes((0, 17))"),
            ),
            "invalid `initializes((0, 17))` for 16 bytes".to_string(),
        ),
        nm(
            "store i64 at byte 16 past 16-byte slot",
            edit(ir, &s, q.ok_gep, (", i32 8", ", i32 16")),
            format!("an access of 8 bytes at offset 16 of `{slot}`, past its 16 bytes"),
        ),
        nm(
            "Ok payload writes i64 at offset 0 via GEP +0",
            edit(ir, &s, q.ok_gep, (", i32 8", ", i32 0")),
            format!("a write into `{slot}` outside the join's arms"),
        ),
        nm(
            "Ok payload stores i32 at byte 8 (gap 2..8 is not 4-byte alignment padding)",
            key_gen_ir::edit(ir, &s, q.ok_store, |l| {
                format!(
                    "  %narrow.ok = trunc i64 {ok_val} to i32\n{}",
                    l.replacen(&format!("i64 {ok_val}"), "i32 %narrow.ok", 1)
                        .replacen("align 8", "align 4", 1)
                )
            }),
            format!("a word of `{slot}` partly stored"),
        ),
    ]
}

/// A valid real-IR semantic mutant that both readers read cleanly but disagrees
/// with the native function.
pub struct Mutant {
    pub what: &'static str,
    pub target: &'static str,
    pub ir: String,
    pub sym: String,
}

/// Semantic IR mutants across `qmatrix::Fmt::fit` and
/// `ekf_q16::RangeBearingQ16::innovation`.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let s_fit = fit(ir);
    let q = fit_lines(key_gen_ir::body(ir, &s_fit));
    let s_innov = innovation(ir);
    let innov_half_turn = unique(
        key_gen_ir::body(ir, &s_innov),
        "wrap_angle half turn",
        |l| l.contains("add nsw i64 ") && l.contains("205887"),
    );
    vec![
        Mutant {
            what: "Fmt::fit swaps Q16 and Q32 range bias",
            target: "qmatrix::Fmt::fit",
            ir: edit(
                ir,
                &s_fit,
                q.sel_bias,
                (
                    "i128 9223372036854775808, i128 2147483648",
                    "i128 2147483648, i128 9223372036854775808",
                ),
            ),
            sym: s_fit.clone(),
        },
        Mutant {
            what: "Fmt::fit off-by-one Q32 upper bound (rejects i64::MAX)",
            target: "qmatrix::Fmt::fit",
            ir: edit(
                ir,
                &s_fit,
                q.sel_limit,
                ("18446744073709551616", "18446744073709551615"),
            ),
            sym: s_fit.clone(),
        },
        Mutant {
            what: "Fmt::fit swaps Ok/Err discriminant tags",
            target: "qmatrix::Fmt::fit",
            ir: key_gen_ir::edit(ir, &s_fit, q.tag_phi, |l| {
                l.replacen("[ 1, ", "[ TMP, ", 1)
                    .replacen("[ 0, ", "[ 1, ", 1)
                    .replacen("[ TMP, ", "[ 0, ", 1)
            }),
            sym: s_fit.clone(),
        },
        Mutant {
            what: "Fmt::fit emits DivisionByZero (1) instead of Overflow (0)",
            target: "qmatrix::Fmt::fit",
            ir: edit(ir, &s_fit, q.err_store, ("store i8 0,", "store i8 1,")),
            sym: s_fit,
        },
        Mutant {
            what: "RangeBearingQ16::innovation off-by-one wrap_angle half-turn",
            target: "ekf_q16::RangeBearingQ16::innovation",
            ir: edit(ir, &s_innov, innov_half_turn, ("205887", "205886")),
            sym: s_innov,
        },
    ]
}
