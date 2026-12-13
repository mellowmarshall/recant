use super::plan::{ProcPlan, StepPlan, TailPlan};
use super::python_expr::expr;
use super::{Kernel, Transfer, read_values};
use recant_mir::ir::{FlagOp, Instr, Proc, UpdateOp, Value};

fn live(values: impl IntoIterator<Item = Value>) -> String {
    let terms: Vec<_> = values
        .into_iter()
        .map(|v| format!("f[{}] != 0", v.0))
        .collect();
    if terms.is_empty() {
        String::new()
    } else {
        format!("if {}: return 4\n", terms.join(" or "))
    }
}

fn transfer(values: &[Transfer], load: bool) -> String {
    let mut out = String::new();
    for &(i, v) in values {
        let v = v.0;
        out += &if load {
            format!("v[{v}] = w[{i}]\nf[{v}] = g[{i}]\n")
        } else {
            format!("w[{i}] = v[{v}]\ng[{i}] = f[{v}]\n")
        };
    }
    out
}

fn step(s: &StepPlan, k: &Kernel) -> String {
    match s {
        StepPlan::Loads(loads) => transfer(loads, true),
        StepPlan::Stores(stores) => transfer(stores, false),
        StepPlan::HeadFork { cond, true_edge } => {
            live(read_values(cond))
                + &format!(
                    "if ({} != 0) != (edge == {true_edge}): return 1\n",
                    expr(cond)
                )
        }
        StepPlan::Assert {
            cond,
            expect_nonzero,
        } => {
            let op = if *expect_nonzero { "==" } else { "!=" };
            live(read_values(cond)) + &format!("if {} {op} 0: return 1\n", expr(cond))
        }
        StepPlan::Call {
            pre_stores,
            target,
            post_loads,
        } => {
            transfer(pre_stores, false)
                + &format!(
                    "rc = {}(w, g, m)\nif rc != 0: return rc\n",
                    k.function(*target)
                )
                + &transfer(post_loads, true)
        }
        StepPlan::Instr(i) => instruction(i),
    }
}

fn instruction(i: &Instr) -> String {
    match i {
        Instr::Update { op, dst, src, e } => {
            let out = live(read_values(e).into_iter().chain([*src]));
            let (d, s, e) = (dst.0, src.0, expr(e));
            let value = match op {
                UpdateOp::Add => format!("(v[{s}] + {e}) & 0xFFFFFFFF"),
                UpdateOp::Sub => format!("(v[{s}] - {e}) & 0xFFFFFFFF"),
                UpdateOp::Xor => format!("(v[{s}] ^ {e}) & 0xFFFFFFFF"),
                UpdateOp::Rotl => format!("_recant_rotate(v[{s}], {e}, True)"),
                UpdateOp::Rotr => format!("_recant_rotate(v[{s}], {e}, False)"),
            };
            out + &format!("v[{d}] = {value}\nf[{d}] = 0\n")
        }
        Instr::Swap { dst, src } => {
            live([src.0, src.1])
                + &format!(
                    "v[{}], v[{}] = v[{}], v[{}]\nf[{}] = 0\nf[{}] = 0\n",
                    dst.0.0, dst.1.0, src.1.0, src.0.0, dst.0.0, dst.1.0
                )
        }
        Instr::Call { .. } => unreachable!("calls are lowered via StepPlan::Call"),
        Instr::Mem { op, dst, src, addr } => {
            let mut out = live(read_values(addr).into_iter().chain([*src]));
            let (d, s) = (dst.0, src.0);
            out += &format!("a = {}\nif a >= len(m): return 2\n", expr(addr));
            out += &match op {
                recant_mir::ir::MemOp::Exch => format!("v[{d}], m[a] = m[a], v[{s}]\n"),
                recant_mir::ir::MemOp::Xor => format!("v[{d}] = v[{s}] ^ m[a]\n"),
            };
            out + &format!("f[{d}] = 0\n")
        }
        Instr::Flag { op, dst, src } => {
            let (d, s) = (dst.0, src.0);
            let (want, set, zero) = match op {
                FlagOp::Park { z } => (0, if *z { 2 } else { 1 }, *z),
                FlagOp::Wake { z } => (if *z { 2 } else { 1 }, 0, *z),
                FlagOp::Burn => (0, 0, false),
                FlagOp::Unburn => return "return 3\n".into(),
                FlagOp::InExch
                | FlagOp::InEnd
                | FlagOp::OutCommit
                | FlagOp::UnInExch
                | FlagOp::UnInEnd
                | FlagOp::UnOutCommit => {
                    unreachable!()
                }
            };
            let mut out = format!("if f[{s}] != {want}: return 4\n");
            if zero {
                out += &format!("if v[{s}] != 0: return 5\n");
            }
            let word = if *op == FlagOp::Burn {
                "0".into()
            } else {
                format!("v[{s}]")
            };
            out + &format!("v[{d}] = {word}\nf[{d}] = {set}\n")
        }
    }
}

pub(super) fn indent(text: &str, depth: usize) -> String {
    text.lines()
        .map(|line| format!("{}{line}\n", "    ".repeat(depth)))
        .collect()
}

pub(super) fn procedure(id: usize, p: &Proc, k: &Kernel) -> String {
    let plan = ProcPlan::of(p);
    let n = plan.slots;
    let mut out = format!(
        "\ndef {}(w, g, m):\n    v = [0] * {n}\n    f = [0] * {n}\n    pc = {}\n    edge = 0\n    while True:\n",
        k.function(id),
        plan.entry
    );
    for (b, block) in plan.blocks.iter().enumerate() {
        out += &format!(
            "        {} pc == {b}:\n",
            if b == 0 { "if" } else { "elif" }
        );
        let mut body = String::new();
        for s in &block.steps {
            body += &step(s, k);
        }
        match &block.tail {
            TailPlan::Return => body += "return 0\n",
            TailPlan::Jump { edge, pc } => body += &format!("edge = {edge}\npc = {pc}\n"),
            TailPlan::Fork {
                cond,
                then_edge,
                then_pc,
                else_edge,
                else_pc,
            } => {
                body += &live(read_values(cond));
                body += &format!(
                    "if {} != 0:\n    edge = {then_edge}\n    pc = {then_pc}\nelse:\n    edge = {else_edge}\n    pc = {else_pc}\n",
                    expr(cond)
                );
            }
        }
        out += &indent(&body, 3);
    }
    out + "        else:\n            return 6\n"
}
