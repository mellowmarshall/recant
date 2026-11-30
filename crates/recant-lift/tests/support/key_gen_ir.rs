//! Real RV32IM LLVM IR of `poly1305::key_gen` (#970: a constant `i32`
//! call argument), its one-line near misses, and the IR of
//! `const_args_edge.rs` (a call of `-1` and `42` for parameters `%x` and
//! `%x1`). Shared between
//! `recant-lift/tests/lift/key_gen.rs` and
//! `recant-smt/tests/certs/key_gen.rs`.

use std::path::Path;
use std::process::Command;

/// The IR of the whole `recant-workloads` library as the baseline builds
/// it (`cargo rustc --lib --no-default-features` for RV32IM with the
/// product flags, debuginfo 0), once per test binary.
pub fn ir(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(tmp_dir).join(format!("key-gen-{}", std::process::id()));
        let out = dir.join("recant_workloads.ll");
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
            .args(["-C", "debuginfo=0"])
            .status()
            .expect("cargo runs");
        assert!(status.success(), "cargo rustc --emit=llvm-ir failed");
        let text = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        text
    })
}

/// The symbol of `crate_name::module::func` in `ir` (its `define` line).
pub fn symbol(ir: &str, crate_name: &str, module: &str, func: &str) -> String {
    let want: String = [crate_name, module, func]
        .iter()
        .map(|p| format!("{}{p}", p.len()))
        .collect();
    ir.lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .find(|s| s.ends_with(&want))
        .unwrap_or_else(|| panic!("no symbol `{crate_name}::{module}::{func}`"))
        .to_string()
}

/// `poly1305::key_gen`'s symbol in `ir`.
pub fn key_gen(ir: &str) -> String {
    symbol(ir, "recant_workloads", "poly1305", "key_gen")
}

/// `chacha20::block_words`' symbol in `ir`.
pub fn block_words(ir: &str) -> String {
    symbol(ir, "recant_workloads", "chacha20", "block_words")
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

/// `ir` with the one line of function `sym` that holds `needle` changed
/// by `f`.
pub fn edit(ir: &str, sym: &str, needle: &str, f: impl FnOnce(&str) -> String) -> String {
    let (at, end) = span(ir, sym);
    let lines: Vec<&str> = ir[at..end].lines().filter(|l| l.contains(needle)).collect();
    assert_eq!(lines.len(), 1, "one line of `{sym}` holds `{needle}`");
    let body = ir[at..end].replacen(lines[0], &f(lines[0]), 1);
    format!("{}{body}{}", &ir[..at], &ir[end..])
}

/// The counter argument of `key_gen`'s call of `block_words`.
pub const COUNTER: &str = "i32 noundef 0,";

/// A one-line edit of the real IR and the construct both readers'
/// refusals name.
pub struct NearMiss {
    /// What the edit is.
    pub what: &'static str,
    /// The edited module.
    pub ir: String,
    /// The construct both refusals name.
    pub names: &'static str,
}

/// The near misses of `key_gen`: its call's counter argument in a form
/// the call production does not take, and a callee line where the
/// counter `0` lands in a place no production takes a literal (a cast's
/// operand), each refused by name by both readers' gates.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = key_gen(ir);
    let arg = |what, names, to: &str| NearMiss {
        what,
        names,
        ir: edit(ir, &sym, COUNTER, |l| l.replacen(COUNTER, to, 1)),
    };
    let store = "store i32 %counter, ptr ";
    let cast = edit(ir, &block_words(ir), store, |l| {
        l.replacen(l.trim_start(), "%counter16 = trunc i32 %counter to i16", 1)
    });
    vec![
        arg(
            "`poison`",
            "a call argument `i32 noundef poison`",
            "i32 noundef poison,",
        ),
        arg(
            "`undef`",
            "a call argument `i32 noundef undef`",
            "i32 noundef undef,",
        ),
        arg(
            "a poison `i64`",
            "a call argument `i64 noundef poison`",
            "i64 noundef poison,",
        ),
        arg("a null pointer", "a call argument `ptr null`", "ptr null,"),
        arg(
            "2^31, past `i32`",
            "a call argument `i32 noundef 2147483648`",
            "i32 noundef 2147483648,",
        ),
        arg(
            "-2^31 - 1, past `i32`",
            "a call argument `i32 noundef -2147483649`",
            "i32 noundef -2147483649,",
        ),
        arg(
            "2^32, past `i32`",
            "a call argument `i32 noundef 4294967296`",
            "i32 noundef 4294967296,",
        ),
        arg(
            "a leading zero",
            "a call argument `i32 noundef 00`",
            "i32 noundef 00,",
        ),
        NearMiss {
            what: "the counter a cast's operand after inlining",
            ir: cast,
            names: "`%inl.1.counter16 = trunc i32 0 to i16` (`trunc i32`)",
        },
    ]
}

/// `support/const_args_edge.rs` compiled as module `edge` of the `no_std`
/// crate `const_args` for RV32IM with the product flags.
pub fn edge_ir(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(tmp_dir).join(format!("const-args-edge-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temporary directory");
        let edge = Path::new(manifest_dir)
            .join("../recant-lift/tests/support/const_args_edge.rs")
            .canonicalize()
            .expect("const_args_edge.rs");
        let (src, out) = (dir.join("lib.rs"), dir.join("edge.ll"));
        let root = format!("#![no_std]\n#[path = {edge:?}]\npub mod edge;\n");
        std::fs::write(&src, root).expect("write lib.rs");
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let status = Command::new(rustc)
            .current_dir(Path::new(manifest_dir).join("../.."))
            .args(["--crate-type=lib", "--crate-name", "const_args"])
            .arg("--emit=llvm-ir")
            .args(["--target", recant_lift::llvm::RUSTC_TARGET])
            .args(recant_lift::llvm::RUSTC_FLAGS)
            .args(["-C", "debuginfo=0", "-o"])
            .arg(&out)
            .arg(&src)
            .status()
            .expect("rustc runs");
        assert!(status.success(), "rustc --emit=llvm-ir failed for edge");
        let text = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        text
    })
}
