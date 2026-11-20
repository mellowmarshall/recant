//! The second target's near misses (#511), shared by the lifter's
//! `tests/target32.rs` and recant-smt's `tests/certs/target32.rs`: the
//! committed RV32IM IR of the kernels fixture (`recant-lift-kernels/ir32`,
//! rustc's, made by `recant-ir32`) with one line changed, and the host
//! kernels IR with one line changed to an RV32IM shape. Each is refused by
//! both readers, by the rule it names: the target lines (a layout of no
//! target, both targets' layouts, the other target's triple, two triples),
//! a 64-bit-only line shape in a 32-bit module, a 32-bit-only line shape in
//! a 64-bit module, and one near miss per production alternative the
//! 32-bit target added (`dso_local`, a narrow parameter's extension, the
//! index type of a `getelementptr`, a copy and a panic's `usize`, the
//! `declare` and the attribute group of a panic's callee, a table's
//! global). LLVM 23.1.1 reads each of them (`tests/llvm_as.rs` pins it:
//! a call may state another function type than its callee's `declare`).

use super::edit::edited;
use super::grammar_ir::{NearMiss, module_edited};

/// The RV32IM IR of the kernels fixture.
pub const KERNELS32: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
/// The RV32IM IR of the other fixture crates: the suite, gaps, outputs.
pub const OTHERS32: [(&str, &str); 3] = [
    (
        "suite",
        include_str!("../../../recant-lift-kernels/ir32/suite.ll"),
    ),
    (
        "gaps",
        include_str!("../../../recant-lift-kernels/ir32/gaps.ll"),
    ),
    (
        "outputs",
        include_str!("../../../recant-lift-kernels/ir32/outputs.ll"),
    ),
];

/// The readers' refusals the near misses name.
pub const TRIPLE: &str = "a target triple not the data layout's target's";
pub const LAYOUT: &str = "not exactly one data layout, rustc's";
pub const SHAPE: &str = "a line of no allowed shape";
pub const EXPRESSION: &str = "a constant expression operand";
pub const DECLARE: &str = "the declaration of";
pub const GROUP: &str = "the attribute group";
pub const TABLE: &str = "the definition of";

/// Functions (a part of their symbol) both readers take on both targets.
pub const BYTE: &str = "10crc32_byte(";
pub const STATE: &str = "8chacha2013initial_state(";
pub const POT: &str = "22rounding_divide_by_pot(";
pub const BLOCK: &str = "12update_block(";
/// The checker reads it (the lifter refuses its run-time index).
pub const LOAD: &str = "12refused_load(";
/// The suite's functions of #477's pointer-iterator form (#536), read with
/// `%data.0` placed.
pub const UPDATE: &str = "7adler326update(";
pub const CHECKSUM: &str = "7adler328checksum(";
/// The kernels' `q16::wrap_angle`: on RV32IM its `srem i64` is `sdiv`,
/// `mul` and `sub` (#536).
pub const WRAP: &str = "3q1610wrap_angle(";
/// The workloads' `deflate::length_index` (#539): on RV32IM its index is
/// a `phi` of 29 constants.
pub const LENGTH_INDEX: &str = "7deflate12length_index(";
/// The refusals of the form's near misses.
pub const ZEXT_STEP: &str = "`zext` index `%_0.i` into derived slice pointer `%iter.sroa.0.08`";

const X86_LAYOUT: &str =
    "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";
const RV32_LAYOUT: &str = "e-m:e-p:32:32-i64:64-n32-S128";

/// Each function of `ir` in a module of its own (the scan's): the target
/// lines, every global, the function, every `declare` and attribute
/// group, each line rustc's, in LLVM's order.
fn bang_nums(s: &str) -> Vec<&str> {
    let (b, mut q, mut i, mut out) = (s.as_bytes(), false, 0, Vec::new());
    while i < b.len() {
        if b[i] == b'"' {
            q = !q;
        } else if !q && b[i] == b';' {
            break;
        } else if !q && b[i] == b'!' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            let n = b[i + 1..].iter().take_while(|x| x.is_ascii_digit()).count();
            out.push(&s[i + 1..i + 1 + n]);
            i += n;
        }
        i += 1;
    }
    out
}

pub fn small_modules(ir: &str) -> Vec<(String, String)> {
    let starts = |l: &str, w: &[&str]| w.iter().any(|x| l.starts_with(x));
    let pick = |w: &[&str]| -> Vec<&str> { ir.lines().filter(|l| starts(l, w)).collect() };
    let (head, globals) = (pick(&["source_filename", "target "]), pick(&["@"]));
    let tail = pick(&["declare ", "attributes "]);
    let defs: std::collections::BTreeMap<&str, (usize, &str)> = ir
        .lines()
        .filter(|l| l.starts_with('!'))
        .enumerate()
        .filter_map(|(i, l)| {
            l.split_once('=')
                .and_then(|(h, _)| Some((h.trim().strip_prefix('!')?, (i, l))))
        })
        .filter(|(id, _)| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
        .collect();
    let mut out = Vec::new();
    let mut body: Option<(String, Vec<&str>)> = None;
    for l in ir.lines() {
        if l.starts_with("define ") {
            let rest = &l[l.find(" @").expect("@") + 2..];
            body = Some((rest[..rest.find('(').expect("(")].to_string(), Vec::new()));
        }
        if let Some((sym, lines)) = body.as_mut() {
            lines.push(l);
            if l == "}" {
                let mut stack: Vec<&str> = globals
                    .iter()
                    .chain(lines.iter())
                    .flat_map(|x| bang_nums(x))
                    .collect();
                let (mut seen, mut keep) = (
                    std::collections::BTreeSet::new(),
                    std::collections::BTreeMap::new(),
                );
                while let Some(id) = stack.pop() {
                    if seen.insert(id)
                        && let Some(&(ord, ml)) = defs.get(id)
                    {
                        keep.insert(ord, ml);
                        stack.extend(bang_nums(ml));
                    }
                }
                let mut mtail = tail.clone();
                mtail.extend(keep.into_values());
                let parts = [head.clone(), globals.clone(), lines.clone(), mtail];
                out.push((sym.clone(), parts.map(|p| p.join("\n")).join("\n\n") + "\n"));
                body = None;
            }
        }
    }
    out
}

fn nm(what: &'static str, at: &'static str, ir: String, want: &'static str) -> NearMiss {
    NearMiss { what, at, ir, want }
}

/// The RV32IM module's near misses.
pub fn near_misses32() -> Vec<NearMiss> {
    let ir = KERNELS32;
    let layout = |s: &str| format!("target datalayout = \"{s}\"");
    let table = ir
        .lines()
        .find(|l| l.starts_with("@") && l.contains("5crc325TABLE ="))
        .expect("the table");
    let table_head = &table[..table.find(" = ").expect("=") + 3];
    let panic_decl = ir
        .lines()
        .find(|l| l.starts_with("declare dso_local void @") && l.contains("9panic_fmt("))
        .expect("panic_fmt declare");
    let panic_head = &panic_decl[..panic_decl.find('(').expect("(") + 1];
    let copy = edited(
        ir,
        STATE,
        "i32(ptr noundef nonnull align 4 dereferenceable(48) %_0",
        "i64(ptr noundef nonnull align 4 dereferenceable(48) %_0",
    );
    vec![
        nm(
            "x86-64's layout in an RV32IM module",
            BYTE,
            module_edited(ir, "target datalayout", |_| layout(X86_LAYOUT)),
            TRIPLE,
        ),
        nm(
            "a layout of no target (big-endian)",
            BYTE,
            module_edited(ir, "target datalayout", |_| {
                layout("E-m:e-p:32:32-i64:64-n32-S128")
            }),
            LAYOUT,
        ),
        nm(
            "both targets' layouts",
            BYTE,
            module_edited(ir, "target datalayout", |l| {
                format!("{l}\n{}", layout(X86_LAYOUT))
            }),
            LAYOUT,
        ),
        nm(
            "x86-64's triple with RV32IM's layout",
            BYTE,
            module_edited(ir, "target triple", |_| {
                "target triple = \"x86_64-unknown-linux-gnu\"".into()
            }),
            TRIPLE,
        ),
        nm(
            "two triples",
            BYTE,
            module_edited(ir, "target triple", |l| format!("{l}\n{l}")),
            TRIPLE,
        ),
        nm(
            "a 64-bit index (x86-64's shape) in an RV32IM module",
            STATE,
            edited(ir, STATE, "ptr %_0, i32 48", "ptr %_0, i64 48"),
            SHAPE,
        ),
        nm(
            "a `define` with no `dso_local` (RV32IM)",
            BYTE,
            edited(ir, BYTE, "define dso_local noundef", "define noundef"),
            SHAPE,
        ),
        nm(
            "a 32-bit parameter with `zeroext` (RV32IM)",
            BYTE,
            edited(ir, BYTE, "i32 noundef %crc", "i32 noundef zeroext %crc"),
            SHAPE,
        ),
        nm(
            "x86-64's copy intrinsic in an RV32IM module",
            STATE,
            edited(
                &copy,
                STATE,
                "%s.sroa.0, i32 48, i1",
                "%s.sroa.0, i64 48, i1",
            ),
            SHAPE,
        ),
        nm(
            "a panic's `inttoptr (i64 N to ptr)` in an RV32IM module",
            POT,
            edited(
                ir,
                POT,
                "inttoptr (i32 43 to ptr)",
                "inttoptr (i64 43 to ptr)",
            ),
            EXPRESSION,
        ),
        nm(
            "a panic's 64-bit `usize` in an RV32IM module",
            LOAD,
            edited(ir, LOAD, "i32 noundef 16", "i64 noundef 16"),
            SHAPE,
        ),
        nm(
            "a panic callee's `declare` with no `dso_local` (RV32IM)",
            POT,
            module_edited(ir, panic_head, |l| {
                l.replacen("declare dso_local void", "declare void", 1)
            }),
            DECLARE,
        ),
        nm(
            "a panic callee's attribute group with x86-64's CPU (RV32IM)",
            POT,
            module_edited(ir, "attributes #20 ", |l| {
                l.replace(
                    "\"target-cpu\"=\"generic-rv32\"",
                    "\"target-cpu\"=\"x86-64\"",
                )
            }),
            GROUP,
        ),
        nm(
            "a table with no `dso_local` (RV32IM)",
            BLOCK,
            module_edited(ir, table_head, |l| {
                l.replacen("dso_local local_unnamed_addr", "local_unnamed_addr", 1)
            }),
            TABLE,
        ),
    ]
}

/// The near misses of #477's pointer-iterator form on RV32IM (#536): the
/// suite's `adler32::update` with one line changed, read with `%data.0`
/// placed. Each is refused by both readers by the rule it names: a step
/// by a `zext ... to i32` value (on RV32IM a run-time index of the memory
/// reading, not a pointer step), x86-64's `i64` step in an RV32IM module,
/// and a relational pointer comparison.
pub fn near_misses_ptr32() -> Vec<NearMiss> {
    let ir = OTHERS32[0].1;
    let step = "ptr %iter.sroa.0.08, i32 1";
    vec![
        nm(
            "a pointer step by a `zext ... to i32` value (RV32IM)",
            UPDATE,
            edited(ir, UPDATE, step, "ptr %iter.sroa.0.08, i32 %_0.i"),
            ZEXT_STEP,
        ),
        nm(
            "x86-64's `i64` pointer step in an RV32IM module",
            UPDATE,
            edited(ir, UPDATE, step, "ptr %iter.sroa.0.08, i64 1"),
            SHAPE,
        ),
        nm(
            "a relational comparison of two pointers (RV32IM)",
            UPDATE,
            edited(
                ir,
                UPDATE,
                "icmp eq ptr %spec.select, %_6.i",
                "icmp ult ptr %spec.select, %_6.i",
            ),
            "pointer `icmp ult`",
        ),
    ]
}

/// The near misses of `sub i64` in the two-word form on RV32IM (#536):
/// the kernels' `q16::wrap_angle` with its `sub` line changed, each
/// refused by both readers by the rule it names.
pub fn near_misses_sub32() -> Vec<NearMiss> {
    let ir = KERNELS32;
    let sub = "%_9.i.decomposed = sub i64 %_8, %0";
    let to = |new: &str| edited(ir, WRAP, sub, new);
    vec![
        nm(
            "`sub i64` of `undef`",
            WRAP,
            to("%_9.i.decomposed = sub i64 %_8, undef"),
            "undef",
        ),
        // a use of a name no line defines is IR that LLVM rejects: since
        // #566 the gates' name tables refuse it first
        nm(
            "`sub i64` of a value no line defines",
            WRAP,
            to("%_9.i.decomposed = sub i64 %_8, %r"),
            "a local name with no definition in the function: `%r` (used as `i64`)",
        ),
        nm(
            "`sub i128`",
            WRAP,
            to("%_9.i.decomposed = sub i128 %_8, %0"),
            "i128",
        ),
    ]
}

/// The host module's near misses: an RV32IM shape on one line of the
/// kernels fixture's x86-64 IR (`host`).
pub fn near_misses64(host: &str) -> Vec<NearMiss> {
    let copy = edited(
        host,
        STATE,
        "i64(ptr noundef nonnull align 4 dereferenceable(48) %_0",
        "i32(ptr noundef nonnull align 4 dereferenceable(48) %_0",
    );
    vec![
        nm(
            "RV32IM's layout in an x86-64 module",
            BYTE,
            module_edited(host, "target datalayout", |_| {
                format!("target datalayout = \"{RV32_LAYOUT}\"")
            }),
            TRIPLE,
        ),
        nm(
            "a `define` with `dso_local` (x86-64)",
            BYTE,
            edited(
                host,
                BYTE,
                "define noundef i32 @",
                "define dso_local noundef i32 @",
            ),
            SHAPE,
        ),
        nm(
            "an 8-bit parameter with `zeroext` (x86-64)",
            BYTE,
            edited(host, BYTE, "i8 noundef %byte", "i8 noundef zeroext %byte"),
            SHAPE,
        ),
        nm(
            "a 32-bit index (RV32IM's shape) in an x86-64 module",
            STATE,
            edited(host, STATE, "ptr %_0, i64 48", "ptr %_0, i32 48"),
            SHAPE,
        ),
        nm(
            "RV32IM's copy intrinsic in an x86-64 module",
            STATE,
            edited(
                &copy,
                STATE,
                "%s.sroa.0, i64 48, i1",
                "%s.sroa.0, i32 48, i1",
            ),
            SHAPE,
        ),
    ]
}

/// The root of a crate of the workloads' modules that
/// `deflate::length_index` needs (`deflate`, `huffman`, `inflate`,
/// `lz77`), each by its path in `src` (the workloads' source directory),
/// as `#![no_std]` with `alloc` (#539: the workloads' RV32IM IR is not
/// committed). The function's lines are the whole crate's but for the
/// name of a panic location's constant (its file path).
pub fn deflate_crate(src: &str) -> String {
    let mut text = "#![no_std]\nextern crate alloc;\n".to_string();
    for m in ["deflate", "huffman", "inflate", "lz77"] {
        text += &format!("#[path = {:?}]\npub mod {m};\n", format!("{src}/{m}.rs"));
    }
    text
}

/// The near misses of the bound of a `phi` of constants (#539): RV32IM's
/// `deflate::length_index` (in `ir`, the crate of [`deflate_crate`]) with
/// one incoming constant of its index's `phi` changed. The lifter refuses
/// each by its bound (29 words, so a bound of 29 is past the end; `-1` is
/// no bound); the checker reads each, and its bound lemma is refuted.
pub fn near_misses_phi32(ir: &str) -> Vec<NearMiss> {
    let to = |old: &str, new: &str| edited(ir, LENGTH_INDEX, old, new);
    vec![
        nm(
            "an incoming constant one past the table (29 of 29 words)",
            LENGTH_INDEX,
            to("[ 28, %start ]", "[ 29, %start ]"),
            "that the lifter bounds at 29:",
        ),
        nm(
            "an incoming constant of `-1`",
            LENGTH_INDEX,
            to("[ 0, %bb6.i.28 ]", "[ -1, %bb6.i.28 ]"),
            "that the lifter bounds at 4294967295:",
        ),
    ]
}

/// `huffman::count_lengths` (#540): on RV32IM a loop of one block with a
/// constant trip count (16) and a store, which both readers fold.
pub const COUNT_LENGTHS: &str = "7huffman13count_lengths(";

/// The root of a crate of the workloads' `huffman` module alone, by its
/// path in `src` (the workloads' source directory), as the arrays fixture
/// holds it (`#[path]`, `arrays.rs`), compiled under the crate name
/// `arrays` (#540): its `count_lengths` is the arrays fixture's copy.
pub fn huffman_crate(src: &str) -> String {
    format!(
        "#![no_std]\nextern crate alloc;\n#[path = {:?}]\npub mod huffman;\n",
        format!("{src}/huffman.rs")
    )
}

/// The near misses of the trip fold (#540): RV32IM's `count_lengths` (in
/// `ir`) with one line changed. The lifter's refusal is `want`; the
/// checker's test pins its own. The exit compared with 17: 17 copies, and
/// copy 16 loads byte 16 of the 16 bytes of `%lengths`. The exit compared
/// with 65: past the 64 iterations of the lifter's rule 1. `samesign` on
/// `-16`: the first compare's operands have different signs, a poison
/// control value. A store into `%lengths` at the counter's index: an
/// `i16` access to the `i8` array. The step a data value: the
/// control reads a load, so no fold, and the loop is read as before
/// (the counter's index bounded by nothing).
pub fn near_misses_fold32(ir: &str) -> Vec<NearMiss> {
    let to = |old: &str, new: &str| edited(ir, COUNT_LENGTHS, old, new);
    let exit = "ult i32 %spec.select7, 16";
    vec![
        nm(
            "the exit compared with 17 (a load at byte 16)",
            COUNT_LENGTHS,
            to(exit, "ult i32 %spec.select7, 17"),
            "an `i8` access at byte 16 of `%lengths` (16 bytes)",
        ),
        nm(
            "the exit compared with 65 (past 64 iterations)",
            COUNT_LENGTHS,
            to(exit, "ult i32 %spec.select7, 65"),
            "a constant trip count above 64",
        ),
        nm(
            "`samesign` on operands of different signs",
            COUNT_LENGTHS,
            to(exit, "ult i32 %spec.select7, -16"),
            "`samesign` that the constants violate",
        ),
        nm(
            "a store into `%lengths` at the counter's index",
            COUNT_LENGTHS,
            to(
                "store i16 %_0.i, ptr %1, align 2",
                "store i16 %_0.i, ptr %0, align 2",
            ),
            "overlapping accesses at byte 0 (`i16`) and byte 0 (`i8`) of `%lengths`",
        ),
        nm(
            "the step a data value",
            COUNT_LENGTHS,
            to(
                "add nuw i32 %spec.select7, %_0.i1.i.i",
                "add nuw i32 %spec.select7, %_0.i4",
            ),
            "that the lifter bounds at 4294967295",
        ),
    ]
}

/// RV32IM's `count_lengths` (in `ir`) with the exit compared with 15:
/// both readers fold 15 iterations (the count each states agrees).
pub fn exit_at_15(ir: &str) -> String {
    edited(
        ir,
        COUNT_LENGTHS,
        "ult i32 %spec.select7, 16",
        "ult i32 %spec.select7, 15",
    )
}

/// RV32IM's `count_lengths` (in `ir`) with the index of `counts` the
/// counter: after the fold copy `j` adds 1 to `counts[j]` at the constant
/// index `j`, the host's form of a store at a constant index, which both
/// readers take (it is `counts[j] += 1` for each `j`, not a near miss).
pub fn counts_at_counter(ir: &str) -> String {
    edited(
        ir,
        COUNT_LENGTHS,
        "ptr %counts, i32 %_0.i4",
        "ptr %counts, i32 %iter.sroa.0.06",
    )
}

/// RV32IM's `count_lengths` (in `ir`) with its store a value no line
/// reads: a loop with a constant trip count and no store, which neither
/// reader folds (it is read as before).
pub fn no_store(ir: &str) -> String {
    edited(
        ir,
        COUNT_LENGTHS,
        "store i16 %_0.i, ptr %1, align 2",
        "%unread = add i16 %_0.i, 0",
    )
}

/// RV32IM's `crc32::update_block` (#545): its first table index, a `zext`
/// whose only use is the index of the table's `getelementptr`, so both
/// readers read it as part of the access.
pub const BLOCK_ZEXT: &str = "%_6.i = zext i8 %_7.narrow.i to i32";

/// The near misses of the `zext` that is part of an access (#545): the
/// committed RV32IM `crc32::update_block` with its first `zext` given a
/// second use, each in one place. A second use in an `icmp` (whose value
/// no line reads), and a second use as the argument of a panic (rustc's
/// `panic_bounds_check` call of the kernels' `refused_load`, its arguments
/// changed) behind a guard on `%0`. Both readers keep that `zext` an
/// instruction, as before #545; the other 7 stay part of their accesses.
pub fn second_uses32() -> Vec<(&'static str, String)> {
    let ir = KERNELS32;
    let call = ir
        .lines()
        .find(|l| l.contains("panic_bounds_check(i32 noundef %_6, i32 noundef 16,"))
        .expect("refused_load's panic")
        .trim()
        .replace(
            "(i32 noundef %_6, i32 noundef 16,",
            "(i32 noundef %_6.i, i32 noundef 256,",
        );
    let lt = format!("{BLOCK_ZEXT}\n  %_6.lt = icmp ult i32 %_6.i, 256");
    let guard = format!(
        "%_10.i = lshr i32 %0, 8\n  %_6.ok = icmp sgt i32 %0, -1\n  \
         br i1 %_6.ok, label %bb1, label %panic\n\npanic:\n  {call}\n  unreachable\n\nbb1:"
    );
    vec![
        (
            "a second use in an `icmp`",
            edited(ir, BLOCK, BLOCK_ZEXT, &lt),
        ),
        (
            "a second use as a panic's argument",
            edited(ir, BLOCK, "%_10.i = lshr i32 %0, 8", &guard),
        ),
    ]
}

/// The near miss of a `sext` index (#545): `crc32::update_block`'s first
/// `zext` a `sext`. Both readers read it as before: an instruction, the
/// index bounded by nothing, so the lifter refuses the access and the
/// checker's bound lemma is refuted.
pub fn sext_index32() -> NearMiss {
    let ir = KERNELS32;
    let sext = BLOCK_ZEXT.replace("zext", "sext");
    nm(
        "a `sext` index",
        BLOCK,
        edited(ir, BLOCK, BLOCK_ZEXT, &sext),
        "that the lifter bounds at 4294967295:",
    )
}

/// The near miss of the host (#545): the kernels' x86-64
/// `crc32::update_block` with its first index widened to `i32`, an RV32IM
/// shape the `getelementptr` reads as `i64`: IR that LLVM rejects, which
/// since #566 both gates' name tables refuse (`%_5.i` is `i32`, used as
/// `i64`).
pub fn host_zext_i32(host: &str) -> String {
    edited(
        host,
        BLOCK,
        "%_5.i = zext i8 %_7.narrow.i to i64",
        "%_5.i = zext i8 %_7.narrow.i to i32",
    )
}

/// The near miss of the bound of a `zext` with another use (#545):
/// RV32IM's `count_lengths` (in `ir`) with its index `%_0.i4 = zext nneg
/// i8 %_10 to i32` (of `and i8 %_11, 15`) given a second use in an `icmp`.
/// It stays an instruction on both readers, bounded below `2^8` on its
/// form alone, so the access into the 16 words of `counts` is refused by
/// the lifter by its bound, and the checker's bound lemma is refuted.
pub fn count_lengths_second_use(ir: &str) -> NearMiss {
    nm(
        "the index of `counts` with a second use",
        COUNT_LENGTHS,
        edited(
            ir,
            COUNT_LENGTHS,
            "%_0.i4 = zext nneg i8 %_10 to i32",
            "%_0.i4 = zext nneg i8 %_10 to i32\n  %_0.i4.lt = icmp ult i32 %_0.i4, 16",
        ),
        "that the lifter bounds at 255:",
    )
}
