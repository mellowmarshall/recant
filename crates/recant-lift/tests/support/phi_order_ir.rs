//! Near misses and agreements for the phi-entry, numbered-value order, block
//! terminator, `#dbg_*` placement, and implicit-entry rules (#578, #581), shared by `recant-lift`'s `tests/names.rs`, `recant-smt`'s
//! `tests/certs/names.rs`, and the kept LLVM oracle (`tests/oracle.rs`).

use super::edit::edited;
use super::grammar_ir::NearMiss;
use super::names_ir::{BRANCHES, STEP};

/// `rounding_divide_by_pot`: has numbered parameter `%0` and numbered locals `%1`, `%2`.
pub const POT: &str = "5quant22rounding_divide_by_pot(";

const PHI: &str =
    "%r.sroa.0.0 = phi i32 [ %2, %bb3 ], [ %_0.i11, %bb4 ], [ %_0.i8, %bb8 ], [ %_0.i10, %bb10 ]";
const BB8_BR: &str = "  br label %bb13";
const STEP_XOR: &str = "%0 = xor i32 %shifted.i, -306674912";
const STEP_SELECT: &str = "%_0.sroa.0.0.i = select i1 %_4.i, i32 %0, i32 %shifted.i";
const STEP_RET: &str = "  ret i32 %_0.sroa.0.0.i";

/// Edit `bb8:`'s unconditional jump in `ops_branches`.
fn edit_bb8_br(ir: &str, new_br: &str) -> String {
    let at = ir.find(BRANCHES).expect("ops_branches");
    let bb8 = at + ir[at..].find("bb8:").expect("bb8:");
    let pos = bb8 + ir[bb8..].find(BB8_BR).expect("bb8 br");
    let mut out = String::with_capacity(ir.len() + new_br.len());
    out.push_str(&ir[..pos]);
    out.push_str(new_br);
    out.push_str(&ir[pos + BB8_BR.len()..]);
    out
}

/// Drop the `start:` line inside the function whose `define` line holds `at`.
fn drop_start(ir: &str, at: &str) -> String {
    let start = ir.find(at).expect("target function");
    let pos = start + ir[start..].find("start:\n").expect("start:");
    let mut out = String::with_capacity(ir.len());
    out.push_str(&ir[..pos]);
    out.push_str(&ir[pos + "start:\n".len()..]);
    out
}

/// Empty the body of the function whose `define` line holds `at` (`define ... {\n}`).
fn empty_body(ir: &str, at: &str) -> String {
    let start = ir.find(at).expect("target function");
    let open = start + ir[start..].find("{\n").expect("define open") + 2;
    let close = open + ir[open..].find("\n}\n").expect("define close") + 1;
    format!("{}{}", &ir[..open], &ir[close..])
}

/// Near misses for phi entries and numbered-value order; LLVM rejects each,
/// and both readers' gates refuse each by name.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let nm = |what, at, ir, want| NearMiss { what, at, ir, want };
    let phi_edges = "a block's phi entries are not its edges";
    let phi_conflict = "a block's phi has two entries for one block and other values";
    let phi_order = "a block's phi appears after another instruction";
    let entry_edge = "a block's entry is targeted by a branch";
    let order = "a local name numbered out of order";
    let no_term = "a block ends without a terminator";
    let no_blocks = "a function has no blocks";

    let bb8_two_edges = edit_bb8_br(ir, "  br i1 %_5, label %bb13, label %bb13");

    let step_gap5 = edited(
        &edited(ir, STEP, STEP_XOR, "%5 = xor i32 %shifted.i, -306674912"),
        STEP,
        STEP_SELECT,
        "%_0.sroa.0.0.i = select i1 %_4.i, i32 %5, i32 %shifted.i",
    );

    let pot_swapped_body = edited(
        &edited(
            &edited(
                &edited(
                    ir,
                    POT,
                    "%1 = zext nneg i32 %0 to i64",
                    "%2 = zext nneg i32 %0 to i64",
                ),
                POT,
                "%notmask = shl nsw i64 -1, %1",
                "%notmask = shl nsw i64 -1, %2",
            ),
            POT,
            "%2 = trunc nsw i64 %notmask to i32",
            "%1 = trunc nsw i64 %notmask to i32",
        ),
        POT,
        "%mask = xor i32 %2, -1",
        "%mask = xor i32 %1, -1",
    );

    let pot_param_body_ooo = edited(
        &edited(
            &edited(
                &edited(
                    &edited(ir, POT, "i32 noundef %0)", "i32 noundef %1)"),
                    POT,
                    "icmp ult i32 %0, 32",
                    "icmp ult i32 %1, 32",
                ),
                POT,
                "%1 = zext nneg i32 %0 to i64",
                "%0 = zext nneg i32 %1 to i64",
            ),
            POT,
            "%notmask = shl nsw i64 -1, %1",
            "%notmask = shl nsw i64 -1, %0",
        ),
        POT,
        "%_15 = ashr i32 %x, %0",
        "%_15 = ashr i32 %x, %1",
    );

    let pot_params_ooo = edited(
        &edited(
            &edited(
                &edited(ir, POT, "i32 noundef %x,", "i32 noundef %1,"),
                POT,
                "%remainder = and i32 %x, %mask",
                "%remainder = and i32 %1, %mask",
            ),
            POT,
            "%x.lobit = lshr i32 %x, 31",
            "%x.lobit = lshr i32 %1, 31",
        ),
        POT,
        "%_15 = ashr i32 %x, %0",
        "%_15 = ashr i32 %1, %0",
    );

    vec![
        nm(
            "phi has an entry for a block that is not a predecessor",
            BRANCHES,
            edited(ir, BRANCHES, PHI, &format!("{PHI}, [ 0, %start ]")),
            phi_edges,
        ),
        nm(
            "phi omits one of its block's predecessors",
            BRANCHES,
            edited(
                ir,
                BRANCHES,
                PHI,
                "%r.sroa.0.0 = phi i32 [ %2, %bb3 ], [ %_0.i11, %bb4 ], [ %_0.i8, %bb8 ]",
            ),
            phi_edges,
        ),
        nm(
            "phi names one predecessor twice with the same value on one edge",
            BRANCHES,
            edited(ir, BRANCHES, PHI, &format!("{PHI}, [ %_0.i8, %bb8 ]")),
            phi_edges,
        ),
        nm(
            "phi has two entries with different values for a duplicate edge",
            BRANCHES,
            edited(
                &bb8_two_edges,
                BRANCHES,
                PHI,
                &format!("{PHI}, [ 0, %bb8 ]"),
            ),
            phi_conflict,
        ),
        nm(
            "phi has only one entry for a predecessor with two edges to its block",
            BRANCHES,
            bb8_two_edges,
            phi_edges,
        ),
        nm(
            "phi in the entry block",
            BRANCHES,
            edited(
                ir,
                BRANCHES,
                "start:",
                "start:\n  %p.entry = phi i32 [ %0, %bb1 ]",
            ),
            phi_edges,
        ),
        nm(
            "phi in the entry block targeted by a branch",
            BRANCHES,
            edited(
                &edited(
                    &edit_bb8_br(ir, "  br label %start"),
                    BRANCHES,
                    PHI,
                    "%r.sroa.0.0 = phi i32 [ %2, %bb3 ], [ %_0.i11, %bb4 ], [ %_0.i10, %bb10 ]",
                ),
                BRANCHES,
                "start:",
                "start:\n  %p.entry = phi i32 [ %0, %bb8 ]",
            ),
            phi_edges,
        ),
        nm(
            "phi in an unreachable block with entries",
            BRANCHES,
            edited(
                ir,
                BRANCHES,
                "}",
                "dead:\n  %p.dead = phi i32 [ 0, %start ]\n  ret i32 %p.dead\n}",
            ),
            phi_edges,
        ),
        nm(
            "numbered body locals out of order (%2 before %1)",
            POT,
            pot_swapped_body,
            order,
        ),
        nm(
            "numbered body local below parameter number (%1 param then %0 body)",
            POT,
            pot_param_body_ooo,
            order,
        ),
        nm(
            "numbered parameters out of order (%1 then %0)",
            POT,
            pot_params_ooo,
            order,
        ),
        nm(
            "numbered block label out of order (2: after %5)",
            STEP,
            edited(
                &step_gap5,
                STEP,
                STEP_RET,
                "  br label %2\n2:\n  ret i32 %_0.sroa.0.0.i",
            ),
            order,
        ),
        nm(
            "implicit unnamed entry block consumes %0 before %0 instruction",
            STEP,
            drop_start(ir, STEP),
            order,
        ),
        nm(
            "branch targets the entry block without a phi",
            BRANCHES,
            edited(ir, BRANCHES, "}", "dead:\n  br label %start\n}"),
            entry_edge,
        ),
        nm(
            "phi appears after another instruction",
            BRANCHES,
            edited(
                &edited(ir, BRANCHES, "  %_12 = icmp ugt i32 %c, 100", ""),
                BRANCHES,
                PHI,
                &format!("%_12 = icmp ugt i32 %c, 100\n  {PHI}"),
            ),
            phi_order,
        ),
        nm(
            "reserved u32::MAX slot %4294967295 is refused",
            STEP,
            edited(
                &edited(
                    ir,
                    STEP,
                    STEP_XOR,
                    "%4294967295 = xor i32 %shifted.i, -306674912",
                ),
                STEP,
                STEP_SELECT,
                "%_0.sroa.0.0.i = select i1 %_4.i, i32 %4294967295, i32 %shifted.i",
            ),
            order,
        ),
        nm(
            "block ends without a terminator before the next label (#581)",
            STEP,
            edited(ir, STEP, STEP_RET, "next:\n  ret i32 %_0.sroa.0.0.i"),
            no_term,
        ),
        nm(
            "last block ends without a terminator before closing brace (#581)",
            STEP,
            edited(ir, STEP, STEP_RET, ""),
            no_term,
        ),
        nm(
            "empty block followed immediately by another label (#581)",
            STEP,
            edited(ir, STEP, "start:", "e:\nq:"),
            no_term,
        ),
        nm(
            "empty block at the end of a function (#581)",
            STEP,
            edited(ir, STEP, "}", "e:\n}"),
            no_term,
        ),
        nm(
            "function body with no blocks (#581)",
            STEP,
            empty_body(ir, STEP),
            no_blocks,
        ),
    ]
}

/// Both gates refuse a reference to an implicit unnamed block `%0` (which
/// LLVM accepts, while neither reader targets unnamed blocks), keeping parity.
#[allow(dead_code)]
pub fn implicit_block_ref(ir: &str) -> (&'static str, String, &'static str) {
    let step_gap5 = edited(
        &edited(ir, STEP, STEP_XOR, "%5 = xor i32 %shifted.i, -306674912"),
        STEP,
        STEP_SELECT,
        "%_0.sroa.0.0.i = select i1 %_4.i, i32 %5, i32 %shifted.i",
    );
    (
        STEP,
        edited(
            &drop_start(&step_gap5, STEP),
            STEP,
            STEP_RET,
            "  br label %m\nm:\n  %p = phi i32 [ %_0.sroa.0.0.i, %0 ]\n  ret i32 %p",
        ),
        "a local name with no definition in the function",
    )
}

/// Both readers refuse a non-entry instruction after a terminator (`llvm-as`
/// treats it as a dead unnamed block, while neither reader targets unnamed blocks).
#[allow(dead_code)]
pub fn non_entry_after_terminator(ir: &str) -> (&'static str, String, &'static str) {
    let step_gap5 = edited(
        &edited(ir, STEP, STEP_XOR, "%5 = xor i32 %shifted.i, -306674912"),
        STEP,
        STEP_SELECT,
        "%_0.sroa.0.0.i = select i1 %_4.i, i32 %5, i32 %shifted.i",
    );
    (
        STEP,
        edited(
            &step_gap5,
            STEP,
            STEP_RET,
            "  br label %next\n  ret i32 %_0.sroa.0.0.i\nnext:\n  ret i32 %_0.sroa.0.0.i",
        ),
        "an instruction after a terminator",
    )
}

/// Debug-info near misses (#578, #581): `#dbg_value` after a terminator does not
/// define an implicit label in the name table, and `#dbg_value` before the first
/// label, after the last terminator, or between a terminator and a label is
/// refused at the gate (`ir_dbg` compiled with `-C debuginfo=2`).
pub fn near_misses_dbg(ir_dbg: &str) -> Vec<NearMiss> {
    let at = ir_dbg.find(BRANCHES).expect("ops_branches");
    let dbg_line = ir_dbg[at..]
        .lines()
        .find(|l| l.trim_start().starts_with("#dbg_value("))
        .expect("#dbg_value in ops_branches");
    let dangling = "a debug record has no instruction after it";
    vec![
        NearMiss {
            what: "#dbg_value after a terminator does not define an implicit label",
            at: BRANCHES,
            ir: edited(
                ir_dbg,
                BRANCHES,
                "}",
                &format!("dead:\n  br label %3\n{dbg_line}\n}}"),
            ),
            want: "a local name with no definition in the function",
        },
        NearMiss {
            what: "#dbg_value before the first label (#581)",
            at: BRANCHES,
            ir: edited(ir_dbg, BRANCHES, "start:", &format!("{dbg_line}\nstart:")),
            want: dangling,
        },
        NearMiss {
            what: "two #dbg_value records after the last terminator report the first line (#581)",
            at: BRANCHES,
            ir: edited(
                ir_dbg,
                BRANCHES,
                "}",
                &format!("{dbg_line}\n{dbg_line}\n}}"),
            ),
            want: dangling,
        },
        NearMiss {
            what: "#dbg_value between a terminator and a label (#581)",
            at: BRANCHES,
            ir: edited(ir_dbg, BRANCHES, "bb7:", &format!("{dbg_line}\nbb7:")),
            want: dangling,
        },
    ]
}

/// Positive agreements: IR forms that LLVM accepts and both readers must keep
/// accepting (non-consecutive gaps, monotonic numeric labels, duplicate edge with
/// identical phi values, and implicit entry blocks with and without guarded panics).
pub fn agreements(ir: &str) -> Vec<NearMiss> {
    let ok = |what, at, ir| NearMiss {
        what,
        at,
        ir,
        want: "",
    };
    let step_gap5 = edited(
        &edited(ir, STEP, STEP_XOR, "%5 = xor i32 %shifted.i, -306674912"),
        STEP,
        STEP_SELECT,
        "%_0.sroa.0.0.i = select i1 %_4.i, i32 %5, i32 %shifted.i",
    );
    let step_implicit = drop_start(&step_gap5, STEP);
    let pot_implicit_gap = drop_start(
        &edited(
            &edited(
                &edited(
                    &edited(
                        &edited(
                            &edited(
                                &edited(ir, POT, "i32 noundef %0)", "i32 noundef %2)"),
                                POT,
                                "icmp ult i32 %0, 32",
                                "icmp ult i32 %2, 32",
                            ),
                            POT,
                            "%1 = zext nneg i32 %0 to i64",
                            "%4 = zext nneg i32 %2 to i64",
                        ),
                        POT,
                        "%notmask = shl nsw i64 -1, %1",
                        "%notmask = shl nsw i64 -1, %4",
                    ),
                    POT,
                    "%2 = trunc nsw i64 %notmask to i32",
                    "%5 = trunc nsw i64 %notmask to i32",
                ),
                POT,
                "%mask = xor i32 %2, -1",
                "%mask = xor i32 %5, -1",
            ),
            POT,
            "%_15 = ashr i32 %x, %0",
            "%_15 = ashr i32 %x, %2",
        ),
        POT,
    );
    let step_num_labels = edited(
        &edited(
            &edited(
                &edited(ir, STEP, "start:", "0:"),
                STEP,
                STEP_XOR,
                "%1 = xor i32 %shifted.i, -306674912",
            ),
            STEP,
            STEP_SELECT,
            "%_0.sroa.0.0.i = select i1 %_4.i, i32 %1, i32 %shifted.i",
        ),
        STEP,
        STEP_RET,
        "  br label %5\n5:\n  ret i32 %_0.sroa.0.0.i",
    );
    let bb8_two_edges = edit_bb8_br(ir, "  br i1 %_5, label %bb13, label %bb13");
    let dup_edge_same_val = edited(
        &bb8_two_edges,
        BRANCHES,
        PHI,
        &format!("{PHI}, [ %_0.i8, %bb8 ]"),
    );
    vec![
        ok(
            "gap in numbered body local (%5 after none)",
            STEP,
            step_gap5,
        ),
        ok(
            "numeric labels in monotonic order with gaps (0:, %1, 5:)",
            STEP,
            step_num_labels,
        ),
        ok(
            "duplicate edge with two identical-value phi entries",
            BRANCHES,
            dup_edge_same_val,
        ),
        ok(
            "implicit entry block without a label (#581)",
            STEP,
            step_implicit,
        ),
        ok(
            "implicit entry block with guarded panic and gap parameter (%2 -> slot 3, #581)",
            POT,
            pot_implicit_gap,
        ),
    ]
}

/// Positive debug-info agreements (#581): an implicit entry block starting with
/// `#dbg_value` records is accepted by LLVM and both readers.
pub fn agreements_dbg(ir_dbg: &str) -> Vec<NearMiss> {
    let step_gap5 = edited(
        &edited(
            ir_dbg,
            STEP,
            STEP_XOR,
            "%5 = xor i32 %shifted.i, -306674912",
        ),
        STEP,
        STEP_SELECT,
        "%_0.sroa.0.0.i = select i1 %_4.i, i32 %5, i32 %shifted.i",
    );
    vec![NearMiss {
        what: "implicit entry block starting with #dbg_value records (#581)",
        at: STEP,
        ir: drop_start(&step_gap5, STEP),
        want: "",
    }]
}

/// 1-based line number of the first of two `#dbg_*` lines immediately before `}`
/// in the function whose `define` line holds `at`.
pub fn first_trailing_dbg_line(ir: &str, at: &str) -> usize {
    let lines: Vec<&str> = ir.lines().collect();
    let def = lines
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(at))
        .expect("define");
    let close = def + lines[def..].iter().position(|l| *l == "}").expect("}");
    close + 1 - 2
}
