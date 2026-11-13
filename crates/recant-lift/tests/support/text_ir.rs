//! The module text's near misses (#509's review), shared by the lifter's
//! `tests/grammar.rs` and recant-smt's `tests/certs/grammar.rs`: the
//! kernels fixture's IR (rustc's) with one byte, one line or the line ends
//! changed. Each is refused by both readers, by the rule it names, before
//! any reading: the bytes, the line kinds, the lexing of every line, the
//! header order, the data layout, one definition per name. The re-check's
//! probes (dl02, t_src_after, t_layout_after, t_body_escape) and its hidden
//! entities are here, made from this module, with the names of its files.

use super::edit::edited;
use super::grammar_ir::{NearMiss, POT, QR, module_edited};

const BYTE: &str = "a byte outside the module alphabet";
const KIND: &str = "a module line of no allowed kind";
const LEX: &str = "a module line that does not lex";
const LAYOUT: &str = "not exactly one data layout, rustc's";
const TWICE: &str = "a name defined twice in the module";

/// The lines of `quarter_round` (its `define` line to its `}`).
fn quarter_round(ir: &str) -> String {
    let mut out = Vec::new();
    let mut inside = false;
    for l in ir.lines() {
        inside |= l.starts_with("define ") && l.contains(QR);
        if inside {
            out.push(l);
            if l == "}" {
                break;
            }
        }
    }
    out.join("\n")
}

/// The review's probes (cr01, e03r, dl01), the re-check's, and the other
/// bytes, line kinds and joined lines no real module has, each with the
/// rule both readers name.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let mut all = review(ir);
    all.extend(recheck(ir));
    all
}

/// The module with its line that starts with `head` written twice.
fn twice(ir: &str, head: &str) -> String {
    module_edited(ir, head, |l| format!("{l}\n{l}"))
}

/// The re-check's near misses: a line that holds two entities (a joined
/// target line, an entity hidden after a metadata line or in an untaken
/// body), a target line after the first entity, a block comment, and a
/// global, a `declare` and an attribute group defined twice (each read by
/// no reader, so the one-definition rule alone decides).
fn recheck(ir: &str) -> Vec<NearMiss> {
    let layout = ir
        .lines()
        .find(|l| l.starts_with("target datalayout"))
        .expect("the layout")
        .to_string();
    let big = layout.replace("= \"e-", "= \"E-");
    let store = "store i32 %_0.i18, ptr %2, align 4";
    let nm = |what: &'static str, ir: String, want: &'static str| NearMiss {
        what,
        at: QR,
        ir,
        want,
    };
    vec![
        nm(
            "dl02: a big-endian layout joined to the `target triple` line",
            module_edited(ir, "target triple", |l| format!("{l} {big}")),
            KIND,
        ),
        nm(
            "t_src_after: `source_filename` and a big-endian layout on one line after the layout",
            module_edited(ir, "target datalayout", |l| {
                format!("{l}\nsource_filename = \"x\" {big}")
            }),
            KIND,
        ),
        nm(
            "t_layout_after: the layout line moved after the module's last line",
            format!(
                "{}{layout}\n",
                module_edited(ir, "target datalayout", |_| String::new())
            ),
            KIND,
        ),
        nm(
            "t_body_escape: a global and a function after a `}` in an untaken function's last line",
            edited(
                ir,
                POT,
                "  ret i32 %_0",
                "  ret i32 %_0 }  @h = global i32 1  define void @v() { start: ret void",
            ),
            KIND,
        ),
        nm(
            "an attribute group hidden after a metadata line",
            module_edited(ir, "!llvm.ident", |l| {
                format!("{l} attributes #1 = {{ cold }}")
            }),
            KIND,
        ),
        nm(
            "a `define` hidden after a metadata line",
            module_edited(ir, "!llvm.ident", |l| {
                format!("{l} define void @hidden() {{ ret void }}")
            }),
            KIND,
        ),
        nm(
            "a metadata node hidden after a metadata line",
            module_edited(ir, "!llvm.ident", |l| format!("{l} !999 = !{{}}")),
            KIND,
        ),
        nm(
            "a metadata node `! 999 = !{}` (spaced) hidden after a metadata line",
            module_edited(ir, "!llvm.ident", |l| format!("{l} ! 999 = !{{}}")),
            LEX,
        ),
        nm(
            "a block comment `/* */` on a body line",
            edited(ir, QR, store, &format!("{store} /* x */")),
            LEX,
        ),
        nm(
            "a block comment hides a store from LLVM",
            edited(ir, QR, &format!("  {store}"), &format!("  /* {store} */")),
            LEX,
        ),
        nm("a global defined twice", twice(ir, "@vtable.1 ="), TWICE),
        nm(
            "a `declare` twice",
            twice(ir, "declare double @llvm.fabs.f64("),
            TWICE,
        ),
        nm(
            "an attribute group twice",
            twice(ir, "attributes #1 ="),
            TWICE,
        ),
    ]
}

/// The review's near misses: bytes, line kinds, the layout, a `define`
/// twice.
fn review(ir: &str) -> Vec<NearMiss> {
    let store = "store i32 %_0.i18, ptr %2, align 4";
    let layout = ir
        .lines()
        .find(|l| l.starts_with("target datalayout"))
        .expect("the layout")
        .to_string();
    let qr = quarter_round(ir);
    let fake = qr.replace("i32 16)", "i32 15)");
    let n = 2 + fake.len() + 1;
    let e03r = module_edited(ir, "target datalayout", |l| {
        format!(
            "; c\r@alloc_probe = private unnamed_addr constant [{n} x i8] c\"x\n{fake}\n\", align 1 ; \"\n{l}"
        )
    });
    let line_of = |what: &str, edit: &str| edited(ir, QR, what, edit);
    vec![
        NearMiss {
            what: "cr01: a bare `\\r` ends the comment that hides a second store",
            at: QR,
            ir: line_of(
                store,
                &format!("{store} ; x\r  store i32 %a, ptr %_0, align 4"),
            ),
            want: BYTE,
        },
        NearMiss {
            what: "e03r: a comment's `\\r` hides a string's opening line (a fake `quarter_round`)",
            at: QR,
            ir: e03r,
            want: BYTE,
        },
        NearMiss {
            what: "dl01: the data layout indented and big-endian",
            at: QR,
            ir: module_edited(ir, "target datalayout", |l| {
                format!("  {}", l.replace("= \"e-", "= \"E-"))
            }),
            want: KIND,
        },
        NearMiss {
            what: "a tab in a body line",
            at: QR,
            ir: line_of(store, &store.replace("i32 %_0.i18,", "i32\t%_0.i18,")),
            want: BYTE,
        },
        NearMiss {
            what: "a NUL in a body line",
            at: QR,
            ir: line_of(store, &format!("{store}\0")),
            want: BYTE,
        },
        NearMiss {
            what: "a non-ASCII byte in a comment",
            at: QR,
            ir: line_of(store, &format!("{store} ; \u{e9}")),
            want: BYTE,
        },
        NearMiss {
            what: "`\\r\\n` line ends on the whole module",
            at: QR,
            ir: ir.replace('\n', "\r\n"),
            want: BYTE,
        },
        NearMiss {
            what: "a form feed between two lines",
            at: QR,
            ir: line_of(store, &format!("{store}\u{c}")),
            want: BYTE,
        },
        NearMiss {
            what: "no data layout",
            at: QR,
            ir: module_edited(ir, "target datalayout", |_| "; no layout".to_string()),
            want: LAYOUT,
        },
        NearMiss {
            what: "two data layouts",
            at: QR,
            ir: module_edited(ir, "target datalayout", |l| format!("{l}\n{layout}")),
            want: LAYOUT,
        },
        NearMiss {
            what: "a module line of no listed kind (`module asm`)",
            at: QR,
            ir: module_edited(ir, "target datalayout", |l| {
                format!("{l}\nmodule asm \"nop\"")
            }),
            want: KIND,
        },
        NearMiss {
            what: "an indented `define`",
            at: QR,
            ir: module_edited(ir, &qr[..qr.find('(').expect("(")], |l| format!("  {l}")),
            want: KIND,
        },
        NearMiss {
            what: "a second `define` of the same name",
            at: QR,
            ir: format!("{ir}\n{qr}\n"),
            want: TWICE,
        },
    ]
}
