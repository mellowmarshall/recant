//! Dual-reader near misses (Part 1: declaration, offset, header `readonly`,
//! `memory(...)` heap writability, and `!alias.scope` / `!noalias` isolation)
//! for real RV32IM `recant_workloads::iir::CascadeQ14::push` IR (#1825).
//!
//! Every near miss MUST be refused by BOTH `recant-lift` and `recant-smt`.

use crate::iir_push_ir::{self, IirInfo, edit_line};
use crate::iir_push_near_guard::guard_near_misses;
use crate::key_gen_ir;

/// One dual-reader near miss on real `CascadeQ14::push` IR.
#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub ir: String,
    pub opts: Vec<(String, u32)>,
    pub lifter: &'static str,
    pub checker: &'static str,
}

fn replace_attr_group(ir: &str, group: &str, old: &str, new: &str) -> String {
    let prefix = format!("attributes {group} = ");
    let line = ir
        .lines()
        .find(|l| l.starts_with(&prefix))
        .unwrap_or_else(|| panic!("missing `{prefix}`"));
    assert!(line.contains(old), "attr line `{line}` missing `{old}`");
    ir.replacen(line, &line.replacen(old, new, 1), 1)
}

pub(crate) fn drop_meta_kind(line: &str, kind: &str) -> String {
    let pat = format!(", !{kind} !");
    let Some((head, tail)) = line.split_once(&pat) else {
        panic!("line `{line}` missing `{pat}`");
    };
    let rest = tail.trim_start_matches(|c: char| c.is_ascii_digit());
    format!("{head}{rest}")
}

fn default_opts(info: &IirInfo) -> Vec<(String, u32)> {
    vec![(info.ro_spec(), 4), (info.rw_spec(), 4)]
}

/// Comprehensive dual-reader near-miss suite on real `CascadeQ14::push` IR.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = iir_push_ir::push_sym(ir);
    let info = iir_push_ir::inspect(ir, &sym);
    let base_opts = default_opts(&info);
    let body = key_gen_ir::body(ir, &sym);

    let first_store = body
        .lines()
        .find(|l| l.trim_start().starts_with("store i16 "))
        .expect("first store")
        .to_string();
    let sec_ptr_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = load ptr,", info.sec_ptr_ssa))
        })
        .expect("sec ptr load")
        .to_string();
    let sec_len_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = load i32,", info.sec_len_ssa))
        })
        .expect("sec len load")
        .to_string();
    let st_ptr_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = load ptr,", info.st_ptr_ssa))
        })
        .expect("st ptr load")
        .to_string();
    let st_len_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = load i32,", info.st_len_ssa))
        })
        .expect("st len load")
        .to_string();

    let mut out = Vec::new();
    let mut push = |what, edited: String, opts: Vec<(String, u32)>, msg: &'static str| {
        out.push(NearMiss {
            what,
            ir: edited,
            opts,
            lifter: msg,
            checker: msg,
        });
    };

    // --- 1. Declaration & offset boundaries ---
    push(
        "overlapping second decl offsets (shared ptr_off)",
        ir.to_string(),
        vec![
            (info.ro_spec(), 4),
            (
                format!(
                    "{}@{}:{}:mut",
                    info.self_param, info.sec_ptr_off, info.st_len_off
                ),
                4,
            ),
        ],
        "overlapping offsets",
    );
    push(
        "overlapping second decl offsets (p2 == l1)",
        ir.to_string(),
        vec![
            (info.ro_spec(), 4),
            (
                format!(
                    "{}@{}:{}:mut",
                    info.self_param, info.sec_len_off, info.st_len_off
                ),
                4,
            ),
        ],
        "overlapping offsets",
    );
    push(
        "malformed mut suffix (:rw)",
        ir.to_string(),
        vec![
            (info.ro_spec(), 4),
            (
                format!(
                    "{}@{}:{}:rw",
                    info.self_param, info.st_ptr_off, info.st_len_off
                ),
                4,
            ),
        ],
        "malformed field-slice option",
    );
    push(
        "duplicate field-slice key",
        ir.to_string(),
        vec![(info.ro_spec(), 4), (info.ro_spec(), 4)],
        "duplicate field-slice capacity",
    );
    push(
        "zero capacity on RO slice",
        ir.to_string(),
        vec![(info.ro_spec(), 0), (info.rw_spec(), 4)],
        "capacity 0",
    );
    push(
        "zero capacity on RW slice",
        ir.to_string(),
        vec![(info.ro_spec(), 4), (info.rw_spec(), 0)],
        "capacity 0",
    );
    push(
        "capacity * 10 bytes overflow",
        ir.to_string(),
        vec![(info.ro_spec(), u32::MAX / 10 + 1), (info.rw_spec(), 4)],
        "reaches 2^32",
    );
    push(
        "capacity * 8 bytes overflow",
        ir.to_string(),
        vec![(info.ro_spec(), 4), (info.rw_spec(), u32::MAX / 8 + 1)],
        "reaches 2^32",
    );
    push(
        "omitting :mut on written state slice",
        ir.to_string(),
        vec![
            (info.ro_spec(), 4),
            (
                format!(
                    "{}@{}:{}",
                    info.self_param, info.st_ptr_off, info.st_len_off
                ),
                4,
            ),
        ],
        "read-only field slice",
    );
    push(
        "marking read-only sections slice :mut (no stores)",
        ir.to_string(),
        vec![
            (
                format!(
                    "{}@{}:{}:mut",
                    info.self_param, info.sec_ptr_off, info.sec_len_off
                ),
                4,
            ),
            (info.rw_spec(), 4),
        ],
        "mutable field slice",
    );

    // --- 2. Header readonly, memory(...), and !alias.scope / !noalias isolation ---
    push(
        "non-readonly %self struct header",
        edit_line(
            ir,
            &sym,
            |l| l.starts_with("define "),
            |l| l.replacen(" readonly ", " ", 1),
        ),
        base_opts.clone(),
        "not `readonly`",
    );
    push(
        "memory(read, ...) forbids heap writes",
        replace_attr_group(ir, &info.attr_group, "memory(readwrite,", "memory(read,"),
        base_opts.clone(),
        "heap write permission",
    );
    push(
        "memory(argmem: readwrite, ...) forbids heap writes",
        replace_attr_group(
            ir,
            &info.attr_group,
            "memory(readwrite,",
            "memory(argmem: readwrite,",
        ),
        base_opts.clone(),
        "heap write permission",
    );
    push(
        "missing !alias.scope on sections ptr load",
        edit_line(
            ir,
            &sym,
            |l| l == sec_ptr_line,
            |l| drop_meta_kind(l, "alias.scope"),
        ),
        base_opts.clone(),
        "missing `!alias.scope`",
    );
    push(
        "missing !alias.scope on sections len load",
        edit_line(
            ir,
            &sym,
            |l| l == sec_len_line,
            |l| drop_meta_kind(l, "alias.scope"),
        ),
        base_opts.clone(),
        "missing `!alias.scope`",
    );
    push(
        "missing !alias.scope on state ptr load",
        edit_line(
            ir,
            &sym,
            |l| l == st_ptr_line,
            |l| drop_meta_kind(l, "alias.scope"),
        ),
        base_opts.clone(),
        "missing `!alias.scope`",
    );
    push(
        "missing !noalias on state ptr load",
        edit_line(
            ir,
            &sym,
            |l| l == st_ptr_line,
            |l| drop_meta_kind(l, "noalias"),
        ),
        base_opts.clone(),
        "missing `!noalias`",
    );
    push(
        "missing !noalias on state len load",
        edit_line(
            ir,
            &sym,
            |l| l == st_len_line,
            |l| drop_meta_kind(l, "noalias"),
        ),
        base_opts.clone(),
        "missing `!noalias`",
    );
    push(
        "overlapping !alias.scope between sections and state",
        edit_line(
            ir,
            &sym,
            |l| l == st_ptr_line,
            |l| {
                l.replacen(
                    &format!("!alias.scope !{}", info.st_scope_id),
                    &format!("!alias.scope !{}", info.sec_scope_id),
                    1,
                )
            },
        ),
        base_opts.clone(),
        "mismatched `!alias.scope`",
    );
    push(
        "identical !alias.scope on both slices (ptr+len)",
        ir.replace(
            &format!("!alias.scope !{}", info.st_scope_id),
            &format!("!alias.scope !{}", info.sec_scope_id),
        ),
        base_opts.clone(),
        "overlapping `!alias.scope`",
    );
    push(
        "self-overlapping !noalias == !alias.scope on state",
        edit_line(
            ir,
            &sym,
            |l| l == st_ptr_line,
            |l| {
                l.replacen(
                    &format!("!noalias !{}", info.st_noalias_id),
                    &format!("!noalias !{}", info.st_scope_id),
                    1,
                )
            },
        ),
        base_opts.clone(),
        "missing `!noalias`",
    );
    push(
        "missing !alias.scope on state store",
        edit_line(
            ir,
            &sym,
            |l| l == first_store,
            |l| drop_meta_kind(l, "alias.scope"),
        ),
        base_opts.clone(),
        "missing `!alias.scope`",
    );
    out.push(NearMiss {
        what: "store !alias.scope overlaps RO sections scope",
        ir: edit_line(
            ir,
            &sym,
            |l| l == first_store,
            |l| {
                l.replacen(
                    &format!("!alias.scope !{}", info.store_scope_id),
                    &format!("!alias.scope !{}", info.sec_scope_id),
                    1,
                )
            },
        ),
        opts: base_opts.clone(),
        lifter: "overlapping `!alias.scope` on store",
        checker: "overlapping another declared field slice",
    });

    out.extend(guard_near_misses(ir, &sym, &info, &base_opts));
    out
}
