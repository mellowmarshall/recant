//! Production `recant_workloads::aes128::decrypt_block` (#1179) on RV32IM LLVM
//! IR from the whole `recant-workloads` library (`key_gen_ir::ir`,
//! `opt-level=1`, `debuginfo=0`) and standalone `aes128.rs` (`debuginfo=2`),
//! its sound one-line near misses, and its semantic IR mutants. All IR lookups
//! are structural (no hardcoded compiler-chosen SSA temporary names) so every
//! test behaves identically under `CARGO_INCREMENTAL=0` and `1`. Shared
//! between `recant-lift/tests/lift/aes_decrypt.rs` and
//! `recant-smt/tests/certs/aes_decrypt.rs`.

use crate::aes_round_expand_ir::NearMiss;
use crate::key_gen_ir;
use std::path::Path;
use std::process::Command;

/// Standalone `crates/recant-workloads/src/aes128.rs` compiled for RV32IM at
/// `opt-level=1` with `debuginfo=2`, once per test binary.
pub fn standalone_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        crate::ir::cached_build(
            "aes128-standalone-d2",
            &[recant_lift::llvm::RUSTC_TARGET.as_bytes()],
            || {
                let dir =
                    Path::new(tmp_dir).join(format!("aes-decrypt-dbg2-{}", std::process::id()));
                std::fs::create_dir_all(&dir).expect("temporary directory");
                let src = Path::new(manifest_dir)
                    .join("../recant-workloads/src/aes128.rs")
                    .canonicalize()
                    .expect("aes128.rs");
                let lib = dir.join("lib.rs");
                let root = format!("#![no_std]\n#[path = {src:?}]\npub mod aes128;\n");
                std::fs::write(&lib, root).expect("write lib.rs");
                let out = dir.join("aes128_dbg2.ll");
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
                    .args(["-C", "debuginfo=2", "-o"])
                    .arg(&out)
                    .arg(&lib)
                    .status()
                    .expect("rustc runs");
                assert!(status.success(), "rustc --emit=llvm-ir (dbg2) failed");
                let text = std::fs::read_to_string(&out).expect("read dbg2 IR");
                let _ = std::fs::remove_dir_all(&dir);
                text
            },
        )
    })
}

/// `aes128::<func>`'s symbol in `ir`.
pub fn sym(ir: &str, func: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "aes128", func)
}

/// `aes128::decrypt_block`'s symbol in `ir`.
pub fn decrypt(ir: &str) -> String {
    sym(ir, "decrypt_block")
}

/// Edit the unique line of `decrypt_block` matching `needle`, sliced to what
/// `decrypt_block` reaches.
fn edit_dec(ir: &str, needle: &str, (from, to): (&str, &str)) -> String {
    let s = decrypt(ir);
    key_gen_ir::edit(ir, &s, needle, |l| {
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

fn first_inv_sbox_anchors(body: &str) -> (String, String, String, String) {
    let xor5_lines: Vec<&str> = body
        .lines()
        .filter(|l| l.contains(" = xor i8 ") && l.trim_end().ends_with(", 5"))
        .collect();
    assert_eq!(xor5_lines.len(), 2, "two inlined inv_sbox xor-5 lines");
    let first_xor5 = xor5_lines[0];
    let internal_val = lhs_name(first_xor5);

    let eq5_lines: Vec<&str> = body
        .lines()
        .filter(|l| l.contains(" = icmp eq i8 ") && l.trim_end().ends_with(", 5"))
        .collect();
    assert_eq!(eq5_lines.len(), 2, "two inlined inv_sbox exit icmp-5 lines");
    let cond = lhs_name(eq5_lines[0]);
    let sel_pat = format!(" = select i1 {cond}, i8 0, i8 ");
    let exit_select = unique_line(body, "first inv_sbox exit select", |l| l.contains(&sel_pat));
    let ret_val = lhs_name(exit_select);
    let store_prefix = format!("store i8 {ret_val}, ptr ");
    let exit_store = unique_line(body, "first inv_sbox exit store", |l| {
        l.trim_start().starts_with(&store_prefix)
    });
    (
        first_xor5.to_string(),
        internal_val.to_string(),
        ret_val.to_string(),
        exit_store.to_string(),
    )
}

fn initial_ark_byte1_xor(body: &str) -> (String, String) {
    let gep = unique_line(body, "keys[10][1] GEP", |l| {
        l.contains("getelementptr inbounds nuw i8, ptr %keys, i32 161")
    });
    let ptr_name = lhs_name(gep);
    let load_pat = format!(" = load i8, ptr {ptr_name},");
    let load = unique_line(body, "keys[10][1] load", |l| l.contains(&load_pat));
    let kval = lhs_name(load);
    let xor_suffix = format!(", {kval}");
    let xor_line = unique_line(body, "initial AddRoundKey byte 1 xor", |l| {
        l.contains(" = xor i8 ") && l.trim_end().ends_with(&xor_suffix)
    });
    (xor_line.to_string(), kval.to_string())
}

fn first_inv_mix_poly_xor(body: &str) -> String {
    let mut in_mix = false;
    for line in body.lines() {
        if line.contains("getelementptr inbounds nuw i8, ptr %col.i, i32 ")
            && !line.trim_end().ends_with(", i32 1")
            && !line.trim_end().ends_with(", i32 2")
            && !line.trim_end().ends_with(", i32 3")
        {
            in_mix = true;
        }
        if in_mix && line.contains(" = xor i8 ") && line.trim_end().ends_with(", 27") {
            return line.to_string();
        }
    }
    panic!("expected inv_mix_columns polynomial xor-27 line");
}

/// The sound near misses of `aes128::decrypt_block`: both readers
/// (`recant_lift::lift` and `recant_smt::llvm_ir::read`) refuse each by name.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let read = decrypt(ir);
    let body = key_gen_ir::body(ir, &read);
    let (xor5, internal_val, ret_val, exit_store) = first_inv_sbox_anchors(body);
    let bounds = unique_line(body, "bounds check icmp ult 12", |l| {
        l.contains(" = icmp ult i32 ") && l.trim_end().ends_with(", 12")
    });
    let ct_copy = unique_line(body, "ciphertext memcpy", |l| {
        l.contains("@llvm.memcpy.p0.p0.i32(") && l.contains("%ciphertext, i32 16, i1 false)")
    });
    let s0_store = body
        .lines()
        .find(|l| l.trim_start().starts_with("store i8 ") && l.contains(", ptr %s, align 1"))
        .expect("initial state byte 0 store");
    let col3 = unique_line(body, "col.i byte 3 GEP", |l| {
        l.contains("getelementptr inbounds nuw i8, ptr %col.i, i32 3")
    });
    let round_key_phi = unique_line(body, "round key index phi", |l| {
        let gep = unique_line(body, "round key [16 x i8] GEP", |g| {
            g.contains("getelementptr inbounds nuw [16 x i8], ptr %keys, i32 ")
        });
        let idx = gep
            .split_once("ptr %keys, i32 ")
            .expect("round key index")
            .1
            .trim();
        l.trim_start().starts_with(&format!("{idx} = phi i32 "))
    });

    let nm = |what, edited: String, names: &str| NearMiss {
        what,
        ir: edited,
        read: read.clone(),
        names: names.to_string(),
    };
    vec![
        nm(
            "mutated inlined inv_sbox constant breaks alpha-equivalence",
            edit_dec(ir, &xor5, (", 5", ", 4")),
            "a branch that joins at an outer branch's join",
        ),
        nm(
            "escaping internal definition from inlined inv_sbox",
            edit_dec(
                ir,
                &exit_store,
                (
                    &format!("store i8 {ret_val},"),
                    &format!("store i8 {internal_val},"),
                ),
            ),
            "a branch that joins at an outer branch's join",
        ),
        nm(
            "bounds check triggered reaches panic_bounds_check",
            edit_dec(ir, bounds, (", 12", ", 10")),
            "panic_bounds_check",
        ),
        nm(
            "ciphertext copied for 17 bytes",
            edit_dec(ir, ct_copy, ("i32 16, i1", "i32 17, i1")),
            "an access of 17 bytes at offset 0 of `%ciphertext`, past its 16 bytes",
        ),
        nm(
            "store into readonly ciphertext parameter",
            edit_dec(ir, s0_store, ("ptr %s,", "ptr %ciphertext,")),
            "a store into `%ciphertext`, which is `readonly`",
        ),
        nm(
            "out-of-bounds col.i GEP past 4 bytes",
            edit_dec(ir, col3, ("i32 3", "i32 5")),
            "`inbounds` offset 5 past `%col.i`",
        ),
        nm(
            "out-of-bounds round-key index past 176 bytes",
            edit_dec(ir, round_key_phi, ("[ 9, %start ]", "[ 11, %start ]")),
            "an access of 1 bytes at offset 176 of `%keys`, past its 176 bytes",
        ),
    ]
}

/// Real semantic IR mutants of `aes128::decrypt_block` that lift cleanly,
/// preserve byte-for-byte reader parity, and compute a different function
/// (caught on FIPS-197 Appendix C.1).
pub fn mutants(ir: &str) -> Vec<(&'static str, String)> {
    let read = decrypt(ir);
    let body = key_gen_ir::body(ir, &read);
    let (ark1_xor, ark1_kval) = initial_ark_byte1_xor(body);
    let rev_cmp = unique_line(body, "reverse round loop icmp ugt 1", |l| {
        l.contains(" = icmp ugt i32 ") && l.trim_end().ends_with(", 1")
    });
    let mix_poly = first_inv_mix_poly_xor(body);
    let inv_sym = sym(ir, "inv_sbox");
    let inv_body = key_gen_ir::body(ir, &inv_sym);
    let inv_xor5 = unique_line(inv_body, "inv_sbox affine xor 5", |l| {
        l.contains(" = xor i8 ") && l.trim_end().ends_with(", 5")
    });
    let mut bad_inv_sbox =
        key_gen_ir::edit_whole(ir, &inv_sym, inv_xor5, |l| l.replacen(", 5", ", 4", 1));
    let dec_xor5s: Vec<String> = body
        .lines()
        .filter(|l| l.contains(" = xor i8 ") && l.trim_end().ends_with(", 5"))
        .map(str::to_string)
        .collect();
    assert_eq!(dec_xor5s.len(), 2);
    for line in &dec_xor5s {
        bad_inv_sbox = key_gen_ir::edit_whole(&bad_inv_sbox, &read, line, |l| {
            assert!(l.contains(", 5"), "`, 5` in `{l}`");
            l.replacen(", 5", ", 4", 1)
        });
    }
    let bad_inv_sbox = key_gen_ir::slice(&bad_inv_sbox, &[&read, &inv_sym]);

    vec![
        (
            "initial AddRoundKey byte 1 not keyed",
            edit_dec(ir, &ark1_xor, (&ark1_kval, "0")),
        ),
        (
            "reverse round loop stops one round early",
            edit_dec(ir, rev_cmp, (", 1", ", 2")),
        ),
        (
            "inv_mix_columns GF polynomial 0x1b -> 0x1d",
            edit_dec(ir, &mix_poly, (", 27", ", 29")),
        ),
        ("inv_sbox affine constant 0x05 -> 0x04", bad_inv_sbox),
    ]
}
