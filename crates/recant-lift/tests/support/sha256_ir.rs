//! Production `recant_workloads::sha256::compress` (#1173) on RV32IM LLVM IR
//! at `opt-level=2` (whole `recant-workloads` crate at `debuginfo=0` and
//! standalone `sha256.rs` at `debuginfo=2`), its one-line near misses, and its
//! semantic IR mutants. Shared between `recant-lift/tests/lift/sha256.rs` and
//! `recant-smt/tests/certs/sha256.rs`.

use crate::key_gen_ir;
use std::path::Path;
use std::process::Command;

/// The whole `recant-workloads` library compiled for RV32IM at `opt-level=2`
/// (`debuginfo=0`), once per test binary.
pub fn whole_opt2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(tmp_dir).join(format!("sha256-opt2-{}", std::process::id()));
        let out = dir.join("recant_workloads_opt2.ll");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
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
            .args([
                "-C",
                "opt-level=2",
                "-C",
                "overflow-checks=off",
                "-C",
                "codegen-units=1",
                "-C",
                "debuginfo=0",
            ])
            .status()
            .expect("cargo runs");
        assert!(status.success(), "cargo rustc --emit=llvm-ir (opt2) failed");
        let text = std::fs::read_to_string(&out).expect("read opt2 IR");
        let _ = std::fs::remove_dir_all(&dir);
        text
    })
}

/// Standalone `crates/recant-workloads/src/sha256.rs` compiled for RV32IM at
/// `opt-level=2` with `debuginfo=2`, once per test binary.
pub fn standalone_opt2_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(tmp_dir).join(format!("sha256-opt2-dbg2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temporary directory");
        let src = Path::new(manifest_dir)
            .join("../recant-workloads/src/sha256.rs")
            .canonicalize()
            .expect("sha256.rs");
        let lib = dir.join("lib.rs");
        let root = format!("#![no_std]\nextern crate alloc;\n#[path = {src:?}]\npub mod sha256;\n");
        std::fs::write(&lib, root).expect("write lib.rs");
        let out = dir.join("sha256_opt2_dbg2.ll");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let status = Command::new(rustc)
            .current_dir(Path::new(manifest_dir).join("../.."))
            .args(["--crate-type=lib", "--crate-name", "recant_workloads"])
            .args([
                "--emit=llvm-ir",
                "--target",
                recant_lift::llvm::RUSTC_TARGET,
            ])
            .args([
                "--edition",
                "2024",
                "-C",
                "opt-level=2",
                "-C",
                "overflow-checks=off",
                "-C",
                "codegen-units=1",
                "-C",
                "debuginfo=2",
                "-o",
            ])
            .arg(&out)
            .arg(&lib)
            .status()
            .expect("rustc runs");
        assert!(status.success(), "rustc --emit=llvm-ir (opt2 dbg2) failed");
        let text = std::fs::read_to_string(&out).expect("read opt2 dbg2 IR");
        let _ = std::fs::remove_dir_all(&dir);
        text
    })
}

/// `sha256::compress`'s mangled symbol in `ir`.
pub fn compress(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "sha256", "compress")
}

/// Edit the unique line of `sha256::compress` matching `needle`.
fn edit(ir: &str, needle: &str, (from, to): (&str, &str)) -> String {
    let sym = compress(ir);
    key_gen_ir::edit(ir, &sym, needle, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn unique_line<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let lines: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(
        lines.len(),
        1,
        "expected one `{what}` line, found {}",
        lines.len()
    );
    lines[0]
}

fn lhs_name(line: &str) -> &str {
    line.trim_start()
        .split_once(" = ")
        .unwrap_or_else(|| panic!("expected assignment in `{line}`"))
        .0
}

fn w0_store_and_bswap(body: &str) -> (String, String, String, String) {
    let store = unique_line(body, "w[0] store", |l| {
        let t = l.trim_start();
        t.starts_with("store i32 ") && t.ends_with(", ptr %w, align 4")
    });
    let val = store
        .trim_start()
        .strip_prefix("store i32 ")
        .and_then(|r| r.strip_suffix(", ptr %w, align 4"))
        .expect("w[0] stored value");
    let def_prefix = format!("{val} = ");
    let bswap = unique_line(body, "w[0] bswap", |l| {
        l.trim_start().starts_with(&def_prefix) && l.contains("@llvm.bswap.i32(i32 ")
    });
    let src = bswap
        .split_once("@llvm.bswap.i32(i32 ")
        .and_then(|(_, r)| r.split_once(')'))
        .expect("w[0] bswap input")
        .0;
    (
        store.to_string(),
        val.to_string(),
        bswap.to_string(),
        src.to_string(),
    )
}

fn rounds_exit_line(body: &str) -> (String, String, String, String, String, String) {
    let k_gep = unique_line(body, "K table GEP", |l| {
        l.contains("getelementptr inbounds nuw [4 x i8], ptr @")
    });
    let k_ptr = lhs_name(k_gep);
    let (_, after_at) = k_gep
        .split_once("getelementptr inbounds nuw [4 x i8], ptr @")
        .expect("K GEP");
    let (table_sym, after_sym) = after_at.split_once(", i32 ").expect("K GEP index");
    let k_idx = after_sym.trim();
    let k_load = unique_line(body, "K table load", |l| {
        l.contains(&format!("load i32, ptr {k_ptr}, align 4"))
    });
    let k_val = lhs_name(k_load);
    let w_gep = unique_line(body, "w rounds GEP", |l| {
        l.contains(&format!(
            "getelementptr inbounds nuw [4 x i8], ptr %w, i32 {k_idx}"
        ))
    });
    let w_ptr = lhs_name(w_gep);
    let w_load = unique_line(body, "w rounds load", |l| {
        l.contains(&format!("load i32, ptr {w_ptr}, align 4"))
    });
    let k_next = lhs_name(unique_line(body, "rounds counter step", |l| {
        l.contains(&format!(" = add nuw nsw i32 {k_idx}, 1"))
    }));
    let exit = unique_line(body, "rounds exit icmp", |l| {
        l.contains(&format!(" = icmp eq i32 {k_next}, 64"))
    });
    (
        table_sym.to_string(),
        k_ptr.to_string(),
        k_idx.to_string(),
        k_val.to_string(),
        w_load.to_string(),
        exit.to_string(),
    )
}

/// Limit the 64-round compression loop of `sha256::compress` to `rounds`
/// iterations without depending on compiler-chosen SSA temp names.
pub fn cut_rounds(ir: &str, rounds: u32) -> String {
    let sym = compress(ir);
    let body = key_gen_ir::body(ir, &sym);
    let (_, _, _, _, _, exit) = rounds_exit_line(body);
    edit(ir, &exit, (", 64", &format!(", {rounds}")))
}

/// A one-line edit of the real IR, the function both readers read, and the
/// words both refusals name.
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub read: String,
    pub names: String,
}

/// The sound near misses of `sha256::compress` on the fixed-array walk:
/// both readers (`recant_lift::lift` and `recant_smt::llvm_ir::read`) refuse
/// each by name.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let read = compress(ir);
    let body = key_gen_ir::body(ir, &read);
    let (w0_store, w0_val, w0_bswap, _) = w0_store_and_bswap(body);
    let (table_sym, k_ptr, k_idx, k_val, w_load, rounds_exit) = rounds_exit_line(body);
    let h0_load = lhs_name(unique_line(body, "h[0] load", |l| {
        l.contains("load i32, ptr %h, align 4")
    }));
    let state_a = lhs_name(unique_line(body, "state a phi", |l| {
        l.contains(&format!(" = phi i32 [ {h0_load}, "))
    }));
    let nm = |what, edited: String, names: String| NearMiss {
        what,
        ir: edited,
        read: read.clone(),
        names,
    };
    vec![
        nm(
            "out-of-bounds negative GEP before offset 0",
            edit(ir, "i32 -64", ("i32 -64", "i32 -68")),
            "an access of 4 bytes at offset -4 of `%w`, past its 256 bytes".into(),
        ),
        nm(
            "uninitialized local byte read (first store to %w dropped)",
            edit(ir, &w0_store, (&w0_store, "")),
            "a load of a byte of `%w` no store set".into(),
        ),
        nm(
            "non-constant memset length",
            edit(
                ir,
                "i8 0, i32 192, i1 false",
                ("i32 192,", &format!("i32 {w0_val},")),
            ),
            "intrinsic `llvm.memset`".into(),
        ),
        nm(
            "non-constant memset byte value",
            edit(
                ir,
                "i8 0, i32 192, i1 false",
                ("i8 0,", &format!("i8 {w0_val},")),
            ),
            "intrinsic `llvm.memset`".into(),
        ),
        nm(
            "out-of-bounds memset past %w end",
            edit(ir, "i8 0, i32 192, i1 false", ("i32 192,", "i32 196,")),
            "an access of 196 bytes at offset 64 of `%w`, past its 256 bytes".into(),
        ),
        nm(
            "non-constant table index into K",
            edit(
                ir,
                "getelementptr inbounds nuw [4 x i8], ptr @",
                (&format!("i32 {k_idx}"), &format!("i32 {state_a}")),
            ),
            format!("a run-time index `{state_a}` into `@{table_sym}`"),
        ),
        nm(
            "out-of-bounds table offset (rounds loop past 64)",
            edit(ir, &rounds_exit, (", 64", ", 65")),
            format!("an access of 4 bytes at offset 256 of `@{table_sym}`, past its 256 bytes"),
        ),
        nm(
            "store into readonly constant table K",
            edit(
                ir,
                &w_load,
                (
                    w_load.trim_start(),
                    &format!("store i32 {k_val}, ptr {k_ptr}, align 4\n{w_load}"),
                ),
            ),
            format!("a store into `@{table_sym}`, which is `readonly`"),
        ),
        nm(
            "bad bswap width (i16)",
            edit(
                ir,
                &w0_bswap,
                ("i32 @llvm.bswap.i32(i32 ", "i16 @llvm.bswap.i16(i16 "),
            ),
            "llvm.bswap.i16".into(),
        ),
    ]
}

/// Real semantic IR mutants of `sha256::compress` that lift cleanly and
/// compute a different function: corrupted `K[0]`, altered rotation in
/// `Sigma1`, dropped `bswap` on `w[0]`, and altered final `h[0]` addition.
pub fn mutants(ir: &str) -> Vec<(&'static str, String)> {
    let read = compress(ir);
    let body = key_gen_ir::body(ir, &read);
    let (w0_store, w0_val, _, w0_src) = w0_store_and_bswap(body);
    let sigma1_rot = unique_line(body, "Sigma1 fshl 26", |l| {
        l.contains("@llvm.fshl.i32") && l.ends_with(", i32 26)")
    });
    let h0_store = unique_line(body, "h[0] store", |l| {
        let t = l.trim_start();
        t.starts_with("store i32 ") && t.ends_with(", ptr %h, align 4")
    });
    let h0_sum = h0_store
        .trim_start()
        .strip_prefix("store i32 ")
        .and_then(|r| r.strip_suffix(", ptr %h, align 4"))
        .expect("h[0] stored sum");
    let h0_add = unique_line(body, "h[0] final add", |l| {
        l.trim_start().starts_with(&format!("{h0_sum} = add i32 "))
    });
    let k0_from = r#"constant [256 x i8] c"\98/\8AB"#;
    let k0_to = r#"constant [256 x i8] c"\99/\8AB"#;
    assert_eq!(
        ir.matches(k0_from).count(),
        1,
        "unique K[0] initializer prefix"
    );
    vec![
        (
            "corrupted K[0] round constant",
            key_gen_ir::slice(&ir.replacen(k0_from, k0_to, 1), &[&read]),
        ),
        (
            "altered Sigma1 rotation amount (26 -> 25)",
            edit(ir, sigma1_rot, ("i32 26)", "i32 25)")),
        ),
        (
            "dropped bswap on w[0]",
            edit(
                ir,
                &w0_store,
                (&format!("{w0_val},"), &format!("{w0_src},")),
            ),
        ),
        (
            "wrong final h[0] addition (add -> xor)",
            edit(ir, h0_add, ("= add i32", "= xor i32")),
        ),
    ]
}
