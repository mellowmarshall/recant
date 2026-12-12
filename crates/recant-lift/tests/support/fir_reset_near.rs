use crate::fir_reset_ir::{self, FirInfo, edit_line};
use crate::fir_reset_near_body;
use crate::key_gen_ir;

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

fn drop_meta_kind(line: &str, kind: &str) -> String {
    let pat = format!(", !{kind} !");
    let Some((head, tail)) = line.split_once(&pat) else {
        panic!("line `{line}` missing `{pat}`");
    };
    let rest = tail.trim_start_matches(|c: char| c.is_ascii_digit());
    format!("{head}{rest}")
}

fn default_opts(info: &FirInfo) -> Vec<(String, u32)> {
    vec![(info.rw_spec(), 4)]
}

pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sym = fir_reset_ir::reset_sym(ir);
    let info = fir_reset_ir::inspect(ir, &sym);
    let base_opts = default_opts(&info);
    let body = key_gen_ir::body(ir, &sym);

    let ptr_load = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = load ptr,", info.hist_ptr_ssa))
        })
        .expect("ptr load")
        .to_string();
    let len_load = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = load i32,", info.hist_len_ssa))
        })
        .expect("len load")
        .to_string();
    let shl_line = body
        .lines()
        .find(|l| {
            l.trim_start()
                .starts_with(&format!("%{} = shl ", info.bytes_ssa))
        })
        .expect("shl line")
        .to_string();
    let ms_line = info.memset_line.clone();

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

    push(
        "missing :mut suffix on cleared slice",
        ir.to_string(),
        vec![(info.ro_spec(), 4)],
        "read-only field slice",
    );
    push(
        "malformed mut suffix (:rw)",
        ir.to_string(),
        vec![(
            format!(
                "{}@{}:{}:rw",
                info.self_param, info.hist_ptr_off, info.hist_len_off
            ),
            4,
        )],
        "malformed field-slice option",
    );
    push(
        "zero capacity",
        ir.to_string(),
        vec![(info.rw_spec(), 0)],
        "capacity 0",
    );
    push(
        "capacity * 2 reaches 2^32",
        ir.to_string(),
        vec![(info.rw_spec(), u32::MAX / 2 + 1)],
        "reaches 2^32",
    );
    push(
        "capacity * 2 reaches 2^31 (shl nsw poison)",
        ir.to_string(),
        vec![(info.rw_spec(), 1 << 30)],
        "reaches 2^31",
    );
    push(
        "capacity exceeds clear limit",
        ir.to_string(),
        vec![(info.rw_spec(), 1025)],
        "exceeds clear limit",
    );
    push(
        "overlapping ptr and len offsets",
        ir.to_string(),
        vec![(
            format!(
                "{}@{}:{}:mut",
                info.self_param, info.hist_ptr_off, info.hist_ptr_off
            ),
            4,
        )],
        "overlapping field-slice pointer offset",
    );
    push(
        "misaligned ptr offset",
        ir.to_string(),
        vec![(
            format!(
                "{}@{}:{}:mut",
                info.self_param,
                info.hist_ptr_off - 2,
                info.hist_len_off
            ),
            4,
        )],
        "misaligned or out of range",
    );
    push(
        "out-of-range len offset",
        ir.to_string(),
        vec![(
            format!(
                "{}@{}:{}:mut",
                info.self_param, info.hist_ptr_off, info.struct_bytes
            ),
            4,
        )],
        "misaligned or out of range",
    );
    push(
        "undeclared pointer load (no slice opts)",
        ir.to_string(),
        vec![],
        "undeclared pointer load",
    );
    push(
        "unused taps field-slice declaration",
        ir.to_string(),
        vec![(format!("{}@4:8", info.self_param), 4), (info.rw_spec(), 4)],
        "never loaded",
    );
    push(
        "duplicate field-slice key",
        ir.to_string(),
        vec![(info.rw_spec(), 4), (info.rw_spec(), 4)],
        "duplicate field-slice capacity",
    );

    push(
        "non-readonly %self header",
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
        replace_attr_group(ir, &info.attr_group, "memory(write,", "memory(read,"),
        base_opts.clone(),
        "heap write permission",
    );
    push(
        "memory(argmem: readwrite, ...) forbids heap writes",
        replace_attr_group(
            ir,
            &info.attr_group,
            "memory(write, argmem: readwrite,",
            "memory(argmem: readwrite,",
        ),
        base_opts.clone(),
        "heap write permission",
    );
    push(
        "memory(none) forbids heap writes",
        replace_attr_group(
            ir,
            &info.attr_group,
            "memory(write, argmem: readwrite, inaccessiblemem: none, target_mem: none)",
            "memory(none)",
        ),
        base_opts.clone(),
        "heap write permission",
    );
    push(
        "memory(write, argmem: write, ...) forbids reading %self",
        replace_attr_group(ir, &info.attr_group, "argmem: readwrite", "argmem: write"),
        base_opts.clone(),
        "argmem: read",
    );
    push(
        "memory(write, argmem: none, ...) forbids reading %self",
        replace_attr_group(ir, &info.attr_group, "argmem: readwrite", "argmem: none"),
        base_opts.clone(),
        "argmem: read",
    );
    push(
        "missing !alias.scope on ptr load",
        edit_line(
            ir,
            &sym,
            |l| l == ptr_load,
            |l| drop_meta_kind(l, "alias.scope"),
        ),
        base_opts.clone(),
        "missing `!alias.scope`",
    );
    push(
        "missing !alias.scope on len load",
        edit_line(
            ir,
            &sym,
            |l| l == len_load,
            |l| drop_meta_kind(l, "alias.scope"),
        ),
        base_opts.clone(),
        "missing `!alias.scope`",
    );
    push(
        "mismatched !alias.scope between ptr and len load",
        edit_line(
            ir,
            &sym,
            |l| l == len_load,
            |l| {
                l.replacen(
                    &format!("!alias.scope !{}", info.header_scope_id),
                    &format!("!alias.scope !{}", info.memset_scope_id),
                    1,
                )
            },
        ),
        base_opts.clone(),
        "mismatched `!alias.scope`",
    );
    push(
        "missing !alias.scope on llvm.memset",
        edit_line(
            ir,
            &sym,
            |l| l == ms_line,
            |l| drop_meta_kind(l, "alias.scope"),
        ),
        base_opts.clone(),
        "missing `!alias.scope`",
    );
    push(
        "overlapping !alias.scope between llvm.memset and header loads",
        edit_line(
            ir,
            &sym,
            |l| l == ms_line,
            |l| {
                l.replacen(
                    &format!("!alias.scope !{}", info.memset_scope_id),
                    &format!("!alias.scope !{}", info.header_scope_id),
                    1,
                )
            },
        ),
        base_opts.clone(),
        "overlapping `!alias.scope`",
    );
    push(
        "self-overlapping !noalias on llvm.memset",
        edit_line(
            ir,
            &sym,
            |l| l == ms_line,
            |l| format!("{l}, !noalias !{}", info.memset_scope_id),
        ),
        base_opts.clone(),
        "self-overlapping `!noalias`",
    );
    push(
        "self-overlapping !noalias on ptr load",
        edit_line(
            ir,
            &sym,
            |l| l == ptr_load,
            |l| {
                l.replacen(
                    &format!("!alias.scope !{}", info.header_scope_id),
                    &format!(
                        "!alias.scope !{}, !noalias !{}",
                        info.header_scope_id, info.header_scope_id
                    ),
                    1,
                )
            },
        ),
        base_opts.clone(),
        "missing `!noalias`",
    );
    push(
        "self-overlapping !noalias on len load",
        edit_line(
            ir,
            &sym,
            |l| l == len_load,
            |l| {
                l.replacen(
                    &format!("!alias.scope !{}", info.header_scope_id),
                    &format!(
                        "!alias.scope !{}, !noalias !{}",
                        info.header_scope_id, info.header_scope_id
                    ),
                    1,
                )
            },
        ),
        base_opts.clone(),
        "missing `!noalias`",
    );

    out.extend(fir_reset_near_body::body_near_misses(
        ir, &sym, &info, body, &shl_line, &ms_line, &base_opts,
    ));
    out
}
