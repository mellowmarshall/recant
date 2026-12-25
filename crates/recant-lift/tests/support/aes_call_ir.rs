//! Real RV32IM LLVM IR of pure scalar module calls (#1026): the `no_std`
//! crate `aes_call` of the real `recant-workloads/src/aes128.rs` (its
//! `sbox` never inlined) and `aes_call_src.rs` as module `calls`, compiled
//! with the product flags, debuginfo 0; its symbols and its one-line near
//! misses. Shared between `recant-lift/tests/lift/aes_call.rs` and
//! `recant-smt/tests/certs/aes_call.rs`.

use std::path::Path;
use std::process::Command;

/// The IR of crate `aes_call`, once per test binary.
pub fn ir(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let path = |p: &str| {
            Path::new(manifest_dir)
                .join(p)
                .canonicalize()
                .unwrap_or_else(|e| panic!("{p}: {e}"))
        };
        let aes = path("../recant-workloads/src/aes128.rs");
        let calls = path("../recant-lift/tests/support/aes_call_src.rs");
        let calls_bytes = std::fs::read(&calls).expect("read aes_call_src.rs");
        crate::ir::cached_build(
            "aes-call-d0",
            &[recant_lift::llvm::RUSTC_TARGET.as_bytes(), &calls_bytes],
            || {
                let dir = Path::new(tmp_dir).join(format!("aes-call-{}", std::process::id()));
                std::fs::create_dir_all(&dir).expect("temporary directory");
                let (src, out) = (dir.join("lib.rs"), dir.join("aes_call.ll"));
                let root = format!(
                    "#![no_std]\n#[path = {aes:?}]\npub mod aes128;\n#[path = {calls:?}]\npub mod calls;\n"
                );
                std::fs::write(&src, root).expect("write lib.rs");
                let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
                let status = Command::new(rustc)
                    .current_dir(Path::new(manifest_dir).join("../.."))
                    .args(["--crate-type=lib", "--crate-name", "aes_call"])
                    .arg("--emit=llvm-ir")
                    .args(["--target", recant_lift::llvm::RUSTC_TARGET])
                    .args(recant_lift::llvm::RUSTC_FLAGS)
                    .args(["-C", "debuginfo=0", "-o"])
                    .arg(&out)
                    .arg(&src)
                    .status()
                    .expect("rustc runs");
                assert!(status.success(), "rustc --emit=llvm-ir failed for aes_call");
                let text = std::fs::read_to_string(&out).expect("read IR");
                let _ = std::fs::remove_dir_all(&dir);
                text
            },
        )
    })
}

/// The symbol of `aes_call::module::func` in `ir` (its `define` line).
pub fn symbol(ir: &str, module: &str, func: &str) -> String {
    let want = format!("8aes_call{}{module}{}{func}", module.len(), func.len());
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .find(|s| s.ends_with(&want))
        .unwrap_or_else(|| panic!("no symbol `aes_call::{module}::{func}`"))
        .to_string()
}

/// `calls::func`'s symbol.
pub fn call_sym(ir: &str, func: &str) -> String {
    symbol(ir, "calls", func)
}

/// `aes128::sbox`'s symbol.
pub fn sbox(ir: &str) -> String {
    symbol(ir, "aes128", "sbox")
}

/// The byte span of function `sym` in `ir`: its `define` line to its `}`.
fn span(ir: &str, sym: &str) -> (usize, usize) {
    let head = format!("@{sym}(");
    let mut at = 0;
    for line in ir.split_inclusive('\n') {
        if line.starts_with("define ") && line.contains(&head) {
            let end = at + ir[at..].find("\n}\n").expect("the function's end") + 2;
            return (at, end);
        }
        at += line.len();
    }
    panic!("no function `{sym}`")
}

/// The text of function `sym` in `ir`, its `define` line to its `}`.
pub fn body<'a>(ir: &'a str, sym: &str) -> &'a str {
    let (at, end) = span(ir, sym);
    &ir[at..end]
}

/// `ir` with the first line of function `sym` that holds `needle`
/// changed by `f` (the `define` line is line 0).
pub fn edit(ir: &str, sym: &str, needle: &str, f: impl FnOnce(&str) -> String) -> String {
    let (at, end) = span(ir, sym);
    let line = ir[at..end]
        .lines()
        .find(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no line of `{sym}` holds `{needle}`"));
    let body = ir[at..end].replacen(line, &f(line), 1);
    format!("{}{body}{}", &ir[..at], &ir[end..])
}

/// A one-line edit of the real IR, the function both readers then read,
/// and the words both refusals name.
pub struct NearMiss {
    /// What the edit is.
    pub what: &'static str,
    /// The edited module.
    pub ir: String,
    /// The function read.
    pub read: String,
    /// The words both refusals name.
    pub names: String,
}

/// The near misses of the calls (#1026): a direct and a mutual recursion,
/// a callee no function of the module, and calls whose arguments or
/// result are not the callee's in number or width. Both readers refuse
/// each by name.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let (sbox, sub_word) = (sbox(ir), call_sym(ir, "sub_word"));
    let (mul, mix_row) = (call_sym(ir, "mul"), call_sym(ir, "mix_row"));
    let (sub_double, sub_mix) = (call_sym(ir, "sub_double"), call_sym(ir, "sub_mix"));
    let last = "%_0 = xor i8 %18, 99";
    let call_of = |f: &str| format!("%_0 = tail call noundef i8 @{f}(i8 noundef zeroext %18) #13");
    let first_call = "%_6 = tail call noundef i8 @";
    let arg = "(i8 noundef zeroext %.sroa.4.0.extract.trunc)";
    vec![
        NearMiss {
            what: "sbox calls itself",
            ir: edit(ir, &sbox, last, |l| l.replacen(last, &call_of(&sbox), 1)),
            read: sub_word.clone(),
            names: format!("a recursive call of `@{sbox}`"),
        },
        NearMiss {
            what: "sbox calls sub_double, which calls sbox",
            ir: edit(ir, &sbox, last, |l| {
                l.replacen(last, &call_of(&sub_double), 1)
            }),
            read: sub_mix.clone(),
            names: format!("a recursive call of `@{sub_double}`"),
        },
        NearMiss {
            what: "a callee no function of the module",
            ir: edit(ir, &sub_word, first_call, |l| {
                l.replacen(&sbox, "nosuch", 1)
            }),
            read: sub_word.clone(),
            names: "the callee `@nosuch` is no function the module defines".into(),
        },
        NearMiss {
            what: "two arguments for one parameter",
            ir: edit(ir, &sub_word, first_call, |l| {
                l.replacen(
                    arg,
                    "(i8 noundef zeroext %.sroa.4.0.extract.trunc, i8 noundef zeroext 0)",
                    1,
                )
            }),
            read: sub_word.clone(),
            names: format!("a call of `@{sbox}` with 2 arguments, the callee takes 1"),
        },
        NearMiss {
            what: "an `i32` argument for an `i8` parameter",
            ir: edit(ir, &sub_word, first_call, |l| {
                l.replacen(arg, "(i32 noundef %.sroa.4.0.extract.shift)", 1)
            }),
            read: sub_word.clone(),
            names: format!(
                "argument 0 of the call of `@{sbox}` an `i32`, the callee takes an `i8`"
            ),
        },
        NearMiss {
            what: "a callee that returns an `i16`",
            ir: edit(ir, &mul, "define ", |l| {
                l.replacen("noundef i8 @", "noundef i16 @", 1)
            }),
            read: mix_row,
            names: format!("a call of `@{mul}` for an `i8`, the callee returns an `i16`"),
        },
    ]
}
