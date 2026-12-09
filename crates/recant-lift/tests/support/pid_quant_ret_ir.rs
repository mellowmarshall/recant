//! Structural-only real RV32IM LLVM IR helpers and semantic mutants for
//! untouched production `recant_workloads::pid::PidQ15::integrator`,
//! `recant_workloads::pid::PidQ15::reset`, and
//! `recant_workloads::quant::Activation::relu` (#1603).
//!
//! Zero hardcoded compiler-chosen SSA names: every symbol, parameter, load,
//! store, `insertvalue`, and `ret` line is discovered structurally so every
//! test behaves identically across `dbg0`/`dbg2` and `CARGO_INCREMENTAL=0/1`.
//! Shared between `recant-lift/tests/lift/pid_quant_ret.rs` and
//! `recant-smt/tests/certs/pid_quant_ret.rs`.

use crate::key_gen_ir;
use std::path::Path;
use std::process::Command;

fn build_inc_workloads_ir(manifest_dir: &str, tmp_dir: &str, debuginfo: u8) -> String {
    let tag = format!("workloads-pid-quant-ret-inc-dbg{debuginfo}");
    let dbg_flag = format!("debuginfo={debuginfo}");
    let opt_flags: Vec<&str> = recant_lift::llvm::RUSTC_FLAGS
        .iter()
        .copied()
        .filter(|f| !["--edition", "2024"].contains(f))
        .collect();
    let mut keys: Vec<&[u8]> = vec![
        recant_lift::llvm::RUSTC_TARGET.as_bytes(),
        dbg_flag.as_bytes(),
        b"inc=1",
    ];
    for f in &opt_flags {
        keys.push(f.as_bytes());
    }
    let text = crate::ir::cached_build(&tag, &keys, || {
        let dir = Path::new(tmp_dir).join(format!("{tag}-{}", std::process::id()));
        let out = dir.join(format!("{tag}.ll"));
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
        let status = Command::new(cargo)
            .current_dir(Path::new(manifest_dir).join("../.."))
            .env("RUSTC_WRAPPER", "")
            .env("RUSTC_WORKSPACE_WRAPPER", "")
            .env("CARGO_INCREMENTAL", "1")
            .env_remove("CARGO_PROFILE_DEV_DEBUG")
            .args(["rustc", "--locked", "--quiet", "-p", "recant-workloads"])
            .args(["--lib", "--no-default-features", "--target"])
            .arg(recant_lift::llvm::RUSTC_TARGET)
            .arg("--target-dir")
            .arg(dir.join("target"))
            .arg("--")
            .arg(format!("--emit=llvm-ir={}", out.display()))
            .args(&opt_flags)
            .args(["-C", &dbg_flag])
            .status()
            .expect("cargo runs");
        assert!(
            status.success(),
            "cargo rustc --emit=llvm-ir ({tag}) failed"
        );
        let ir = std::fs::read_to_string(&out).expect("read IR");
        let _ = std::fs::remove_dir_all(&dir);
        ir
    });
    let syms = [
        integrator_sym(&text),
        reset_sym(&text),
        pid_new_sym(&text),
        pid_step_sym(&text),
        relu_sym(&text),
        requantize_sym(&text),
        multiplier_sym(&text),
    ];
    let refs: Vec<&str> = syms.iter().map(String::as_str).collect();
    key_gen_ir::slice(&text, &refs)
}

/// Untouched `recant-workloads` compiled with `-C debuginfo=0` and
/// `CARGO_INCREMENTAL=1`, sliced to `PidQ15::{new, step, integrator, reset}`,
/// `Activation::relu`, and `quant::requantize`.
pub fn whole_dbg0(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_inc_workloads_ir(manifest_dir, tmp_dir, 0))
}

/// Untouched `recant-workloads` compiled with `-C debuginfo=2` and
/// `CARGO_INCREMENTAL=1`, sliced to `PidQ15::{new, step, integrator, reset}`,
/// `Activation::relu`, and `quant::requantize`.
pub fn whole_dbg2(manifest_dir: &str, tmp_dir: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| build_inc_workloads_ir(manifest_dir, tmp_dir, 2))
}

fn find_sym(ir: &str, module_pat: &str, suffix: &str) -> String {
    let matches: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once('@').and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains(module_pat) && s.ends_with(suffix))
        .collect();
    assert_eq!(matches.len(), 1, "unique `{suffix}`, found {matches:?}");
    matches[0].to_string()
}

pub fn integrator_sym(ir: &str) -> String {
    find_sym(ir, "3pid", "6PidQ1510integrator")
}

pub fn reset_sym(ir: &str) -> String {
    find_sym(ir, "3pid", "6PidQ155reset")
}

pub fn pid_new_sym(ir: &str) -> String {
    find_sym(ir, "3pid", "6PidQ153new")
}

pub fn pid_step_sym(ir: &str) -> String {
    find_sym(ir, "3pid", "6PidQ154step")
}

pub fn relu_sym(ir: &str) -> String {
    find_sym(ir, "5quant", "10Activation4relu")
}

pub fn requantize_sym(ir: &str) -> String {
    find_sym(ir, "5quant", "10requantize")
}

pub fn multiplier_sym(ir: &str) -> String {
    find_sym(ir, "5quant", "32multiply_by_quantized_multiplier")
}

pub(crate) fn unique<'a>(body: &'a str, what: &str, pred: impl Fn(&str) -> bool) -> &'a str {
    let hits: Vec<&str> = body.lines().filter(|l| pred(l)).collect();
    assert_eq!(hits.len(), 1, "expected 1 `{what}`, found {}", hits.len());
    hits[0]
}

pub(crate) fn edit_line(ir: &str, sym: &str, line: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, line, |l| {
        assert!(l.contains(from), "`{from}` not in `{l}`");
        l.replacen(from, to, 1)
    })
}

pub(crate) fn lhs_name(line: &str) -> String {
    line.trim()
        .split_once(" = ")
        .expect("assignment line")
        .0
        .trim()
        .strip_prefix('%')
        .expect("local lhs")
        .trim_matches('"')
        .to_string()
}

fn single_param_name(def: &str, sym: &str) -> String {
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
        .and_then(|t| t.strip_prefix('%'))
        .expect("param name")
        .trim_matches('"')
        .to_string()
}

pub(crate) fn attr_group(def: &str) -> String {
    def.rsplit(')')
        .next()
        .and_then(|t| t.split_whitespace().find(|w| w.starts_with('#')))
        .expect("attribute group")
        .to_string()
}

pub(crate) fn edit_attr(ir: &str, grp: &str, (from, to): (&str, &str)) -> String {
    let head = format!("attributes {grp} = ");
    let mut hits = 0usize;
    let out: Vec<String> = ir
        .lines()
        .map(|l| {
            if l.starts_with(&head) {
                hits += 1;
                assert!(l.contains(from), "`{from}` not in `{l}`");
                l.replacen(from, to, 1)
            } else {
                l.to_string()
            }
        })
        .collect();
    assert_eq!(hits, 1, "expected 1 `{head}`, found {hits}");
    out.join("\n") + "\n"
}

#[allow(dead_code)]
pub(crate) struct IntegratorParts {
    pub sym: String,
    pub base: String,
    pub def: String,
    pub self_param: String,
    pub load_line: String,
    pub load_ssa: String,
    pub ret_line: String,
}

impl IntegratorParts {
    pub(crate) fn inspect(ir: &str) -> Self {
        let sym = integrator_sym(ir);
        let base = key_gen_ir::slice(ir, &[sym.as_str()]);
        let body = key_gen_ir::body(&base, &sym);
        let def = unique(body, "define", |l| l.starts_with("define ")).to_string();
        let self_param = single_param_name(&def, &sym);
        let load_line = unique(body, "load i64", |l| l.contains(" = load i64,")).to_string();
        let load_ssa = lhs_name(&load_line);
        let ret_line =
            unique(body, "ret i64", |l| l.trim_start().starts_with("ret i64 ")).to_string();
        Self {
            sym,
            base,
            def,
            self_param,
            load_line,
            load_ssa,
            ret_line,
        }
    }
}

#[allow(dead_code)]
pub(crate) struct ResetParts {
    pub sym: String,
    pub base: String,
    pub def: String,
    pub self_param: String,
    pub store64_line: String,
    pub gep_line: String,
    pub gep_ssa: String,
    pub store16_line: String,
    pub ret_line: String,
}

impl ResetParts {
    pub(crate) fn inspect(ir: &str) -> Self {
        let sym = reset_sym(ir);
        let base = key_gen_ir::slice(ir, &[sym.as_str()]);
        let body = key_gen_ir::body(&base, &sym);
        let def = unique(body, "define", |l| l.starts_with("define ")).to_string();
        let self_param = single_param_name(&def, &sym);
        let store64_line = unique(body, "store i64", |l| {
            l.trim_start().starts_with("store i64 ")
        })
        .to_string();
        let gep_line = unique(body, "gep 24", |l| l.contains(" = getelementptr ")).to_string();
        let gep_ssa = lhs_name(&gep_line);
        let store16_line = unique(body, "store i16", |l| {
            l.trim_start().starts_with("store i16 ")
        })
        .to_string();
        let ret_line =
            unique(body, "ret void", |l| l.trim_start().starts_with("ret void")).to_string();
        Self {
            sym,
            base,
            def,
            self_param,
            store64_line,
            gep_line,
            gep_ssa,
            store16_line,
            ret_line,
        }
    }
}

#[allow(dead_code)]
pub(crate) struct ReluParts {
    pub sym: String,
    pub base: String,
    pub def: String,
    pub zp_param: String,
    pub ins0_line: String,
    pub ins0_ssa: String,
    pub ins1_line: String,
    pub ins1_ssa: String,
    pub ret_line: String,
}

impl ReluParts {
    pub(crate) fn inspect(ir: &str) -> Self {
        let sym = relu_sym(ir);
        let base = key_gen_ir::slice(ir, &[sym.as_str()]);
        let body = key_gen_ir::body(&base, &sym);
        let def = unique(body, "define", |l| l.starts_with("define ")).to_string();
        let zp_param = single_param_name(&def, &sym);
        let ins0_line = unique(body, "insertvalue poison", |l| {
            l.contains("insertvalue { i8, i8 } poison,")
        })
        .to_string();
        let ins0_ssa = lhs_name(&ins0_line);
        let ins1_line = unique(body, "insertvalue 127", |l| {
            l.contains("insertvalue { i8, i8 } %") && l.contains(", i8 127, 1")
        })
        .to_string();
        let ins1_ssa = lhs_name(&ins1_line);
        let ret_line = unique(body, "ret { i8, i8 }", |l| {
            l.trim_start().starts_with("ret { i8, i8 } ")
        })
        .to_string();
        Self {
            sym,
            base,
            def,
            zp_param,
            ins0_line,
            ins0_ssa,
            ins1_line,
            ins1_ssa,
            ret_line,
        }
    }
}

/// Rewrite `Activation::relu` into the single-step constant aggregate literal
/// base form `insertvalue { i8, i8 } { i8 poison, i8 127 }, i8 %zp, 0`.
#[allow(dead_code)]
pub fn relu_const_base_ir(ir: &str) -> String {
    let r = ReluParts::inspect(ir);
    let body = key_gen_ir::body(&r.base, &r.sym);
    let mut lines = Vec::new();
    for l in body.lines() {
        if l == r.ins0_line {
            lines.push(format!(
                "  %{} = insertvalue {{ i8, i8 }} {{ i8 poison, i8 127 }}, i8 %{}, 0",
                r.ins0_ssa, r.zp_param
            ));
        } else if l == r.ins1_line {
            continue;
        } else if l == r.ret_line {
            lines.push(format!("  ret {{ i8, i8 }} %{}", r.ins0_ssa));
        } else {
            lines.push(l.to_string());
        }
    }
    let replaced = r.base.replacen(body, &lines.join("\n"), 1);
    key_gen_ir::slice(&replaced, &[r.sym.as_str()])
}

/// Standalone RV32IM computed two-word `i64` return module (`add i64` + `ret i64`)
/// exercising `lift-two64` group lemmas alongside direct `ret i64`.
pub const COMPUTED_RET_I64_SYM: &str = "add_i64_ret";

pub fn computed_ret_i64_ir() -> &'static str {
    concat!(
        "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"\n",
        "target triple = \"riscv32\"\n\n",
        "define dso_local noundef i64 @add_i64_ret(i64 noundef %a, i64 noundef %b) unnamed_addr #0 {\n",
        "start:\n",
        "  %s = add i64 %a, %b\n",
        "  ret i64 %s\n",
        "}\n\n",
        "attributes #0 = { mustprogress nofree norecurse nosync nounwind willreturn memory(none) \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\" }\n",
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum TargetFn {
    Integrator,
    Reset,
    Relu,
}

/// A real-IR semantic mutant that lifts cleanly with the same interface shape.
#[allow(dead_code)]
pub struct Mutant {
    pub what: &'static str,
    pub target: TargetFn,
    pub sym: String,
    pub ir: String,
    /// True when the mutant changes memory word offsets rather than scalar body.
    pub mem_offset: bool,
}

/// 10 real-IR semantic mutants: `integrator` (3), `reset` (4), `relu` (3).
#[allow(dead_code)]
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let i = IntegratorParts::inspect(ir);
    let r = ResetParts::inspect(ir);
    let q = ReluParts::inspect(ir);

    let int_off8 = edit_line(
        &i.base,
        &i.sym,
        &i.load_line,
        (
            &i.load_line,
            &format!(
                "  %m.off = getelementptr inbounds nuw i8, ptr %{}, i32 8\n  %{} = load i64, ptr %m.off, align 8",
                i.self_param, i.load_ssa
            ),
        ),
    );
    let int_plus1 = edit_line(
        &i.base,
        &i.sym,
        &i.ret_line,
        (
            &i.ret_line,
            &format!("  %m.add = add i64 %{}, 1\n  ret i64 %m.add", i.load_ssa),
        ),
    );
    let int_hi = edit_line(
        &i.base,
        &i.sym,
        &i.ret_line,
        (
            &i.ret_line,
            &format!(
                "  %m.hi = add i64 %{}, 4294967296\n  ret i64 %m.hi",
                i.load_ssa
            ),
        ),
    );

    let relu_swap = {
        let s1 = edit_line(&q.base, &q.sym, &q.ins0_line, (", 0", ", 1"));
        edit_line(&s1, &q.sym, &q.ins1_line, (", 1", ", 0"))
    };
    let relu_xor = edit_line(
        &q.base,
        &q.sym,
        &q.ins0_line,
        (
            &q.ins0_line,
            &format!(
                "  %m.zp = xor i8 %{}, 1\n  %{} = insertvalue {{ i8, i8 }} poison, i8 %m.zp, 0",
                q.zp_param, q.ins0_ssa
            ),
        ),
    );

    vec![
        Mutant {
            what: "integrator: load offset shifted 0 -> 8",
            target: TargetFn::Integrator,
            sym: i.sym.clone(),
            ir: int_off8,
            mem_offset: true,
        },
        Mutant {
            what: "integrator: +1 low-word increment",
            target: TargetFn::Integrator,
            sym: i.sym.clone(),
            ir: int_plus1,
            mem_offset: false,
        },
        Mutant {
            what: "integrator: +2^32 high-word increment",
            target: TargetFn::Integrator,
            sym: i.sym,
            ir: int_hi,
            mem_offset: false,
        },
        Mutant {
            what: "reset: store i64 1 (low-word non-zero)",
            target: TargetFn::Reset,
            sym: r.sym.clone(),
            ir: edit_line(
                &r.base,
                &r.sym,
                &r.store64_line,
                ("store i64 0,", "store i64 1,"),
            ),
            mem_offset: false,
        },
        Mutant {
            what: "reset: store i64 2^32 (high-word non-zero)",
            target: TargetFn::Reset,
            sym: r.sym.clone(),
            ir: edit_line(
                &r.base,
                &r.sym,
                &r.store64_line,
                ("store i64 0,", "store i64 4294967296,"),
            ),
            mem_offset: false,
        },
        Mutant {
            what: "reset: store i16 1 (prev_meas tag Some instead of None)",
            target: TargetFn::Reset,
            sym: r.sym.clone(),
            ir: edit_line(
                &r.base,
                &r.sym,
                &r.store16_line,
                ("store i16 0,", "store i16 1,"),
            ),
            mem_offset: false,
        },
        Mutant {
            what: "reset: store i16 offset shifted 24 -> 26 (payload instead of tag)",
            target: TargetFn::Reset,
            sym: r.sym.clone(),
            ir: edit_line(&r.base, &r.sym, &r.gep_line, (", i32 24", ", i32 26")),
            mem_offset: true,
        },
        Mutant {
            what: "relu: max constant 127 -> 126",
            target: TargetFn::Relu,
            sym: q.sym.clone(),
            ir: edit_line(
                &q.base,
                &q.sym,
                &q.ins1_line,
                (", i8 127, 1", ", i8 126, 1"),
            ),
            mem_offset: false,
        },
        Mutant {
            what: "relu: swapped aggregate fields 0 and 1",
            target: TargetFn::Relu,
            sym: q.sym.clone(),
            ir: relu_swap,
            mem_offset: false,
        },
        Mutant {
            what: "relu: xor i8 %zero_point, 1",
            target: TargetFn::Relu,
            sym: q.sym,
            ir: relu_xor,
            mem_offset: false,
        },
    ]
}
