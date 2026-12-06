use super::js_expr::expr;
use super::{Kernel, block_transfers, entry, landing, read_values, target};
use recant_mir::ir::{FlagOp, Instr, Link, Proc, UpdateOp, Value};

fn live(values: impl IntoIterator<Item = Value>) -> String {
    let terms: Vec<_> = values
        .into_iter()
        .map(|v| format!("f[{}] != 0", v.0))
        .collect();
    if terms.is_empty() {
        String::new()
    } else {
        format!("if ({}) {{ return 4; }}\n", terms.join(" || "))
    }
}

fn transfer(values: &[Value], load: bool) -> String {
    let mut out = String::new();
    for (i, v) in values.iter().enumerate() {
        let v = v.0;
        out += &if load {
            format!("v[{v}] = w[{i}]; f[{v}] = g[{i}];\n")
        } else {
            format!("w[{i}] = v[{v}]; g[{i}] = f[{v}];\n")
        };
    }
    out
}

fn instruction(i: &Instr, k: &Kernel) -> String {
    match i {
        Instr::Update { op, dst, src, e } => {
            let mut out = live(read_values(e).into_iter().chain([*src]));
            let (d, s) = (dst.0, src.0);
            out += "{\n";
            let rhs = expr(&mut out, e);
            out += &format!("const a = v[{s}], b = {rhs};\n");
            let operation = match op {
                UpdateOp::Add => "a + b",
                UpdateOp::Sub => "a - b",
                UpdateOp::Xor => "a ^ b",
                UpdateOp::Rotl => "(a << (b & 31)) | (a >>> ((32 - (b & 31)) & 31))",
                UpdateOp::Rotr => "(a >>> (b & 31)) | (a << ((32 - (b & 31)) & 31))",
            };
            out + &format!("v[{d}] = ({operation}) >>> 0; f[{d}] = 0; }}\n")
        }
        Instr::Swap { dst, src } => {
            let mut out = live([src.0, src.1]);
            out += &format!(
                "v[{}] = v[{}]; v[{}] = v[{}]; f[{}] = 0; f[{}] = 0;\n",
                dst.0.0, src.1.0, dst.1.0, src.0.0, dst.0.0, dst.1.0
            );
            out
        }
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => {
            transfer(args, false)
                + &format!(
                    "{{ const status = {}(w, g, m); if (status !== 0) {{ return status; }} }}\n",
                    format_args!("recant_p{}", target(*proc, *dir))
                )
                + &transfer(results, true)
        }
        Instr::Mem { op, dst, src, addr } => {
            let mut out = live(read_values(addr).into_iter().chain([*src]));
            out += "{\n";
            let addr = expr(&mut out, addr);
            out += &format!(
                "const a = {addr}; if (a >= {}) {{ return 2; }}\n",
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
                FlagOp::Unburn => return "return 3;\n".into(),
                FlagOp::InExch | FlagOp::OutCommit | FlagOp::UnInExch | FlagOp::UnOutCommit => {
                    unreachable!()
                }
            };
            let mut out = format!("if (f[{s}] !== {want}) {{ return 4; }}\n");
            if zero {
                out += &format!("if (v[{s}] !== 0) {{ return 5; }}\n");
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

pub(super) fn procedure(id: usize, p: &Proc, k: &Kernel, ts: bool) -> String {
    let blocks: Vec<_> = p
        .blocks
        .iter()
        .map(|b| super::go_values::compact(b))
        .collect();
    let n = blocks.iter().map(|(_, n)| *n).max().unwrap_or(1);
    let mut out = format!(
        "function recant_p{id}(w{bank}, g{bank}, m{bank}){stop} {{\nconst v = new Uint32Array({n}), f = new Uint32Array({n});\nlet pc = {}, edge = 0;\nfor (;;) {{ switch (pc) {{\n",
        entry(p),
        bank = super::js::annotation(ts, "globalThis.Uint32Array"),
        stop = super::js::annotation(ts, "RecantStopCode")
    );
    for (b, (block, _)) in blocks.iter().enumerate() {
        let (loads, stores) = block_transfers(block);
        out += &format!("case {b}: {{\n");
        for (i, v) in loads {
            out += &format!("v[{}] = w[{i}]; f[{}] = g[{i}];\n", v.0, v.0);
        }
        if let Link::Fork(f) = &block.head {
            out += &live(read_values(&f.cond));
            out += "{\n";
            let cond = expr(&mut out, &f.cond);
            out += &format!(
                "if (({cond} !== 0) !== (edge === {})) {{ return 1; }}\n}}\n",
                f.labels[0].0
            );
        }
        for i in &block.body {
            out += &instruction(i, k);
            if matches!(
                i,
                Instr::Flag {
                    op: FlagOp::Unburn,
                    ..
                }
            ) {
                break;
            }
        }
        if block.body.iter().any(|i| {
            matches!(
                i,
                Instr::Flag {
                    op: FlagOp::Unburn,
                    ..
                }
            )
        }) {
            out += "}\n";
            continue;
        }
        for (i, v) in stores {
            out += &format!("w[{i}] = v[{}]; g[{i}] = f[{}];\n", v.0, v.0);
        }
        match &block.tail {
            Link::Ends(_) => out += "return 0;\n",
            Link::Jump(l, _) => {
                out += &format!("edge = {}; pc = {}; break;\n", l.0, landing(p, *l))
            }
            Link::Fork(f) => {
                out += &live(read_values(&f.cond));
                let cond = expr(&mut out, &f.cond);
                out += &format!(
                    "if ({cond} !== 0) {{ edge = {}; pc = {}; }} else {{ edge = {}; pc = {}; }}\nbreak;\n",
                    f.labels[0].0,
                    landing(p, f.labels[0]),
                    f.labels[1].0,
                    landing(p, f.labels[1])
                );
            }
        }
        out += "}\n";
    }
    out + "default: return 6;\n}}\n}\n"
}
