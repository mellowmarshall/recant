//! The near misses of LLVM's token boundaries (#516), shared by the
//! lifter's `tests/grammar.rs`, recant-smt's `tests/certs/grammar.rs` and
//! the opt-in `tests/llvm_as.rs`: the kernels fixture's IR (rustc's) with
//! one line changed. The third review's probes (h01, h05, h06, g01, i01,
//! i02, the attribute group `#03`) and one near miss per token class of
//! LLVM 23.1.1's lexer: a word glued after a token that LLVM ends before
//! it, an id not as LLVM prints it, a second instruction that has a
//! value, and #516's review's labels after an instruction (x1c, x1d).
//! Each is refused by both readers, before any reading, by the rule it
//! names.

use super::edit::edited;
use super::grammar_ir::{NearMiss, QR, module_edited};

const GLUE: &str = "two tokens with no space between them";
const ID: &str = "a number of a name or label not as LLVM prints it";
const SECOND: &str = "a second entity or instruction on a body line";
const LEX: &str = "a module line that does not lex";

/// The global line whose last token is `!guid !7` (a panic message).
const GUID7: &str = "@alloc_cbe8703f6803762c8f49523cc49dff1a =";
/// An untaken function (`core::option::Option::zip`) and its jump to `%bb9`.
const ZIP: &str = "3zipnECshq2QdMHpX5K_7kernels";
const BR: &str = "  br label %bb9";
/// `quarter_round`'s last store.
const STORE: &str = "store i32 %_0.i18, ptr %2, align 4";

/// The near misses of the token boundaries, each with its rule.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what: &'static str, ir: String, want: &'static str| NearMiss {
        what,
        at: QR,
        ir,
        want,
    };
    let guid = |tail: &str| module_edited(ir, GUID7, |l| format!("{l}{tail}"));
    let guid_line = |old: &str, new: &str| module_edited(ir, GUID7, |l| l.replace(old, new));
    let store = |new: String| edited(ir, QR, STORE, &new);
    vec![
        nm(
            "h01: `!7define` hides a `define` after a global's `!guid !7`",
            guid("define void @zz_hidden() { ret void }"),
            GLUE,
        ),
        nm(
            "h05: `!7declare` hides a `declare`",
            guid("declare void @zz_d()"),
            GLUE,
        ),
        nm(
            "h06: `!7module` hides a `module asm`",
            guid("module asm \"nop\""),
            GLUE,
        ),
        nm(
            "g01: `4store` hides a second store on a body line",
            store(format!("{STORE}store i32 %a, ptr %_0, align 4")),
            GLUE,
        ),
        nm(
            "i01: a second instruction with a value (`atomicrmw`, numbered by LLVM)",
            store(format!("{STORE} atomicrmw xchg ptr %_0, i32 7 seq_cst")),
            SECOND,
        ),
        nm(
            "i02: a second `xor` with no `%N =` after a `xor`",
            edited(
                ir,
                QR,
                "%_16 = xor i32 %_0.i12, %_0.i17",
                "%_16 = xor i32 %_0.i12, %_0.i17 xor i32 %a, %b",
            ),
            SECOND,
        ),
        nm(
            "a second call with a function type (`call void (ptr) @f(`) after a store",
            store(format!("{STORE} call void (ptr) @llvm.trap(ptr %_0)")),
            SECOND,
        ),
        nm(
            "#03: `attributes #00 = { cold }` after rustc's `#0` (LLVM replaces group 0)",
            module_edited(ir, "attributes #0 = ", |l| {
                format!("{l}\nattributes #00 = {{ cold }}")
            }),
            ID,
        ),
        nm(
            "#4294967297: a group number LLVM wraps to #1",
            module_edited(ir, "attributes #1 = ", |l| {
                format!(
                    "{l}\n{}",
                    l.replace("attributes #1 =", "attributes #4294967297 =")
                )
            }),
            ID,
        ),
        nm(
            "`%02` for `%2` (LLVM reads the same value)",
            store(STORE.replace("ptr %2,", "ptr %02,")),
            ID,
        ),
        nm("`!07` for `!7`", guid_line("!guid !7", "!guid !07"), ID),
        nm(
            "a label `00:` for the entry block",
            edited(ir, QR, "start:", "00:"),
            ID,
        ),
        nm(
            "x1c: a label `999:` after a `br`, then `unreachable` (LLVM: a new block)",
            edited(ir, ZIP, BR, &format!("{BR} 999:\n  unreachable")),
            SECOND,
        ),
        nm(
            "x1d: a label `-1:` after a `br`, then `unreachable` (LLVM: a new block)",
            edited(ir, ZIP, BR, &format!("{BR} -1:\n  unreachable")),
            SECOND,
        ),
        nm(
            "a keyword glued to `.x` (`align.x 1`)",
            guid_line("align 1,", "align.x 1,"),
            GLUE,
        ),
        nm(
            "a word ending in `c` glued to a string (`xc\"...\"`)",
            guid_line("[25 x i8] c\"", "[25 x i8] xc\""),
            GLUE,
        ),
        nm(
            "a type `i32` glued to a name (`i32%_0.i18`)",
            store(STORE.replace("i32 %_0.i18", "i32%_0.i18")),
            GLUE,
        ),
        nm(
            "a type `i32` glued to a word (`i32store`)",
            store(STORE.replace("store i32 %_0.i18", "store i32store %_0.i18")),
            GLUE,
        ),
        nm(
            "a keyword glued to a number (`align-4`)",
            store(STORE.replace("align 4", "align-4")),
            GLUE,
        ),
        nm(
            "a numbered name glued to a word (`%2x`)",
            store(STORE.replace("ptr %2,", "ptr %2x,")),
            GLUE,
        ),
        nm(
            "a named name glued to a string (`%_0.i18\"x\"`)",
            store(STORE.replace("%_0.i18,", "%_0.i18\"x\",")),
            GLUE,
        ),
        nm(
            "a metadata name glued to `!7` (`!guid!7`)",
            guid_line("!guid !7", "!guid!7"),
            GLUE,
        ),
        nm(
            "a quoted name glued to a word (`@\"alloc...\"x`)",
            guid_line(
                "@alloc_cbe8703f6803762c8f49523cc49dff1a =",
                "@\"alloc_cbe8703f6803762c8f49523cc49dff1a\"x =",
            ),
            GLUE,
        ),
        nm(
            "a string glued to a word (`c\"...\"x`)",
            guid_line("finite\",", "finite\"x,"),
            GLUE,
        ),
        nm(
            "a quoted label `\"zz\":` after a store",
            store(format!("{STORE} \"zz\":")),
            "a quoted label",
        ),
        nm(
            "a hex number glued to a word (`0x1Fstore`)",
            guid_line("align 1,", "align 0x1Fstore,"),
            GLUE,
        ),
        nm(
            "a `s0x` integer glued to a string (`s0x1F\"x\"`)",
            guid_line("align 1,", "align s0x1F\"x\","),
            GLUE,
        ),
        nm(
            "a float glued to a word (`1.5e` then `x`)",
            guid_line("align 1,", "align 1.5ex,"),
            GLUE,
        ),
        nm(
            "`+inf` glued to a word",
            guid_line("align 1,", "align +infx,"),
            GLUE,
        ),
        nm(
            "a `+` that starts no number (`+1`)",
            guid_line("align 1,", "align +1,"),
            "a `+` that starts no number",
        ),
        nm(
            "`...` glued to a word",
            guid_line("align 1,", "align ...x,"),
            GLUE,
        ),
        nm(
            "a word LLVM cuts after `cc` (`cc10`)",
            guid_line("private unnamed_addr", "private cc10 unnamed_addr"),
            "a word LLVM cuts after `cc`",
        ),
        nm(
            "`#define`: a `#` with no group before a word",
            guid(" #define void @zz_hidden() { ret void }"),
            "a `#` with no group",
        ),
        nm("`$c`: a comdat name", guid(" $c = comdat any"), "a `$`"),
        nm(
            "`^0`: a summary entry",
            guid(" ^0 = module: (path: \"x\", hash: (0, 0, 0, 0, 0))"),
            LEX,
        ),
    ]
}
