use super::{Kernel, capacity, entry, landing, read_values, target};
use recant_mir::ir::{BinOp, Expr, FlagOp, Instr, Link, Proc, ShiftOp, UpdateOp, Value};
use recant_syntax::host_layout::{Field, Kind};

pub(super) fn generate(k: &Kernel) -> String {
    let guard = format!("{}_RECANT_BINDINGS_H", k.prefix);
    let mut out =
        format!("#ifndef {guard}\n#define {guard}\n#include <stdint.h>\n#include <stddef.h>\n");
    out += &format!(
        "enum {{ {}_OK = 0, {}_SAssert = 1, {}_SMem = 2, {}_SHorizon = 3, {}_SParked = 4, {}_SNull = 5, {}_SCheck = 6 }};\n",
        k.prefix, k.prefix, k.prefix, k.prefix, k.prefix, k.prefix, k.prefix
    );
    for r in &k.layout.records {
        out += &record(&format!("{}{}", k.ty, r.name), &r.fields, k, "");
    }
    let extras = format!(
        "uint32_t recant_slots[{}];\nuint32_t recant_flags[{}];\n",
        k.slots.max(1),
        k.words.len().max(1)
    );
    out += &record(&k.state(), &k.layout.globals, k, &extras);
    for (id, _) in &k.funcs {
        out += &format!(
            "static inline int {}(uint32_t *w, uint32_t *g, uint32_t *m);\n",
            k.function(*id)
        );
    }
    for (id, p) in &k.funcs {
        out += &procedure(*id, p, k);
    }
    for (direction, id) in [("forward", k.entry), ("backward", k.entry + 1)] {
        out += &format!(
            "static inline int {}_{direction}({} *s) {{\nif (s == NULL) return 6;\n",
            k.prefix,
            k.state()
        );
        out += &format!(
            "uint32_t w[{}] = {{0}}, g[{}] = {{0}}, m[{}] = {{0}};\n",
            k.words.len().max(1),
            k.words.len().max(1),
            k.memory.len().max(1)
        );
        if k.words.is_empty() {
            out += "if (s->recant_flags[0] > 2) return 6;\n";
        }
        for (i, path) in k.words.iter().enumerate() {
            out += &format!(
                "w[{i}] = s->{path}; g[{i}] = s->recant_flags[{i}];\nif (g[{i}] > 2) return 6;\n"
            );
        }
        for (i, path) in k.memory.iter().enumerate() {
            out += &format!("m[{i}] = s->{path};\n");
        }
        out += &format!(
            "int status = {}(w, g, m);\nif (status != 0) return status;\n",
            k.function(id)
        );
        for (i, path) in k.words.iter().enumerate() {
            out += &format!("s->{path} = w[{i}]; s->recant_flags[{i}] = g[{i}];\n");
        }
        for (i, path) in k.memory.iter().enumerate() {
            out += &format!("s->{path} = m[{i}];\n");
        }
        out += "return 0;\n}\n";
    }
    out += "#endif\n";
    out
}

fn record(name: &str, fields: &[Field], k: &Kernel, extras: &str) -> String {
    let mut out = format!("typedef struct {name} {{\n");
    for f in fields {
        out += &match &f.kind {
            Kind::Word(_) => format!("uint32_t {};\n", f.name),
            Kind::Array(n, _) => format!("uint32_t {}[{n}];\n", f.name),
            Kind::Record(t) => format!("{}{} {};\n", k.ty, t, f.name),
        };
    }
    if fields.is_empty() && extras.is_empty() {
        out += "uint32_t recant_empty;\n";
    }
    out + extras + &format!("}} {name};\n")
}

fn expr(e: &Expr) -> String {
    match e {
        Expr::Lit(v) => format!("UINT32_C({v})"),
        Expr::Val(v) => format!("v[{}]", v.0),
        Expr::Not(a) => format!("((uint32_t)({} == 0))", expr(a)),
        Expr::Shift(op, a, n) => {
            if *n >= 32 {
                "UINT32_C(0)".into()
            } else {
                let op = if *op == ShiftOp::Left { "<<" } else { ">>" };
                format!("((uint32_t)({} {op} {n}))", expr(a))
            }
        }
        Expr::Bin(op, a, b) => {
            if *op == BinOp::Mul {
                return format!(
                    "((uint32_t)((uint64_t)({}) * (uint64_t)({})))",
                    expr(a),
                    expr(b)
                );
            }
            let symbol = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Xor => "^",
                BinOp::And => "&",
                BinOp::Or => "|",
                BinOp::Eq => "==",
                BinOp::Lt => "<",
            };
            format!("((uint32_t)({} {symbol} {}))", expr(a), expr(b))
        }
    }
}

fn live(values: impl IntoIterator<Item = Value>) -> String {
    let terms: Vec<_> = values
        .into_iter()
        .map(|v| format!("f[{}] != 0", v.0))
        .collect();
    if terms.is_empty() {
        String::new()
    } else {
        format!("if ({}) return 4;\n", terms.join(" || "))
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
            out += &format!("{{ uint32_t a = v[{s}], b = {};\n", expr(e));
            let operation = match op {
                UpdateOp::Add => "a + b",
                UpdateOp::Sub => "a - b",
                UpdateOp::Xor => "a ^ b",
                UpdateOp::Rotl => "(a << (b & 31)) | (a >> ((0u - b) & 31))",
                UpdateOp::Rotr => "(a >> (b & 31)) | (a << ((0u - b) & 31))",
            };
            out + &format!("v[{d}] = (uint32_t)({operation}); f[{d}] = 0; }}\n")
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
                    "{{ int status = {}(w, g, m); if (status != 0) return status; }}\n",
                    k.function(target(*proc, *dir))
                )
                + &transfer(results, true)
        }
        Instr::Mem { op, dst, src, addr } => {
            let mut out = live(read_values(addr).into_iter().chain([*src]));
            out += &format!(
                "{{ uint32_t a = {}; if (a >= UINT32_C({})) return 2;\n",
                expr(addr),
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
                    unreachable!("I/O horizon modules are refused before C codegen")
                }
            };
            let mut out = format!("if (f[{s}] != {want}) return 4;\n");
            if zero {
                out += &format!("if (v[{s}] != 0) return 5;\n");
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

fn procedure(id: usize, p: &Proc, k: &Kernel) -> String {
    let n = capacity(p);
    let mut out = format!(
        "static inline int {}(uint32_t *w, uint32_t *g, uint32_t *m) {{\nuint32_t v[{n}] = {{0}}, f[{n}] = {{0}};\nsize_t pc = {}, edge = 0;\n(void)w; (void)g; (void)m; (void)v; (void)f; (void)edge;\nfor (;;) {{ switch (pc) {{\n",
        k.function(id),
        entry(p)
    );
    for (b, block) in p.blocks.iter().enumerate() {
        out += &format!("case {b}: {{\n");
        out += &transfer(block.head.values(), true);
        if let Link::Fork(f) = &block.head {
            out += &live(read_values(&f.cond));
            out += &format!(
                "if (({} != 0) != (edge == {})) return 1;\n",
                expr(&f.cond),
                f.labels[0].0
            );
        }
        for i in &block.body {
            out += &instruction(i, k);
        }
        out += &transfer(block.tail.values(), false);
        match &block.tail {
            Link::Ends(_) => out += "return 0;\n",
            Link::Jump(l, _) => {
                out += &format!("edge = {}; pc = {}; break;\n", l.0, landing(p, *l))
            }
            Link::Fork(f) => {
                out += &live(read_values(&f.cond));
                out += &format!(
                    "if ({} != 0) {{ edge = {}; pc = {}; }} else {{ edge = {}; pc = {}; }}\nbreak;\n",
                    expr(&f.cond),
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
