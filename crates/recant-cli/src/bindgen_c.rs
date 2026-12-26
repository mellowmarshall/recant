use super::abi::{KernelAbi, Target, emit_c_abi, emit_c_exports};
use super::abi_frame::emit_c_framing;
use super::c_expr::expr;
use super::plan::{ProcPlan, StepPlan, TailPlan};
use super::{Kernel, Transfer, read_values};
use recant_mir::ir::{FlagOp, Instr, Proc, UpdateOp, Value};
use recant_syntax::host_layout::{Field, Kind, Record};

pub(super) fn guard(prefix: &str) -> String {
    format!("{prefix}_RECANT_BINDINGS_H")
}

pub(super) fn generate(k: &Kernel, target: Target) -> String {
    let guard = guard(&k.prefix);
    let abi = KernelAbi::compute(k);
    let mut out = format!(
        "#ifndef {guard}\n#define {guard}\n#include <stdint.h>\n#include <stddef.h>\n\
         #if defined(__BYTE_ORDER__) && defined(__ORDER_LITTLE_ENDIAN__) && (__BYTE_ORDER__ != __ORDER_LITTLE_ENDIAN__)\n\
         #error \"Recant co-processor ABI requires little-endian byte order\"\n\
         #endif\n\
         #ifdef __cplusplus\nextern \"C\" {{\n#endif\n"
    );
    out += &format!(
        "enum {{ {}_OK = 0, {}_SAssert = 1, {}_SMem = 2, {}_SHorizon = 3, {}_SParked = 4, {}_SNull = 5, {}_SCheck = 6 }};\n",
        k.prefix, k.prefix, k.prefix, k.prefix, k.prefix, k.prefix, k.prefix
    );
    let mut ordered = Vec::new();
    for r in &k.layout.records {
        dependencies_first(r, k, &mut ordered);
    }
    for r in ordered {
        out += &record(&format!("{}{}", k.ty, r.name), &r.fields, k, "");
    }
    let extras = format!(
        "uint32_t recant_slots[{}];\nuint32_t recant_flags[{}];\n",
        k.slots.max(1),
        k.words.len().max(1)
    );
    out += &record(&k.state(), &k.layout.globals, k, &extras);
    out += &emit_c_abi(k, &abi, target);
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
                "w[{i}] = {}; g[{i}] = s->recant_flags[{i}];\nif (g[{i}] > 2) return 6;\n",
                path.load_c()
            );
        }
        for (i, path) in k.memory.iter().enumerate() {
            out += &format!("m[{i}] = {};\n", path.load_c());
        }
        out += &format!(
            "int status = {}(w, g, m);\nif (status != 0) return status;\n",
            k.function(id)
        );
        for (i, path) in k.words.iter().enumerate() {
            out += &path.store_c("w", i);
            out += &format!("s->recant_flags[{i}] = g[{i}];\n");
        }
        for (i, path) in k.memory.iter().enumerate() {
            out += &path.store_c("m", i);
        }
        out += "return 0;\n}\n";
    }
    out += &emit_c_framing(k, &abi);
    out += &emit_c_exports(k);
    out += "#ifdef __cplusplus\n}\n#endif\n#endif\n";
    out
}

fn dependencies_first<'a>(r: &'a Record, k: &'a Kernel, out: &mut Vec<&'a Record>) {
    if out.iter().any(|done| done.name == r.name) {
        return;
    }
    for f in &r.fields {
        if let Kind::Record(t) | Kind::RecordArray(_, t) = &f.kind
            && let Some(inner) = k.layout.records.iter().find(|inner| &inner.name == t)
        {
            dependencies_first(inner, k, out);
        }
    }
    out.push(r);
}

fn record(name: &str, fields: &[Field], k: &Kernel, extras: &str) -> String {
    let mut out = format!("typedef struct {name} {{\n");
    for f in fields {
        out += &match &f.kind {
            Kind::Word(t) => format!("{} {};\n", c_type(t), f.name),
            Kind::MultiArray(dims, t) => format!(
                "{} {}{};\n",
                c_type(t),
                f.name,
                dims.iter().map(|d| format!("[{d}]")).collect::<String>()
            ),
            Kind::Array(n, t) => format!("{} {}[{n}];\n", c_type(t), f.name),
            Kind::Record(t) => format!("{}{} {};\n", k.ty, t, f.name),
            Kind::RecordArray(n, t) => format!("{}{} {}[{n}];\n", k.ty, t, f.name),
        };
    }
    if fields.is_empty() && extras.is_empty() {
        out += "uint32_t recant_empty;\n";
    }
    out + extras + &format!("}} {name};\n")
}

fn c_type(ty: &str) -> &'static str {
    match ty {
        "i64" => "int64_t",
        "u64" => "uint64_t",
        _ => "uint32_t",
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
            out + &format!("if (({c} != 0) != (edge == {true_edge})) return 1;\n}}\n")
        }
        StepPlan::Assert {
            cond,
            expect_nonzero,
        } => {
            let mut out = live(read_values(cond));
            out += "{\n";
            let c = expr(&mut out, cond);
            let op = if *expect_nonzero { "==" } else { "!=" };
            out + &format!("if ({c} {op} 0) return 1;\n}}\n")
        }
        StepPlan::Call {
            pre_stores,
            target,
            post_loads,
        } => {
            transfer(pre_stores, false)
                + &format!(
                    "{{ int status = {}(w, g, m); if (status != 0) return status; }}\n",
                    k.function(*target)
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
            out += &format!("uint32_t a = v[{s}], b = {rhs};\n");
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
        Instr::Call { .. } => unreachable!("calls are lowered via StepPlan::Call"),
        Instr::Mem { op, dst, src, addr } => {
            let mut out = live(read_values(addr).into_iter().chain([*src]));
            out += "{\n";
            let addr = expr(&mut out, addr);
            out += &format!(
                "uint32_t a = {addr}; if (a >= UINT32_C({})) return 2;\n",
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
                FlagOp::InExch
                | FlagOp::InEnd
                | FlagOp::OutCommit
                | FlagOp::UnInExch
                | FlagOp::UnInEnd
                | FlagOp::UnOutCommit => {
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
    let plan = ProcPlan::of(p);
    let n = plan.slots;
    let mut out = format!(
        "static inline int {}(uint32_t *w, uint32_t *g, uint32_t *m) {{\nuint32_t v[{n}] = {{0}}, f[{n}] = {{0}};\nsize_t pc = {}, edge = 0;\n(void)w; (void)g; (void)m; (void)v; (void)f; (void)edge;\nfor (;;) {{ switch (pc) {{\n",
        k.function(id),
        plan.entry
    );
    for (b, block) in plan.blocks.iter().enumerate() {
        out += &format!("case {b}: {{\n");
        for s in &block.steps {
            out += &step(s, k);
        }
        match &block.tail {
            TailPlan::Return => out += "return 0;\n",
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
    out + "default: return 6;\n}}\n}\n"
}
