//! Real `aarch64-unknown-linux-gnu` LLVM IR fixtures compiled from
//! `crates/recant-workloads/src/` with `rustc` and
//! `recant_lift::llvm::RUSTC_FLAGS`, plus canonical-position target-gate
//! refusal mutations (#1129).
//!
//! Shared between `recant-lift/tests/lift/aarch64.rs` and
//! `recant-smt/tests/certs/aarch64.rs`.
#![allow(dead_code)]

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

pub const TARGET: &str = "aarch64-unknown-linux-gnu";

const MODULES: [&str; 8] = [
    "crc32", "pid", "fir", "iir", "chacha20", "poly1305", "wavelet", "sha256",
];

pub const KERNELS: [(&str, &str); 5] = [
    ("crc32", "update_byte"),
    ("pid", "PidQ15::step"),
    ("poly1305", "carry"),
    ("wavelet", "haar_step_int"),
    ("sha256", "round"),
];

fn build_workloads(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-aarch64-d{debuginfo}");
    let mut keys: Vec<Vec<u8>> = vec![TARGET.as_bytes().to_vec(), vec![debuginfo]];
    for f in recant_lift::llvm::RUSTC_FLAGS {
        keys.push(f.as_bytes().to_vec());
    }
    let src_paths: Vec<(&str, std::path::PathBuf)> = MODULES
        .iter()
        .map(|&m| {
            let p = Path::new(manifest_dir)
                .join(format!("../recant-workloads/src/{m}.rs"))
                .canonicalize()
                .unwrap_or_else(|e| panic!("{m}.rs: {e}"));
            keys.push(m.as_bytes().to_vec());
            keys.push(std::fs::read(&p).unwrap_or_else(|e| panic!("read {m}.rs: {e}")));
            (m, p)
        })
        .collect();
    let key_refs: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
    crate::ir::cached_build(&tag, &key_refs, || {
        let dir = Path::new(tmp_dir).join(format!("{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temporary directory");
        let mut root = String::from("#![no_std]\nextern crate alloc;\n");
        for (m, p) in &src_paths {
            root.push_str(&format!("#[path = {p:?}]\npub mod {m};\n"));
        }
        let lib = dir.join("lib.rs");
        std::fs::write(&lib, root).expect("write lib.rs");
        let out = dir.join("workloads.ll");
        let mut remap = OsString::from("--remap-path-prefix=");
        remap.push(&dir);
        remap.push("=/recant-tmp");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let ws = Path::new(manifest_dir).join("../..");
        let status = Command::new(rustc)
            .current_dir(ws)
            .arg("--crate-type=lib")
            .args(["--crate-name", "workloads", "--emit=llvm-ir"])
            .args(["--target", TARGET])
            .args(recant_lift::llvm::RUSTC_FLAGS)
            .args(["-C", &format!("debuginfo={debuginfo}"), "-o"])
            .arg(&out)
            .arg(&remap)
            .arg(&lib)
            .status()
            .expect("rustc runs");
        assert!(status.success(), "rustc failed for {TARGET} d{debuginfo}");
        let text = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        text
    })
}

pub fn ir(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> &'static str {
    static D0: recant_meter::Once<String> = recant_meter::Once::new();
    static D2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match debuginfo {
        0 => &D0,
        2 => &D2,
        _ => panic!("unsupported debuginfo={debuginfo}"),
    };
    slot.get_or_init(|| build_workloads(manifest_dir, tmp_dir, debuginfo))
}

pub fn compile_workloads(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    ir(manifest_dir, tmp_dir, debuginfo).to_string()
}

pub fn find_symbol(ir: &str, module: &str, func: &str) -> String {
    let mod_tag = format!("{}{module}", module.len());
    let fn_tag: String = func
        .split("::")
        .map(|part| format!("{}{part}", part.len()))
        .collect();
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains(&mod_tag) && s.ends_with(&fn_tag))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected unique symbol for {module}::{func}, got {matches:?}"
    );
    matches[0].to_string()
}

fn fn_attr_group(ir: &str, sym: &str) -> String {
    let needle = format!("@{sym}(");
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(&needle))
        .unwrap_or_else(|| panic!("define @{sym} not found"));
    line.split_whitespace()
        .find(|w| w.starts_with('#'))
        .unwrap_or_else(|| panic!("no attribute group on {line}"))
        .to_string()
}

fn replace_first(ir: &str, needle: &str, repl: &str, what: &str) -> String {
    assert!(ir.contains(needle), "missing needle for {what}: {needle}");
    ir.replacen(needle, repl, 1)
}

fn edit_define(ir: &str, sym: &str, f: impl Fn(&str) -> String) -> String {
    let needle = format!("@{sym}(");
    let mut found = false;
    let out: Vec<String> = ir
        .lines()
        .map(|l| {
            if !found && l.starts_with("define ") && l.contains(&needle) {
                found = true;
                f(l)
            } else {
                l.to_string()
            }
        })
        .collect();
    assert!(found, "define @{sym} not found");
    out.join("\n") + "\n"
}

fn insert_in_entry(ir: &str, sym: &str, inst: &str) -> String {
    let needle = format!("@{sym}(");
    let mut in_fn = false;
    let mut inserted = false;
    let mut out = Vec::new();
    for l in ir.lines() {
        out.push(l.to_string());
        if !in_fn && l.starts_with("define ") && l.contains(&needle) {
            in_fn = true;
        } else if in_fn && !inserted && l.trim() == "start:" {
            out.push(inst.to_string());
            inserted = true;
        }
    }
    assert!(inserted, "start block in @{sym} not found");
    out.join("\n") + "\n"
}

fn edit_attr_group(ir: &str, grp_prefix: &str, needle: &str, repl: &str, what: &str) -> String {
    let mut found = false;
    let out: Vec<String> = ir
        .lines()
        .map(|l| {
            if !found && l.starts_with(grp_prefix) {
                assert!(
                    l.contains(needle),
                    "missing needle for {what}: {needle} in {l}"
                );
                found = true;
                l.replacen(needle, repl, 1)
            } else {
                l.to_string()
            }
        })
        .collect();
    assert!(found, "attribute group {grp_prefix} not found for {what}");
    out.join("\n") + "\n"
}

pub fn target_refusals(
    ir: &str,
    crc_sym: &str,
    pid_sym: &str,
) -> Vec<(&'static str, String, String)> {
    let grp = fn_attr_group(ir, crc_sym);
    let grp_prefix = format!("attributes {grp} = {{ ");
    let mut out = Vec::new();
    out.push((
        "bad datalayout",
        crc_sym.to_string(),
        replace_first(
            ir,
            "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32",
            "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S64-Fn32",
            "bad datalayout",
        ),
    ));
    out.push((
        "bad triple",
        crc_sym.to_string(),
        replace_first(
            ir,
            "target triple = \"aarch64-unknown-linux-gnu\"",
            "target triple = \"x86_64-unknown-linux-gnu\"",
            "bad triple",
        ),
    ));
    out.push((
        "duplicate triple",
        crc_sym.to_string(),
        replace_first(
            ir,
            "target triple = \"aarch64-unknown-linux-gnu\"",
            "target triple = \"aarch64-unknown-linux-gnu\"\ntarget triple = \"aarch64-unknown-linux-gnu\"",
            "duplicate triple",
        ),
    ));
    out.push((
        "wrong target-cpu",
        crc_sym.to_string(),
        edit_attr_group(
            ir,
            &grp_prefix,
            "\"target-cpu\"=\"generic\"",
            "\"target-cpu\"=\"x86-64\"",
            "wrong target-cpu",
        ),
    ));
    out.push((
        "wrong frame-pointer",
        crc_sym.to_string(),
        edit_attr_group(
            ir,
            &grp_prefix,
            "\"frame-pointer\"=\"non-leaf\"",
            "\"frame-pointer\"=\"all\"",
            "wrong frame-pointer",
        ),
    ));
    out.push((
        "disallowed nonlazybind",
        crc_sym.to_string(),
        edit_attr_group(
            ir,
            &grp_prefix,
            "nounwind ",
            "nounwind nonlazybind ",
            "disallowed nonlazybind",
        ),
    ));
    out.push((
        "disallowed dso_local",
        crc_sym.to_string(),
        edit_define(ir, crc_sym, |l| {
            assert!(
                l.starts_with("define noundef i32 "),
                "unexpected define header: {l}"
            );
            l.replacen("define ", "define dso_local ", 1)
        }),
    ));
    out.push((
        "disallowed signext i8",
        crc_sym.to_string(),
        edit_define(ir, crc_sym, |l| {
            assert!(l.contains("i8 noundef %byte"), "missing i8 param in {l}");
            l.replacen("i8 noundef %byte", "i8 noundef signext %byte", 1)
        }),
    ));
    out.push((
        "disallowed zeroext i8",
        crc_sym.to_string(),
        edit_define(ir, crc_sym, |l| {
            assert!(l.contains("i8 noundef %byte"), "missing i8 param in {l}");
            l.replacen("i8 noundef %byte", "i8 noundef zeroext %byte", 1)
        }),
    ));
    out.push((
        "disallowed fp instruction",
        crc_sym.to_string(),
        insert_in_entry(ir, crc_sym, "  %fp = fadd float 0.0, 0.0"),
    ));
    let pid_needle = format!("@{pid_sym}(");
    let mut replaced_gep = false;
    let mut in_pid = false;
    let mut gep_lines = Vec::new();
    for l in ir.lines() {
        if !in_pid && l.starts_with("define ") && l.contains(&pid_needle) {
            in_pid = true;
        }
        if in_pid && !replaced_gep && l.contains("getelementptr ") && l.contains(", i64 ") {
            gep_lines.push(l.replacen(", i64 ", ", i32 ", 1));
            replaced_gep = true;
        } else {
            gep_lines.push(l.to_string());
        }
        if in_pid && l == "}" {
            in_pid = false;
        }
    }
    assert!(replaced_gep, "no GEP with i64 index in @{pid_sym}");
    out.push((
        "cross-target i32 gep index",
        pid_sym.to_string(),
        gep_lines.join("\n") + "\n",
    ));
    out
}
