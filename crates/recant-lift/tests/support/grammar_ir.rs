//! The line grammar's near misses and line mutants (#509), shared by the
//! lifter's `tests/grammar.rs` and recant-smt's `tests/certs/grammar.rs`.
//! Every near miss is the kernels fixture's IR (rustc's) with one line
//! changed, or one module line (or string) added; every line mutant is one
//! line of a function both readers take, changed by one token and printed
//! as LLVM prints it.

use super::edit::edited;

/// The `define` line marks of the functions the near misses change.
pub const AT: &str = "8chacha2013initial_state";
pub const QR: &str = "8chacha2013quarter_round";
pub const POT: &str = "5quant22rounding_divide_by_pot";

/// A near miss: what it is, the mark of the function read, its IR, and
/// the part of each reader's refusal that names the rule.
pub struct NearMiss {
    pub what: &'static str,
    pub at: &'static str,
    pub ir: String,
    pub want: &'static str,
}

/// The gate's refusals of a function line, the tail parser's, the module
/// text's (#509's review), and the name table's (#566).
pub const GATE: [&str; 25] = [
    "a line of no allowed shape",
    "a constant expression operand",
    "a name outside [-$._A-Za-z0-9]",
    "a line not as LLVM prints its tokens",
    "a character outside LLVM's tokens",
    "unclosed",
    "a `#` with no attribute group number",
    "text after a metadata attachment",
    "a byte outside the module alphabet",
    "a string that holds a raw newline",
    "a module line of no allowed kind",
    "not exactly one data layout, rustc's",
    "a name defined twice in the module",
    "a local name ",
    "a block's ",
    "a block ends without a terminator",
    "a function has no blocks",
    "a debug record has no instruction after it",
    "the debug record metadata ",
    "the panic argument ",
    "the definition of ",
    "the metadata ",
    "disallowed ",
    "invalid ",
    "a metadata attachment ",
];

/// The lines of the function whose `define` line holds `at`.
fn function<'t>(ir: &'t str, at: &str) -> Vec<&'t str> {
    let mut out = Vec::new();
    for l in ir
        .lines()
        .skip_while(|l| !(l.starts_with("define ") && l.contains(at)))
    {
        out.push(l);
        if l.starts_with('}') {
            break;
        }
    }
    out
}

/// The one global `@alloc_...` that the copies of `initial_state` read
/// (its 16 bytes `expand 32-byte k`).
pub fn sigma(ir: &str) -> String {
    let words = function(ir, AT).join(" ");
    let at = words.find("@alloc_").expect("the table of `initial_state`");
    let end = words[at..].find([',', ' ', ')']).expect("its end");
    words[at + 1..at + end].to_string()
}

/// The function a panic of `rounding_divide_by_pot` calls.
pub fn panic_callee(ir: &str) -> String {
    let line = function(ir, POT)
        .into_iter()
        .find(|l| l.starts_with("  tail call void @_"))
        .expect("a panic call");
    let rest = &line["  tail call void @".len()..];
    rest[..rest.find('(').expect("(")].to_string()
}

/// `ir` with its one module line that starts with `head` changed by `f`.
pub fn module_edited(ir: &str, head: &str, f: impl Fn(&str) -> String) -> String {
    assert_eq!(
        ir.lines().filter(|l| l.starts_with(head)).count(),
        1,
        "{head}"
    );
    let lines: Vec<String> = ir
        .lines()
        .map(|l| if l.starts_with(head) { f(l) } else { l.into() })
        .collect();
    lines.join("\n") + "\n"
}

/// `ir` with `lines` put before its one line that starts with `head`.
fn before(ir: &str, head: &str, lines: &str) -> String {
    module_edited(ir, head, |l| format!("{lines}\n{l}"))
}

/// A string (of a global put before the line that starts with `head`)
/// that holds `inner` after a raw newline, then closes after `after`: the
/// readers' raw lines then hold `inner`'s lines (#503's fifth re-check).
fn in_string(ir: &str, head: &str, inner: &str, after: &str) -> String {
    let content = format!("x\n{inner}");
    let n = content.len() - after.len();
    let lines = format!("@alloc_probe = private unnamed_addr constant [{n} x i8] c\"{content}");
    before(ir, head, &lines)
}

/// #509's probes (`v07`, `a06`, `a07`, `e01`, `e03`, `d01`) and their
/// twins on `quarter_round` (untouched by the local arrays' pass), the
/// module-line near misses, each with the part of both readers' refusal.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let g = sigma(ir);
    let head = format!("@{g} = ");
    let qr = function(ir, QR).join("\n");
    let callee = panic_callee(ir);
    let declare = format!("declare void @{callee}(");
    let group = ir
        .lines()
        .find(|l| l.starts_with(&declare))
        .and_then(|l| l.rsplit(' ').next())
        .expect("the declaration's group")
        .to_string();
    let store = "store i32 %counter, ptr %s.sroa.6.0._0.sroa_idx, align 4";
    let qr_store = "store i32 %_0.i13, ptr %_0, align 4";
    let shape = "a line of no allowed shape";
    let definition = "the definition of `@alloc_";
    let newline = "a string that holds a raw newline (rustc writes `\\0A`)";
    let sigma_line = |f: &dyn Fn(&str) -> String| module_edited(ir, &head, f);
    vec![
        NearMiss {
            what: "v07: two stores on one line",
            at: AT,
            ir: edited(
                ir,
                AT,
                store,
                &format!("{store} store i32 %counter, ptr %_0, align 4"),
            ),
            want: "a module line of no allowed kind",
        },
        NearMiss {
            what: "v07 in `quarter_round`: two stores on one line",
            at: QR,
            ir: edited(
                ir,
                QR,
                qr_store,
                &format!("{qr_store} store i32 %a, ptr %_0, align 4"),
            ),
            want: "a module line of no allowed kind",
        },
        NearMiss {
            what: "a06: a comma inside a string attribute (`noundef\"`)",
            at: AT,
            ir: edited(
                ir,
                AT,
                "i32 noundef %counter",
                "i32 noundef \"x\"=\"q %w, i32 noundef\" %counter",
            ),
            want: shape,
        },
        NearMiss {
            what: "a07: a comma inside a string attribute (a phantom parameter)",
            at: AT,
            ir: edited(
                ir,
                AT,
                "i32 noundef %counter",
                "i32 noundef \"x\"=\"q %w, i32 noundef \" %counter",
            ),
            want: shape,
        },
        NearMiss {
            what: "a07 in `quarter_round`",
            at: QR,
            ir: edited(
                ir,
                QR,
                "i32 noundef %a,",
                "i32 noundef \"x\"=\"q %w, i32 noundef \" %a,",
            ),
            want: shape,
        },
        NearMiss {
            what: "e01: a string holds a fake definition of the table",
            at: AT,
            ir: in_string(
                ir,
                &head,
                &format!(
                    "@{g} = private unnamed_addr constant [16 x i8] c\", section \"pwned\", align 4"
                ),
                "\", section \"pwned\", align 4",
            ),
            want: newline,
        },
        NearMiss {
            what: "e01 of an allowed shape: the fake definition is a table line",
            at: AT,
            ir: in_string(
                ir,
                &head,
                &format!(
                    "@{g} = private unnamed_addr constant [16 x i8] c\", section       \", align 4\n\", align 1"
                ),
                "\", section       \", align 4\n\", align 1",
            ),
            want: newline,
        },
        NearMiss {
            what: "e03: a string holds a fake `quarter_round` (rotate 16 to 15)",
            at: QR,
            ir: in_string(
                ir,
                "target datalayout",
                &format!("{}\n\", align 1", qr.replace("i32 16)", "i32 15)")),
                "\", align 1",
            ),
            want: newline,
        },
        NearMiss {
            what: "d01: a quoted name holding ` = ` in `quarter_round`",
            at: QR,
            ir: edited(
                ir,
                QR,
                "%_0.i13 = add i32 %_0.i17, %_0.i15",
                "%_0.i13 = add i32 %_0.i17, %_0.i15\n  %\"_0.i13 = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 0)\" = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 0)",
            ),
            want: "a name outside [-$._A-Za-z0-9]",
        },
        NearMiss {
            what: "the table `internal`",
            at: AT,
            ir: sigma_line(&|l| l.replace("= private unnamed_addr", "= internal unnamed_addr")),
            want: definition,
        },
        NearMiss {
            what: "the table `thread_local`",
            at: AT,
            ir: sigma_line(&|l| {
                l.replace("private unnamed_addr", "private thread_local unnamed_addr")
            }),
            want: definition,
        },
        NearMiss {
            what: "the table in `addrspace(1)`",
            at: AT,
            ir: sigma_line(&|l| {
                l.replace(
                    "unnamed_addr constant",
                    "unnamed_addr addrspace(1) constant",
                )
            }),
            want: definition,
        },
        NearMiss {
            what: "the table's `k` escaped (`\\6B`, which LLVM prints as `k`)",
            at: AT,
            ir: sigma_line(&|l| l.replace("32-byte k\"", "32-byte \\6B\"")),
            want: definition,
        },
        NearMiss {
            what: "the table `zeroinitializer`",
            at: AT,
            ir: sigma_line(&|l| l.replace("c\"expand 32-byte k\"", "zeroinitializer")),
            want: definition,
        },
        NearMiss {
            what: "a big-endian data layout",
            at: AT,
            ir: module_edited(ir, "target datalayout", |l| l.replace("= \"e-", "= \"E-")),
            want: "not exactly one data layout, rustc's",
        },
        NearMiss {
            what: "the panic's `declare` with one more attribute",
            at: POT,
            ir: module_edited(ir, &declare, |l| format!("{l} cold")),
            want: "the declaration of `@",
        },
        NearMiss {
            what: "the panic's attribute group with a string ` noreturn`",
            at: POT,
            ir: module_edited(ir, &format!("attributes {group} = "), |l| {
                l.replace(" }", " \"x\"=\" noreturn\" }")
            }),
            want: "the attribute group `#",
        },
    ]
}

#[path = "grammar_mutants.rs"]
#[allow(dead_code)]
mod grammar_mutants;
#[allow(unused_imports)]
pub use grammar_mutants::*;
