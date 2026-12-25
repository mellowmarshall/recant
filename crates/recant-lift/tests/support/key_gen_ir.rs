//! Real RV32IM LLVM IR of `poly1305::key_gen` (#970: a constant `i32`
//! call argument), its one-line near misses, and the IR of
//! `const_args_edge.rs` (a call of `-1` and `42` for parameters `%x` and
//! `%x1`). Shared between
//! `recant-lift/tests/lift/key_gen.rs` and
//! `recant-smt/tests/certs/key_gen.rs`.

use std::path::Path;
use std::process::Command;

fn build_workloads_ir(
    manifest_dir: &str,
    tmp_dir: &str,
    tag: &str,
    opt_flags: &[&str],
    debuginfo: u8,
    incremental: bool,
) -> String {
    let dbg_flag = format!("debuginfo={debuginfo}");
    let mut keys: Vec<&[u8]> = vec![
        recant_lift::llvm::RUSTC_TARGET.as_bytes(),
        dbg_flag.as_bytes(),
    ];
    if incremental {
        keys.push(b"inc=1");
    }
    for f in opt_flags {
        keys.push(f.as_bytes());
    }
    crate::ir::cached_build(tag, &keys, || {
        let dir = Path::new(tmp_dir).join(format!("{tag}-{}", std::process::id()));
        let out = dir.join(format!("{tag}.ll"));
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let mut cmd = Command::new(cargo);
        cmd.current_dir(Path::new(manifest_dir).join("../.."))
            .env("RUSTC_WRAPPER", "")
            .env("RUSTC_WORKSPACE_WRAPPER", "");
        if incremental {
            cmd.env("CARGO_INCREMENTAL", "1")
                .env_remove("CARGO_PROFILE_DEV_DEBUG");
        }
        let status = cmd
            .args(["rustc", "--locked", "--quiet", "-p", "recant-workloads"])
            .args(["--lib", "--no-default-features", "--target"])
            .arg(recant_lift::llvm::RUSTC_TARGET)
            .arg("--target-dir")
            .arg(dir.join("target"))
            .arg("--")
            .arg(format!("--emit=llvm-ir={}", out.display()))
            .args(opt_flags)
            .args(["-C", &dbg_flag])
            .status()
            .expect("cargo runs");
        assert!(
            status.success(),
            "cargo rustc --emit=llvm-ir ({tag}) failed"
        );
        let text = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        text
    })
}

fn default_workloads_flags() -> Vec<&'static str> {
    recant_lift::llvm::RUSTC_FLAGS
        .iter()
        .copied()
        .filter(|f| !["--edition", "2024"].contains(f))
        .collect()
}

/// The IR of the whole `recant-workloads` library as the baseline builds
/// it (`cargo rustc --lib --no-default-features` for RV32IM with the
/// product flags, debuginfo 0), shared across test binaries via `recant-ir-cache`.
pub fn ir(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let flags = default_workloads_flags();
        let tag = "workloads-opt1-dbg0";
        build_workloads_ir(manifest_dir, tmp_dir, tag, &flags, 0, false)
    })
}

/// The IR of the whole `recant-workloads` library compiled with `-C debuginfo=2`,
/// shared across test binaries via `recant-ir-cache` (#1355).
#[allow(dead_code)]
pub fn ir_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let flags = default_workloads_flags();
        let tag = "workloads-opt1-dbg2";
        build_workloads_ir(manifest_dir, tmp_dir, tag, &flags, 2, false)
    })
}

#[allow(dead_code)]
pub fn ir_inc_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let flags = default_workloads_flags();
        let tag = "workloads-opt1-inc-dbg0";
        build_workloads_ir(manifest_dir, tmp_dir, tag, &flags, 0, true)
    })
}

#[allow(dead_code)]
pub fn ir_inc_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let flags = default_workloads_flags();
        let tag = "workloads-opt1-inc-dbg2";
        build_workloads_ir(manifest_dir, tmp_dir, tag, &flags, 2, true)
    })
}

/// The IR of the whole `recant-workloads` library compiled at `opt-level=2`
/// (`debuginfo=0`), shared across test binaries via `recant-ir-cache` (#1355).
#[allow(dead_code)]
pub fn ir_opt2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        build_workloads_ir(
            manifest_dir,
            tmp_dir,
            "workloads-opt2-dbg0",
            &[
                "-C",
                "opt-level=2",
                "-C",
                "overflow-checks=off",
                "-C",
                "codegen-units=1",
            ],
            0,
            false,
        )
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
/// by `f`, cut to what `sym` reaches ([`slice`]).
pub fn edit(ir: &str, sym: &str, needle: &str, f: impl FnOnce(&str) -> String) -> String {
    edit_for(ir, sym, sym, needle, f)
}

/// [`edit`] of function `sym`, cut to what `read` and `sym` reach: for a
/// reader of `read` that calls `sym`.
pub fn edit_for(
    ir: &str,
    read: &str,
    sym: &str,
    needle: &str,
    f: impl FnOnce(&str) -> String,
) -> String {
    slice(&edit_whole(ir, sym, needle, f), &[read, sym])
}

/// [`edit`] that keeps the whole module: for the Tier 2 tests whose work
/// budgets (`recant_meter_budgets`) count the gated bytes of the whole
/// module.
pub fn edit_whole(ir: &str, sym: &str, needle: &str, f: impl FnOnce(&str) -> String) -> String {
    let (at, end) = span(ir, sym);
    let lines: Vec<&str> = ir[at..end].lines().filter(|l| l.contains(needle)).collect();
    assert_eq!(lines.len(), 1, "one line of `{sym}` holds `{needle}`");
    let body = ir[at..end].replacen(lines[0], &f(lines[0]), 1);
    format!("{}{body}{}", &ir[..at], &ir[end..])
}

/// A top-level item of a module: its byte span (with the comment and
/// blank lines before it), its name (`@f`, `$c`, `#3`, `!7`) if it has
/// one, and whether every slice keeps it.
struct Item<'a> {
    span: (usize, usize),
    name: Option<&'a str>,
    always: bool,
}

/// Whether `define` line `l` is one both walks may outline into a caller
/// that inlined it, called or not (`recant_lift::fixed`'s and
/// `recant_smt::llvm_fixed`'s outliners scan every `define`): a result and
/// a first parameter of at most 32 bits.
fn outlined(l: &str) -> bool {
    let narrow = |t: Option<&str>| {
        t.and_then(|t| t.strip_prefix('i')?.parse::<u32>().ok())
            .is_some_and(|n| n <= 32)
    };
    let (ret, params) = l.split_once(" @").expect("@");
    let params = params.split_once('(').expect("(").1;
    narrow(ret.split_whitespace().last()) && narrow(params.split_whitespace().next())
}

/// The top-level items of `ir` in order; a line no item kind names (the
/// module's header) is an item every slice keeps.
fn items(ir: &str) -> Vec<Item<'_>> {
    let (mut out, mut at, mut lead) = (Vec::new(), 0, None);
    while at < ir.len() {
        let eol = ir[at..].find('\n').map_or(ir.len(), |n| at + n + 1);
        let line = &ir[at..eol];
        if line.trim().is_empty() || line.starts_with(';') {
            lead.get_or_insert(at);
            at = eol;
            continue;
        }
        let define = line.starts_with("define ");
        let end = match define {
            true => at + ir[at..].find("\n}\n").expect("the function's end") + 3,
            false => eol,
        };
        let name = match line.as_bytes()[0] {
            b'@' | b'$' => Some(line.split([' ', '=']).next().expect("a name")),
            b'!' if line.as_bytes().get(1).is_some_and(u8::is_ascii_digit) => {
                Some(line.split([' ', '=']).next().expect("a name"))
            }
            _ if line.starts_with("attributes #") => line.split(' ').nth(1),
            _ if define || line.starts_with("declare ") => {
                let from = line.find(" @").expect("@") + 1;
                Some(&line[from..from + line[from..].find('(').expect("(")])
            }
            _ => None,
        };
        let span = (lead.take().unwrap_or(at), end);
        let always = name.is_none() || (define && outlined(line));
        out.push(Item { span, name, always });
        at = end;
    }
    if let Some(from) = lead {
        let (span, name, always) = ((from, ir.len()), None, true);
        out.push(Item { span, name, always });
    }
    out
}

/// The names `text` refers to: `@f`, `#3`, `!7`, and the comdat `$f` of
/// a `comdat` (`$f` named or, bare, `@f`'s own).
fn refs<'a>(text: &'a str, own: Option<&'a str>) -> Vec<std::borrow::Cow<'a, str>> {
    let b = text.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || b"-$._".contains(&c);
    let mut out = Vec::new();
    for (k, &c) in b.iter().enumerate() {
        let from = k + 1;
        let end = match c {
            b'@' if b.get(from) == Some(&b'"') => {
                from + 1 + text[from + 1..].find('"').map_or(0, |n| n + 1)
            }
            b'@' | b'$' => from + b[from..].iter().take_while(|&&x| ident(x)).count(),
            b'#' | b'!' => from + b[from..].iter().take_while(|x| x.is_ascii_digit()).count(),
            _ => continue,
        };
        if end > from {
            out.push(text[k..end].into());
        }
    }
    if let Some(f) = own.and_then(|o| o.strip_prefix('@'))
        && text.lines().next().is_some_and(|l| l.contains(" comdat"))
    {
        out.push(format!("${f}").into());
    }
    out
}

/// `ir` cut to the functions, globals, declarations, attribute groups,
/// comdats and metadata nodes that `roots` and the functions the walks
/// may outline ([`outlined`]) reach, in their order, with the module's
/// header lines: what a reader of `roots` reads of it.
pub fn slice(ir: &str, roots: &[&str]) -> String {
    let items = items(ir);
    let by_name: std::collections::HashMap<&str, usize> = items
        .iter()
        .enumerate()
        .filter_map(|(k, i)| Some((i.name?, k)))
        .collect();
    let mut keep = vec![false; items.len()];
    let mut stack: Vec<usize> = (0..items.len()).filter(|&k| items[k].always).collect();
    for r in roots {
        let root = by_name.get(&*format!("@{r}"));
        stack.push(*root.unwrap_or_else(|| panic!("no function `@{r}`")));
    }
    while let Some(k) = stack.pop() {
        if std::mem::replace(&mut keep[k], true) {
            continue;
        }
        let Item {
            span: (from, to),
            name,
            ..
        } = items[k];
        let found = refs(&ir[from..to], name).into_iter();
        stack.extend(found.filter_map(|r| by_name.get(&*r).copied()));
    }
    let kept = items.iter().zip(&keep).filter(|(_, k)| **k);
    kept.map(|(i, _)| &ir[i.span.0..i.span.1]).collect()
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
    let cast = edit_for(ir, &sym, &block_words(ir), store, |l| {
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
        let edge = Path::new(manifest_dir)
            .join("../recant-lift/tests/support/const_args_edge.rs")
            .canonicalize()
            .expect("const_args_edge.rs");
        let edge_bytes = std::fs::read(&edge).expect("read const_args_edge.rs");
        crate::ir::cached_build(
            "const-args-edge",
            &[recant_lift::llvm::RUSTC_TARGET.as_bytes(), &edge_bytes],
            || {
                let dir =
                    Path::new(tmp_dir).join(format!("const-args-edge-{}", std::process::id()));
                std::fs::create_dir_all(&dir).expect("temporary directory");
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
            },
        )
    })
}
