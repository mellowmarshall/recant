//! Dual-reader near misses for `PidQ15::integrator`, `PidQ15::reset`, and
//! `Activation::relu` (#1603), refused by name in BOTH `recant-lift` and
//! `recant-smt`.

use crate::key_gen_ir;
use crate::pid_quant_ret_ir::{
    IntegratorParts, ReluParts, ResetParts, attr_group, edit_attr, edit_line, relu_const_base_ir,
};

/// Which reader entry points report the named refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Mode {
    /// Refused directly by `recant_lift::lift` and `recant_smt::llvm_ir::read`.
    Whole,
    /// Whole entry points refuse (`type \`i64\``); `two64::read` and
    /// `llvm_two64::read` report the specific named refusal.
    TwoWord,
}

/// A real-IR near miss refused by both independent readers.
#[allow(dead_code)]
pub struct NearMiss {
    pub what: &'static str,
    pub sym: String,
    pub ir: String,
    pub mode: Mode,
    pub lifter: &'static str,
    pub checker: &'static str,
}

fn whole(what: &'static str, sym: &str, ir: String, why: &'static str) -> NearMiss {
    NearMiss {
        what,
        sym: sym.to_string(),
        ir,
        mode: Mode::Whole,
        lifter: why,
        checker: why,
    }
}

fn whole_split(
    what: &'static str,
    sym: &str,
    ir: String,
    lifter: &'static str,
    checker: &'static str,
) -> NearMiss {
    NearMiss {
        what,
        sym: sym.to_string(),
        ir,
        mode: Mode::Whole,
        lifter,
        checker,
    }
}

fn two(
    what: &'static str,
    sym: &str,
    ir: String,
    lifter: &'static str,
    checker: &'static str,
) -> NearMiss {
    NearMiss {
        what,
        sym: sym.to_string(),
        ir,
        mode: Mode::TwoWord,
        lifter,
        checker,
    }
}

fn integrator_near_misses(ir: &str) -> Vec<NearMiss> {
    let i = IntegratorParts::inspect(ir);
    let grp = attr_group(&i.def);
    let misaligned_load = edit_line(
        &i.base,
        &i.sym,
        &i.load_line,
        (
            &i.load_line,
            &format!(
                "  %nm.p = getelementptr inbounds nuw i8, ptr %{}, i32 4\n  %{} = load i64, ptr %nm.p, align 4",
                i.self_param, i.load_ssa
            ),
        ),
    );
    let oob_load = edit_line(
        &i.base,
        &i.sym,
        &i.load_line,
        (
            &i.load_line,
            &format!(
                "  %nm.p = getelementptr inbounds nuw i8, ptr %{}, i32 32\n  %{} = load i64, ptr %nm.p, align 8",
                i.self_param, i.load_ssa
            ),
        ),
    );
    let ret_mismatch = edit_line(&i.base, &i.sym, &i.def, ("noundef i64 @", "noundef i32 @"));
    let low64_ret_i64 = concat!(
        "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"\n",
        "target triple = \"riscv32\"\n",
        "define dso_local noundef i64 @low64_ret_i64(i8 noundef signext %x) unnamed_addr #0 {\n",
        "start:\n",
        "  %z = zext i8 %x to i64\n",
        "  ret i64 %z\n",
        "}\n",
        "attributes #0 = { mustprogress nofree norecurse nosync nounwind willreturn memory(none) \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+m,+zmmul,+forced-atomics\" }\n",
    )
    .to_string();

    vec![
        whole(
            "integrator: range(i64 0, 100) on i64 return",
            &i.sym,
            edit_line(
                &i.base,
                &i.sym,
                &i.def,
                ("noundef i64 @", "noundef range(i64 0, 100) i64 @"),
            ),
            "a `define` line with `range`",
        ),
        whole(
            "integrator: constant ret i64 0",
            &i.sym,
            edit_line(&i.base, &i.sym, &i.ret_line, (&i.ret_line, "  ret i64 0")),
            "(`ret i64`)",
        ),
        whole(
            "integrator: poison ret i64",
            &i.sym,
            edit_line(
                &i.base,
                &i.sym,
                &i.ret_line,
                (&i.ret_line, "  ret i64 poison"),
            ),
            "(`ret i64`)",
        ),
        whole(
            "integrator: undef ret i64",
            &i.sym,
            edit_line(
                &i.base,
                &i.sym,
                &i.ret_line,
                (&i.ret_line, "  ret i64 undef"),
            ),
            "(`ret i64`)",
        ),
        whole(
            "integrator: define i128 return",
            &i.sym,
            edit_line(&i.base, &i.sym, &i.def, ("noundef i64 @", "noundef i128 @")),
            "a `i128` result",
        ),
        two(
            "integrator: return width mismatch (define i32, ret i64)",
            &i.sym,
            ret_mismatch,
            "the return's width is not the signature's",
            "the return's width is not the signature's",
        ),
        two(
            "integrator: misaligned load i64 at byte 4",
            &i.sym,
            misaligned_load,
            "byte 4 of `%self` (32 bytes)",
            "an `i64` access at byte 4 of `%self` (32 bytes)",
        ),
        two(
            "integrator: OOB load i64 at byte 32",
            &i.sym,
            oob_load,
            "byte 32 of `%self` (32 bytes)",
            "an `i64` access at byte 32 of `%self` (32 bytes)",
        ),
        two(
            "integrator: missing noalias on %self",
            &i.sym,
            edit_line(&i.base, &i.sym, &i.def, ("noalias ", "")),
            "noalias",
            "noalias",
        ),
        two(
            "integrator: writeonly %self with load i64",
            &i.sym,
            edit_line(&i.base, &i.sym, &i.def, ("readonly ", "writeonly ")),
            "a load through `writeonly` pointer parameter `%self`",
            "a load through `writeonly` pointer parameter `%self`",
        ),
        two(
            "integrator: memory(argmem: write) with load i64",
            &i.sym,
            edit_attr(
                &i.base,
                &grp,
                ("memory(argmem: read)", "memory(argmem: write)"),
            ),
            "without `argmem: read`",
            "without `argmem: read`",
        ),
        whole_split(
            "low64 refuses ret i64 (and two64 refuses zext i8 to i64)",
            "low64_ret_i64",
            low64_ret_i64,
            "type `i64`",
            "a 64-bit return word",
        ),
    ]
}

fn reset_near_misses(ir: &str) -> Vec<NearMiss> {
    let r = ResetParts::inspect(ir);
    let grp = attr_group(&r.def);
    let misaligned_st64 = edit_line(
        &r.base,
        &r.sym,
        &r.store64_line,
        (
            &r.store64_line,
            &format!(
                "  %nm.p = getelementptr inbounds nuw i8, ptr %{}, i32 4\n  store i64 0, ptr %nm.p, align 4",
                r.self_param
            ),
        ),
    );
    let dup_st16 = edit_line(
        &r.base,
        &r.sym,
        &r.store16_line,
        (
            &r.store16_line,
            &format!(
                "{}\n  store i16 0, ptr %{}, align 8",
                r.store16_line, r.gep_ssa
            ),
        ),
    );
    let store_branch_loop = edit_line(
        &r.base,
        &r.sym,
        &r.ret_line,
        (&r.ret_line, "  br label %done\ndone:\n  br label %done"),
    );

    vec![
        two(
            "reset: misaligned store i64 at byte 4",
            &r.sym,
            misaligned_st64,
            "byte 4 of `%self` (32 bytes)",
            "an `i64` access at byte 4 of `%self` (32 bytes)",
        ),
        two(
            "reset: OOB store i16 at byte 32",
            &r.sym,
            edit_line(&r.base, &r.sym, &r.gep_line, (", i32 24", ", i32 32")),
            "byte 32 of `%self` (32 bytes)",
            "an `i16` access at byte 32 of `%self` (32 bytes)",
        ),
        two(
            "reset: overlapping store i16 at byte 4 over store i64 at byte 0",
            &r.sym,
            edit_line(&r.base, &r.sym, &r.gep_line, (", i32 24", ", i32 4")),
            "overlapping accesses at byte 4 (`i16`) and byte 0 (`i64`) of `%self`",
            "overlapping accesses at byte 4 (`i16`) and byte 0 (`i64`) of `%self`",
        ),
        two(
            "reset: duplicate store i16 at byte 24",
            &r.sym,
            dup_st16,
            "a word stored twice",
            "a word stored twice",
        ),
        two(
            "reset: readonly %self with stores",
            &r.sym,
            edit_line(&r.base, &r.sym, &r.def, ("writeonly ", "readonly ")),
            "a store through `readonly` pointer parameter `%self`",
            "a store through `readonly` pointer parameter `%self`",
        ),
        two(
            "reset: memory(argmem: read) with stores",
            &r.sym,
            edit_attr(
                &r.base,
                &grp,
                ("memory(argmem: write)", "memory(argmem: read)"),
            ),
            "without `argmem: write`",
            "without `argmem: write`",
        ),
        whole(
            "reset: malformed initializes trailing comma",
            &r.sym,
            edit_line(
                &r.base,
                &r.sym,
                &r.def,
                ("initializes((0, 8), (24, 26))", "initializes((0, 8), )"),
            ),
            "a line of no allowed shape",
        ),
        whole(
            "reset: initializes missing space after comma",
            &r.sym,
            edit_line(
                &r.base,
                &r.sym,
                &r.def,
                (
                    "initializes((0, 8), (24, 26))",
                    "initializes((0, 8),(24, 26))",
                ),
            ),
            "not as LLVM prints its tokens",
        ),
        two(
            "reset: store in non-returning block",
            &r.sym,
            store_branch_loop,
            "a store outside the block that returns",
            "a store into an array in a block that branches",
        ),
    ]
}

fn relu_near_misses(ir: &str) -> Vec<NearMiss> {
    let q = ReluParts::inspect(ir);
    let cb = relu_const_base_ir(ir);
    let cb_body = key_gen_ir::body(&cb, &q.sym);
    let cb_ins = cb_body
        .lines()
        .find(|l| l.contains("insertvalue { i8, i8 } { i8 poison, i8 127 }"))
        .expect("const-base insertvalue")
        .to_string();

    let unset_field1 = {
        let body = key_gen_ir::body(&q.base, &q.sym);
        let lines: Vec<String> = body
            .lines()
            .filter(|l| *l != q.ins1_line)
            .map(|l| {
                if l == q.ret_line {
                    format!("  ret {{ i8, i8 }} %{}", q.ins0_ssa)
                } else {
                    l.to_string()
                }
            })
            .collect();
        let replaced = q.base.replacen(body, &lines.join("\n"), 1);
        key_gen_ir::slice(&replaced, &[q.sym.as_str()])
    };
    let non_ret_block = edit_line(
        &q.base,
        &q.sym,
        &q.ret_line,
        (
            &q.ret_line,
            &format!(
                "  br label %done\ndone:\n  ret {{ i8, i8 }} %{}",
                q.ins1_ssa
            ),
        ),
    );

    vec![
        whole(
            "relu: out-of-range i8 constant 256 in insertvalue",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.ins1_line, ("i8 127", "i8 256")),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole(
            "relu: out-of-range i8 constant -129 in insertvalue",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.ins1_line, ("i8 127", "i8 -129")),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole(
            "relu: out-of-range i8 constant 128 in insertvalue",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.ins1_line, ("i8 127", "i8 128")),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole(
            "relu: insertvalue operand width mismatch (i16 127)",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.ins1_line, ("i8 127", "i16 127")),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole(
            "relu: poison as inserted value",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.ins1_line, ("i8 127", "i8 poison")),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole_split(
            "relu: double-set field 0",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.ins1_line, (", 1", ", 0")),
            "field 0 set twice",
            "field 0 is set twice",
        ),
        whole_split(
            "relu: unset field 1",
            &q.sym,
            unset_field1,
            "field 1 never set",
            "field 1 is never set",
        ),
        whole(
            "relu: heterogeneous aggregate { i8, i16 }",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.def, ("{ i8, i8 }", "{ i8, i16 }")),
            "a `{ i8, i16 }` result",
        ),
        whole(
            "relu: out-of-range insertvalue index 2",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.ins1_line, (", 1", ", 2")),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole(
            "relu: full-constant aggregate base { i8 0, i8 127 } without poison",
            &q.sym,
            edit_line(
                &cb,
                &q.sym,
                &cb_ins,
                ("{ i8 poison, i8 127 }", "{ i8 0, i8 127 }"),
            ),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole_split(
            "relu: constant aggregate base double-set field 1",
            &q.sym,
            edit_line(&cb, &q.sym, &cb_ins, (", 0", ", 1")),
            "field 1 set twice",
            "field 1 is set twice",
        ),
        whole(
            "relu: constant aggregate base out-of-range 128",
            &q.sym,
            edit_line(
                &cb,
                &q.sym,
                &cb_ins,
                ("{ i8 poison, i8 127 }", "{ i8 poison, i8 128 }"),
            ),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole(
            "relu: constant aggregate base field width mismatch",
            &q.sym,
            edit_line(
                &cb,
                &q.sym,
                &cb_ins,
                ("{ i8 poison, i8 127 }", "{ i8 poison, i16 127 }"),
            ),
            "(`insertvalue { i8, i8 }`)",
        ),
        whole_split(
            "relu: insertvalue in non-returning block",
            &q.sym,
            non_ret_block,
            "a result written outside the block that returns",
            "a field of the returned aggregate set in a block that branches",
        ),
        whole(
            "relu: mismatched aggregate type { i16, i16 } on ret",
            &q.sym,
            edit_line(&q.base, &q.sym, &q.ret_line, ("{ i8, i8 }", "{ i16, i16 }")),
            "the return's width is not the signature's",
        ),
    ]
}

/// All 36 dual-reader near misses across `integrator` (12), `reset` (9), `relu` (15).
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let mut out = integrator_near_misses(ir);
    out.extend(reset_near_misses(ir));
    out.extend(relu_near_misses(ir));
    out
}
