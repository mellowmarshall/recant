use super::python_expr::expr;
use super::{Kernel, block_transfers, capacity, entry, landing, read_values, target};
use recant_mir::ir::{FlagOp, Instr, Link, Proc, UpdateOp, Value};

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

fn transfer(values: &[Value], load: bool) -> String {
    let mut out = String::new();
    for (i, v) in values.iter().enumerate() {
        let v = v.0;
        out += &if load {
            format!("v[{v}] = w[{i}]\nf[{v}] = g[{i}]\n")
        } else {
            format!("w[{i}] = v[{v}]\ng[{i}] = f[{v}]\n")
        };
    }
    out
}

fn instruction(i: &Instr, k: &Kernel) -> String {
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
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => {
            transfer(args, false)
                + &format!(
                    "rc = {}(w, g, m)\nif rc != 0: return rc\n",
                    k.function(target(*proc, *dir))
                )
                + &transfer(results, true)
        }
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
                FlagOp::InExch | FlagOp::OutCommit | FlagOp::UnInExch | FlagOp::UnOutCommit => {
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
    let n = capacity(p);
    let mut out = format!(
        "\ndef {}(w, g, m):\n    v = [0] * {n}\n    f = [0] * {n}\n    pc = {}\n    edge = 0\n    while True:\n",
        k.function(id),
        entry(p)
    );
    for (b, block) in p.blocks.iter().enumerate() {
        let (loads, stores) = block_transfers(block);
        out += &format!(
            "        {} pc == {b}:\n",
            if b == 0 { "if" } else { "elif" }
        );
        let mut body = String::new();
        for (i, v) in loads {
            body += &format!("v[{}] = w[{i}]\nf[{}] = g[{i}]\n", v.0, v.0);
        }
        if let Link::Fork(f) = &block.head {
            body += &live(read_values(&f.cond));
            body += &format!(
                "if ({} != 0) != (edge == {}): return 1\n",
                expr(&f.cond),
                f.labels[0].0
            );
        }
        for i in &block.body {
            body += &instruction(i, k);
        }
        for (i, v) in stores {
            body += &format!("w[{i}] = v[{}]\ng[{i}] = f[{}]\n", v.0, v.0);
        }
        match &block.tail {
            Link::Ends(_) => body += "return 0\n",
            Link::Jump(l, _) => body += &format!("edge = {}\npc = {}\n", l.0, landing(p, *l)),
            Link::Fork(f) => {
                body += &live(read_values(&f.cond));
                body += &format!(
                    "if {} != 0:\n    edge = {}\n    pc = {}\nelse:\n    edge = {}\n    pc = {}\n",
                    expr(&f.cond),
                    f.labels[0].0,
                    landing(p, f.labels[0]),
                    f.labels[1].0,
                    landing(p, f.labels[1])
                );
            }
        }
        out += &indent(&body, 3);
    }
    out + "        else:\n            return 6\n"
}
