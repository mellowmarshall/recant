use super::cpp_expr::expr;
use super::plan::{ProcPlan, StepPlan, TailPlan};
use super::{Kernel, Transfer, read_values};
use recant_mir::ir::{FlagOp, Instr, Proc, UpdateOp, Value};

pub(super) fn signature(id: usize) -> String {
    format!(
        "inline Stop recant_p{id}(::std::uint32_t *w, ::std::uint32_t *g, ::std::uint32_t *m) noexcept"
    )
}

fn live(values: impl IntoIterator<Item = Value>) -> String {
    let terms: Vec<_> = values
        .into_iter()
        .map(|v| format!("f[{}] != 0", v.0))
        .collect();
    if terms.is_empty() {
        String::new()
    } else {
        format!("if ({}) return Stop::SParked;\n", terms.join(" || "))
    }
}

fn transfer(values: &[Transfer], load: bool) -> String {
    let mut out = String::new();
    for &(i, v) in values {
        let v = v.0;
        out += &if load {
            format!("v[{v}] = w[{i}]; f[{v}] = g[{i}];\n")
        } else {
            format!("w[{i}] = v[{v}]; g[{i}] = f[{v}];\n")
        };
    }
    out
}

fn step(s: &StepPlan, k: &Kernel) -> String {
    match s {
        StepPlan::Loads(loads) => transfer(loads, true),
        StepPlan::Stores(stores) => transfer(stores, false),
        StepPlan::HeadFork { cond, true_edge } => {
            let mut out = live(read_values(cond));
            out += "{\n";
            let c = expr(&mut out, cond);
            out + &format!("if (({c} != 0) != (edge == {true_edge})) return Stop::SAssert;\n}}\n")
        }
        StepPlan::Assert {
            cond,
            expect_nonzero,
        } => {
            let mut out = live(read_values(cond));
            out += "{\n";
            let c = expr(&mut out, cond);
            let op = if *expect_nonzero { "==" } else { "!=" };
            out + &format!("if ({c} {op} 0) return Stop::SAssert;\n}}\n")
        }
        StepPlan::Call {
            pre_stores,
            target,
            post_loads,
        } => {
            transfer(pre_stores, false)
                + &format!(
                    "{{ Stop status = recant_p{target}(w, g, m); if (status != Stop::Ok) return status; }}\n"
                )
                + &transfer(post_loads, true)
        }
        StepPlan::Instr(i) => instruction(i, k),
    }
}

fn instruction(i: &Instr, k: &Kernel) -> String {
    match i {
        Instr::Update { op, dst, src, e } => {
            let mut out = live(read_values(e).into_iter().chain([*src]));
            let (d, s) = (dst.0, src.0);
            out += "{\n";
            let rhs = expr(&mut out, e);
            out += &format!("::std::uint32_t a = v[{s}], b = {rhs};\n");
            let operation = match op {
                UpdateOp::Add => "recant_add(a, b)",
                UpdateOp::Sub => "recant_sub(a, b)",
                UpdateOp::Xor => "a ^ b",
                UpdateOp::Rotl => "(a << (b & 31)) | (a >> ((0u - b) & 31))",
                UpdateOp::Rotr => "(a >> (b & 31)) | (a << ((0u - b) & 31))",
            };
            out + &format!("v[{d}] = (::std::uint32_t)({operation}); f[{d}] = 0; }}\n")
        }
        Instr::Swap { dst, src } => {
            let mut out = live([src.0, src.1]);
            out += &format!(
                "v[{}] = v[{}]; v[{}] = v[{}]; f[{}] = 0; f[{}] = 0;\n",
                dst.0.0, src.1.0, dst.1.0, src.0.0, dst.0.0, dst.1.0
            );
            out
        }
        Instr::Call { .. } => unreachable!("calls are lowered via StepPlan::Call"),
        Instr::Mem { op, dst, src, addr } => {
            let mut out = live(read_values(addr).into_iter().chain([*src]));
            out += "{\n";
            let addr = expr(&mut out, addr);
            out += &format!(
                "::std::uint32_t a = {addr}; if (a >= UINT32_C({})) return Stop::SMem;\n",
                k.memory.len()
            );
            let (d, s) = (dst.0, src.0);
            out += &match op {
                recant_mir::ir::MemOp::Exch => format!("v[{d}] = m[a]; m[a] = v[{s}];\n"),
                recant_mir::ir::MemOp::Xor => format!("v[{d}] = v[{s}] ^ m[a];\n"),
            };
            out + &format!("f[{d}] = 0; }}\n")
        }
        Instr::Flag { op, dst, src } => {
            let (d, s) = (dst.0, src.0);
            let (want, set, zero) = match op {
                FlagOp::Park { z } => (0, if *z { 2 } else { 1 }, *z),
                FlagOp::Wake { z } => (if *z { 2 } else { 1 }, 0, *z),
                FlagOp::Burn => (0, 0, false),
                FlagOp::Unburn => return "return Stop::SHorizon;\n".into(),
                FlagOp::InExch
                | FlagOp::InEnd
                | FlagOp::OutCommit
                | FlagOp::UnInExch
                | FlagOp::UnInEnd
                | FlagOp::UnOutCommit => {
                    unreachable!("I/O horizon modules are refused before C codegen")
                }
            };
            let mut out = format!("if (f[{s}] != {want}) return Stop::SParked;\n");
            if zero {
                out += &format!("if (v[{s}] != 0) return Stop::SNull;\n");
            }
            let word = if *op == FlagOp::Burn {
                "0".into()
            } else {
                format!("v[{s}]")
            };
            out + &format!("v[{d}] = {word}; f[{d}] = {set};\n")
        }
    }
}

pub(super) fn procedure(id: usize, p: &Proc, k: &Kernel) -> String {
    let plan = ProcPlan::of(p);
    let n = plan.slots;
    let mut out = format!(
        "{} {{\n::std::array<::std::uint32_t, {n}> v = {{}}, f = {{}};\n::std::size_t pc = {}, edge = 0;\n(void)w; (void)g; (void)m; (void)v; (void)f; (void)edge;\nfor (;;) {{ switch (pc) {{\n",
        signature(id),
        plan.entry
    );
    for (b, block) in plan.blocks.iter().enumerate() {
        out += &format!("case {b}: {{\n");
        for s in &block.steps {
            out += &step(s, k);
        }
        match &block.tail {
            TailPlan::Return => out += "return Stop::Ok;\n",
            TailPlan::Jump { edge, pc } => out += &format!("edge = {edge}; pc = {pc}; break;\n"),
            TailPlan::Fork {
                cond,
                then_edge,
                then_pc,
                else_edge,
                else_pc,
            } => {
                out += &live(read_values(cond));
                let cond = expr(&mut out, cond);
                out += &format!(
                    "if ({cond} != 0) {{ edge = {then_edge}; pc = {then_pc}; }} else {{ edge = {else_edge}; pc = {else_pc}; }}\nbreak;\n"
                );
            }
        }
        out += "}\n";
    }
    out + "default: return Stop::SCheck;\n}}\n}\n"
}
