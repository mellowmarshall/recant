use super::cpp_expr::expr;
use super::{Kernel, block_transfers, capacity, entry, landing, read_values, target};
use recant_mir::ir::{FlagOp, Instr, Link, Proc, UpdateOp, Value};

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
        Instr::Call {
            dir,
            proc,
            args,
            results,
        } => {
            transfer(args, false)
                + &format!(
                    "{{ Stop status = {}(w, g, m); if (status != Stop::Ok) return status; }}\n",
                    format_args!("recant_p{}", target(*proc, *dir))
                )
                + &transfer(results, true)
        }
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
                FlagOp::InExch | FlagOp::OutCommit | FlagOp::UnInExch | FlagOp::UnOutCommit => {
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
    let n = capacity(p);
    let mut out = format!(
        "{} {{\n::std::array<::std::uint32_t, {n}> v = {{}}, f = {{}};\n::std::size_t pc = {}, edge = 0;\n(void)w; (void)g; (void)m; (void)v; (void)f; (void)edge;\nfor (;;) {{ switch (pc) {{\n",
        signature(id),
        entry(p)
    );
    for (b, block) in p.blocks.iter().enumerate() {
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
                "if (({cond} != 0) != (edge == {})) return Stop::SAssert;\n}}\n",
                f.labels[0].0
            );
        }
        for i in &block.body {
            out += &instruction(i, k);
        }
        for (i, v) in stores {
            out += &format!("w[{i}] = v[{}]; g[{i}] = f[{}];\n", v.0, v.0);
        }
        match &block.tail {
            Link::Ends(_) => out += "return Stop::Ok;\n",
            Link::Jump(l, _) => {
                out += &format!("edge = {}; pc = {}; break;\n", l.0, landing(p, *l))
            }
            Link::Fork(f) => {
                out += &live(read_values(&f.cond));
                let cond = expr(&mut out, &f.cond);
                out += &format!(
                    "if ({cond} != 0) {{ edge = {}; pc = {}; }} else {{ edge = {}; pc = {}; }}\nbreak;\n",
                    f.labels[0].0,
                    landing(p, f.labels[0]),
                    f.labels[1].0,
                    landing(p, f.labels[1])
                );
            }
        }
        out += "}\n";
    }
    out + "default: return Stop::SCheck;\n}}\n}\n"
}
