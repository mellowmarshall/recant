//! Real RV32IM LLVM IR of untouched production
//! `recant_workloads::qgemm::Lcg::{next_u32, next_i16, next_i8}` (#1368),
//! 24 real-IR near misses (covering `memory(...)` `argmem` read/write
//! consistency, `readonly`/`writeonly`, `noalias`, `dereferenceable`,
//! alignment, aliasing loads/stores, `!alias.scope`, `!noundef`, attachment
//! order, `trunc nuw`, SSA return width, out-of-range literals, and mixed
//! widths), and 6 semantic IR mutants. Every lookup is structural (zero
//! hardcoded compiler-chosen SSA names) so every test behaves identically
//! under `CARGO_INCREMENTAL=0` and `1`. Shared between
//! `recant-lift/tests/lift/qgemm_lcg.rs` and
//! `recant-smt/tests/certs/qgemm_lcg.rs`.

use crate::key_gen_ir;

/// The three `Lcg` methods covered by #1368.
pub const METHODS: [&str; 3] = ["next_u32", "next_i16", "next_i8"];

/// The whole `recant-workloads` library compiled with `-C debuginfo=2`,
/// sliced to `qgemm::Lcg::{next_u32, next_i16, next_i8}`.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let text = key_gen_ir::ir_dbg2(manifest_dir, tmp_dir);
        let syms: Vec<String> = METHODS.iter().map(|m| lcg_method(text, m)).collect();
        let refs: Vec<&str> = syms.iter().map(String::as_str).collect();
        key_gen_ir::slice(text, &refs)
    })
}

/// Unique symbol of `qgemm::Lcg::<method>` in `ir`.
pub fn lcg_method(ir: &str, method: &str) -> String {
    let tail = format!("3Lcg{}{method}", method.len());
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("5qgemm") && s.ends_with(&tail))
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected unique `qgemm::Lcg::{method}`, found {matches:?}"
    );
    matches[0].to_string()
}

fn fn_body<'a>(ir: &'a str, sym: &str) -> &'a str {
    let head = format!("@{sym}(");
    let mut at = 0;
    for line in ir.split_inclusive('\n') {
        if line.starts_with("define ") && line.contains(&head) {
            let end = at + ir[at..].find("\n}\n").expect("function end") + 2;
            return &ir[at..end];
        }
        at += line.len();
    }
    panic!("no function `{sym}`")
}

fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let ls: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(ls.len(), 1, "one `{what}` line, found {}", ls.len());
    ls[0]
}

fn lhs_name(line: &str) -> &str {
    line.trim()
        .split_once(" = ")
        .expect("assignment line")
        .0
        .trim()
}

fn param_name(def: &str, sym: &str) -> String {
    let inner = def
        .split_once(&format!("@{sym}("))
        .expect("define head")
        .1
        .rsplit_once(')')
        .expect("define close")
        .0;
    inner
        .split_whitespace()
        .last()
        .expect("param name")
        .to_string()
}

fn attr_group(def: &str) -> String {
    def.rsplit(')')
        .next()
        .and_then(|t| t.split_whitespace().find(|w| w.starts_with('#')))
        .expect("attribute group")
        .to_string()
}

fn meta_ref<'a>(line: &'a str, kind: &str) -> &'a str {
    let pat = format!(", !{kind} !");
    let rest = line.split_once(&pat).expect("metadata attachment").1;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    assert!(digits > 0, "metadata id after `{pat}` in `{line}`");
    &rest[..digits]
}

fn edit(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

fn edit_prefix(ir: &str, head: &str, (from, to): (&str, &str)) -> String {
    let mut hits = 0usize;
    let out: Vec<String> = ir
        .lines()
        .map(|l| {
            if l.starts_with(head) {
                hits += 1;
                assert!(l.contains(from), "`{from}` in `{l}`");
                l.replacen(from, to, 1)
            } else {
                l.to_string()
            }
        })
        .collect();
    assert_eq!(hits, 1, "one `{head}` line, got {hits}");
    out.join("\n") + "\n"
}

fn edit_attr(ir: &str, grp: &str, change: (&str, &str)) -> String {
    edit_prefix(ir, &format!("attributes {grp} = "), change)
}

fn edit_meta(ir: &str, id: &str, change: (&str, &str)) -> String {
    edit_prefix(ir, &format!("!{id} = "), change)
}

/// A real-IR near miss refused by both lifter and checker.
#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub method: &'static str,
    pub ir: String,
    pub lifter: &'static str,
    pub checker: &'static str,
}

/// 24 real-IR near misses built from untouched production
/// `qgemm::Lcg::{next_u32, next_i16, next_i8}`.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let sym32 = lcg_method(ir, "next_u32");
    let sym16 = lcg_method(ir, "next_i16");
    let sym8 = lcg_method(ir, "next_i8");
    let s32 = key_gen_ir::slice(ir, &[sym32.as_str()]);
    let s16 = key_gen_ir::slice(ir, &[sym16.as_str()]);
    let s8 = key_gen_ir::slice(ir, &[sym8.as_str()]);

    let b32 = fn_body(&s32, &sym32);
    let def32 = unique(b32, "next_u32 define", |l| l.starts_with("define "));
    let self32 = param_name(def32, &sym32);
    let grp32 = attr_group(def32);
    let load32 = unique(b32, "next_u32 load", |l| l.contains(" = load i32, ptr "));
    let mul32 = unique(b32, "next_u32 mul", |l| l.contains(" = mul i32 "));
    let store32 = unique(b32, "next_u32 store", |l| {
        l.trim_start().starts_with("store i32 ")
    });
    let ret32 = unique(b32, "next_u32 ret", |l| l.trim_start().starts_with("ret "));

    let b16 = fn_body(&s16, &sym16);
    let load16 = unique(b16, "next_i16 load", |l| l.contains(" = load i32, ptr "));
    let mul16 = unique(b16, "next_i16 mul", |l| l.contains(" = mul i32 "));
    let store16 = unique(b16, "next_i16 store", |l| {
        l.trim_start().starts_with("store i32 ")
    });
    let trunc16 = unique(b16, "next_i16 trunc", |l| l.contains(" = trunc "));
    let trunc16_v = lhs_name(trunc16);
    let scope_list_id = meta_ref(load16, "alias.scope");
    let noundef_id = meta_ref(load16, "noundef");
    let scope_list_line = s16
        .lines()
        .find(|l| l.starts_with(&format!("!{scope_list_id} = ")))
        .expect("scope list metadata");
    let scope_node_id = scope_list_line
        .split_once("!{!")
        .expect("scope node ref")
        .1
        .trim_end_matches('}');

    let b8 = fn_body(&s8, &sym8);
    let lshr8 = unique(b8, "next_i8 lshr", |l| l.contains(" = lshr i32 "));
    let lshr8_v = lhs_name(lshr8);
    let trunc8 = unique(b8, "next_i8 trunc", |l| l.contains(" = trunc "));
    let ret8 = unique(b8, "next_i8 ret", |l| l.trim_start().starts_with("ret i8 "));

    let nm = |what, method, ir, msg| NearMiss {
        what,
        method,
        ir,
        lifter: msg,
        checker: msg,
    };
    let mem_attr = |what, to, msg| {
        nm(
            what,
            "next_u32",
            edit_attr(&s32, &grp32, ("memory(argmem: readwrite)", to)),
            msg,
        )
    };
    vec![
        // 1-6: Function-level `memory(...)` vs pointer-parameter loads/stores.
        mem_attr(
            "memory(argmem: read) forbids store to %self",
            "memory(argmem: read)",
            "under `memory` without `argmem: write`",
        ),
        mem_attr(
            "memory(argmem: write) forbids load from %self",
            "memory(argmem: write)",
            "under `memory` without `argmem: read`",
        ),
        mem_attr(
            "memory(none) forbids load/store on %self",
            "memory(none)",
            "under `memory` without `argmem: read`",
        ),
        mem_attr(
            "memory(write, argmem: read) override forbids store",
            "memory(write, argmem: read)",
            "under `memory` without `argmem: write`",
        ),
        mem_attr(
            "memory(read, argmem: write) override forbids load",
            "memory(read, argmem: write)",
            "under `memory` without `argmem: read`",
        ),
        mem_attr(
            "memory(inaccessiblemem: readwrite) leaves argmem none",
            "memory(inaccessiblemem: readwrite)",
            "under `memory` without `argmem: read`",
        ),
        // 7-12: Pointer parameter promises & provenance attributes.
        nm(
            "readonly %self forbids store",
            "next_u32",
            edit(
                &s32,
                &sym32,
                def32,
                ("noundef align 4", "noundef readonly align 4"),
            ),
            "store through `readonly` pointer parameter",
        ),
        nm(
            "writeonly %self forbids load",
            "next_u32",
            edit(
                &s32,
                &sym32,
                def32,
                ("noundef align 4", "noundef writeonly align 4"),
            ),
            "load through `writeonly` pointer parameter",
        ),
        nm(
            "missing noalias on %self",
            "next_u32",
            edit(&s32, &sym32, def32, ("ptr noalias ", "ptr ")),
            "noalias",
        ),
        nm(
            "missing dereferenceable on %self",
            "next_u32",
            edit(
                &s32,
                &sym32,
                def32,
                (
                    &format!(" dereferenceable(4) {self32}"),
                    &format!(" {self32}"),
                ),
            ),
            "dereferenceable",
        ),
        nm(
            "undersized dereferenceable(2) for i32 RMW",
            "next_u32",
            edit(
                &s32,
                &sym32,
                def32,
                ("dereferenceable(4)", "dereferenceable(2)"),
            ),
            "at byte 0 of",
        ),
        nm(
            "nullable dereferenceable_or_null(4) on %self",
            "next_u32",
            edit(
                &s32,
                &sym32,
                def32,
                ("dereferenceable(4)", "dereferenceable_or_null(4)"),
            ),
            "no allowed shape",
        ),
        // 13-16: Aliasing / ordering / alignment on `%self`.
        nm(
            "duplicate load of %self",
            "next_u32",
            edit(
                &s32,
                &sym32,
                load32,
                (
                    load32,
                    &format!("{load32}\n  %dup.nm = load i32, ptr {self32}, align 4"),
                ),
            ),
            "a word loaded twice",
        ),
        nm(
            "load of %self after its store",
            "next_u32",
            edit(
                &s32,
                &sym32,
                ret32,
                (
                    ret32,
                    &format!("  %after.nm = load i32, ptr {self32}, align 4\n{ret32}"),
                ),
            ),
            "a load of a word after its store",
        ),
        nm(
            "duplicate store to %self",
            "next_u32",
            edit(
                &s32,
                &sym32,
                store32,
                (store32, &format!("{store32}\n{store32}")),
            ),
            "a word stored twice",
        ),
        nm(
            "non-power-of-two align 3 on store",
            "next_u32",
            edit(&s32, &sym32, store32, ("align 4", "align 3")),
            "no allowed shape",
        ),
        // 17-20: `!alias.scope` and `!noundef` metadata gating.
        nm(
            "!alias.scope attached to mul instruction",
            "next_i16",
            edit(
                &s16,
                &sym16,
                mul16,
                (mul16, &format!("{mul16}, !alias.scope !{scope_list_id}")),
            ),
            "invalid",
        ),
        nm(
            "!alias.scope node missing distinct keyword",
            "next_i16",
            edit_meta(&s16, scope_node_id, ("distinct !{", "!{")),
            "invalid",
        ),
        nm(
            "!noundef metadata attached to store instruction",
            "next_i16",
            edit(
                &s16,
                &sym16,
                store16,
                (store16, &format!("{store16}, !noundef !{noundef_id}")),
            ),
            "invalid",
        ),
        nm(
            "reversed !noundef / !alias.scope attachment order",
            "next_i16",
            edit(
                &s16,
                &sym16,
                load16,
                (
                    &format!(", !alias.scope !{scope_list_id}, !noundef !{noundef_id}"),
                    &format!(", !noundef !{noundef_id}, !alias.scope !{scope_list_id}"),
                ),
            ),
            "disallowed metadata attachment",
        ),
        // 21-24: Casts, SSA width, literal range, and mixed-width store.
        nm(
            "non-narrowing trunc i32 to i32",
            "next_i8",
            edit(&s8, &sym8, trunc8, ("to i8", "to i32")),
            "no allowed shape",
        ),
        nm(
            "ret i8 with i32 SSA value directly",
            "next_i8",
            edit(&s8, &sym8, ret8, (ret8, &format!("  ret i8 {lshr8_v}"))),
            "used as `i8`",
        ),
        nm(
            "out-of-range i32 literal 4294967296 in mul",
            "next_u32",
            edit(&s32, &sym32, mul32, ("1664525", "4294967296")),
            "no allowed shape",
        ),
        nm(
            "overlapping i16 store after i32 load of %self",
            "next_i16",
            edit(
                &s16,
                &sym16,
                ret16_anchor(b16),
                (
                    ret16_anchor(b16),
                    &format!(
                        "  store i16 {trunc16_v}, ptr {}, align 2\n{}",
                        param_name(
                            unique(b16, "next_i16 define", |l| l.starts_with("define ")),
                            &sym16
                        ),
                        ret16_anchor(b16)
                    ),
                ),
            ),
            "overlapping accesses",
        ),
    ]
}

fn ret16_anchor(b16: &str) -> &str {
    unique(b16, "next_i16 ret", |l| {
        l.trim_start().starts_with("ret i16 ")
    })
}

/// A real-IR semantic mutant that lifts cleanly with the original's shape,
/// disagrees with native `Lcg`, fails `lift-struct`, and refutes on Z3.
pub struct Mutant {
    pub what: &'static str,
    pub method: &'static str,
    pub ir: String,
}

/// 6 real-IR semantic mutants across `next_u32`, `next_i16`, and `next_i8`.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let sym32 = lcg_method(ir, "next_u32");
    let sym16 = lcg_method(ir, "next_i16");
    let sym8 = lcg_method(ir, "next_i8");
    let s32 = key_gen_ir::slice(ir, &[sym32.as_str()]);
    let s16 = key_gen_ir::slice(ir, &[sym16.as_str()]);
    let s8 = key_gen_ir::slice(ir, &[sym8.as_str()]);

    let b32 = fn_body(&s32, &sym32);
    let load32 = unique(b32, "next_u32 load", |l| l.contains(" = load i32, ptr "));
    let load32_v = lhs_name(load32);
    let mul32 = unique(b32, "next_u32 mul", |l| l.contains(" = mul i32 "));
    let add32 = unique(b32, "next_u32 add", |l| l.contains(" = add i32 "));
    let add32_v = lhs_name(add32);
    let store32 = unique(b32, "next_u32 store", |l| {
        l.trim_start().starts_with("store i32 ")
    });

    let b16 = fn_body(&s16, &sym16);
    let lshr16 = unique(b16, "next_i16 lshr", |l| l.contains(" = lshr i32 "));
    let trunc16 = unique(b16, "next_i16 trunc", |l| l.contains(" = trunc "));
    let shift15_ir = {
        let m1 = edit(&s16, &sym16, lshr16, (", 16", ", 15"));
        edit(&m1, &sym16, trunc16, ("trunc nuw ", "trunc "))
    };

    let b8 = fn_body(&s8, &sym8);
    let mul8 = unique(b8, "next_i8 mul", |l| l.contains(" = mul i32 "));
    let lshr8 = unique(b8, "next_i8 lshr", |l| l.contains(" = lshr i32 "));
    let trunc8 = unique(b8, "next_i8 trunc", |l| l.contains(" = trunc "));
    let shift23_ir = {
        let m1 = edit(&s8, &sym8, lshr8, (", 24", ", 23"));
        edit(&m1, &sym8, trunc8, ("trunc nuw ", "trunc "))
    };

    vec![
        Mutant {
            what: "next_u32_mul_even_1664524",
            method: "next_u32",
            ir: edit(&s32, &sym32, mul32, ("1664525", "1664524")),
        },
        Mutant {
            what: "next_u32_add_const_1013904224",
            method: "next_u32",
            ir: edit(&s32, &sym32, add32, ("1013904223", "1013904224")),
        },
        Mutant {
            what: "next_u32_store_unupdated_self",
            method: "next_u32",
            ir: edit(
                &s32,
                &sym32,
                store32,
                (
                    &format!("store i32 {add32_v},"),
                    &format!("store i32 {load32_v},"),
                ),
            ),
        },
        Mutant {
            what: "next_i16_lshr_15",
            method: "next_i16",
            ir: shift15_ir,
        },
        Mutant {
            what: "next_i8_lshr_23",
            method: "next_i8",
            ir: shift23_ir,
        },
        Mutant {
            what: "next_i8_mul_odd_1664527",
            method: "next_i8",
            ir: edit(&s8, &sym8, mul8, ("1664525", "1664527")),
        },
    ]
}
