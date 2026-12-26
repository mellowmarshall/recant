use super::abi::{KernelAbi, Target};
use super::abi_frame::emit_rust_abi;
use super::plan::{ProcPlan, StepPlan, TailPlan};
use super::{Kernel, Transfer, read_values};
use recant_mir::ir::{BinOp, Expr, FlagOp, Instr, Proc, ShiftOp, UpdateOp, Value};
use recant_syntax::host_layout::{Field, Kind};

pub(super) fn generate(k: &Kernel, target: Target) -> String {
    let abi = KernelAbi::compute(k);
    let mut out = String::from(
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n#[allow(dead_code, clippy::enum_variant_names)]\npub enum RecantStop { SAssert, SMem, SHorizon, SParked, SNull, SCheck }\n",
    );
    for r in &k.layout.records {
        out += &record(&format!("{}{}", k.ty, r.name), &r.fields, k, "");
    }
    let extras = format!(
        "pub recant_slots: [u32; {}],\npub recant_flags: [u32; {}],\n",
        k.slots.max(1),
        k.words.len().max(1)
    );
    out += &record(&k.state(), &k.layout.globals, k, &extras);
    out += &format!(
        "#[allow(non_snake_case, clippy::never_loop, clippy::identity_op)]\nmod {}_implementation {{\nuse super::RecantStop;\n",
        k.prefix
    );
    for (id, p) in &k.funcs {
        out += &procedure(*id, p, k);
    }
    out += "}\n";
    for (direction, id) in [("forward", k.entry), ("backward", k.entry + 1)] {
        out += &format!(
            "#[doc = \"Execute the kernel; a stop leaves the input state unchanged.\"]\n#[allow(non_snake_case)]\npub fn {}_{direction}(s: &mut {}) -> Result<(), RecantStop> {{\n",
            k.prefix,
            k.state()
        );
        let words = k
            .words
            .iter()
            .map(|p| p.load_rust())
            .collect::<Vec<_>>()
            .join(", ");
        let memory = k
            .memory
            .iter()
            .map(|p| p.load_rust())
            .collect::<Vec<_>>()
            .join(", ");
        out += &format!(
            "let mut w = [{words}];\nlet mut m = [{memory}];\nlet mut g = s.recant_flags;\nif g.iter().any(|f| *f > 2) {{ return Err(RecantStop::SCheck); }}\n"
        );
        out += &format!(
            "{}_implementation::{}(&mut w, &mut g, &mut m)?;\n",
            k.prefix,
            k.function(id)
        );
        for (i, path) in k.words.iter().enumerate() {
            out += &path.store_rust("w", i);
        }
        for (i, path) in k.memory.iter().enumerate() {
            out += &path.store_rust("m", i);
        }
        out += "s.recant_flags = g;\nOk(())\n}\n";
    }
    out += &emit_rust_abi(k, &abi, target);
    out
}

fn record(name: &str, fields: &[Field], k: &Kernel, extras: &str) -> String {
    let mut out = format!(
        "#[repr(C)]\n#[derive(Clone, Debug, PartialEq, Eq)]\n#[allow(non_camel_case_types, non_snake_case)]\npub struct {name} {{\n"
    );
    for f in fields {
        out += &match &f.kind {
            Kind::MultiArray(dims, t) => {
                let elem = if matches!(*t, "u64" | "i64") {
                    *t
                } else {
                    "u32"
                };
                let ty = dims
                    .iter()
                    .rev()
                    .fold(elem.to_owned(), |ty, n| format!("[{ty}; {n}]"));
                format!("pub {}: {ty},\n", f.name)
            }
            Kind::Word(t @ ("u64" | "i64")) => format!("pub {}: {t},\n", f.name),
            Kind::Array(n, t @ ("u64" | "i64")) => format!("pub {}: [{t}; {n}],\n", f.name),
            Kind::Word(t) => format!(
                "#[doc = \"Recant {t}, stored as a 32-bit runtime word.\"]\npub {}: u32,\n",
                f.name
            ),
            Kind::Array(n, t) => format!(
                "#[doc = \"Recant {t} elements, stored as 32-bit runtime words.\"]\npub {}: [u32; {n}],\n",
                f.name
            ),
            Kind::Record(t) => format!("pub {}: {}{},\n", f.name, k.ty, t),
            Kind::RecordArray(n, t) => format!("pub {}: [{}{}; {n}],\n", f.name, k.ty, t),
        };
    }
    if fields.is_empty() && extras.is_empty() {
        out += "pub recant_empty: u32,\n";
    }
    out += extras;
    out += "}\n";
    out += &format!(
        "#[allow(clippy::derivable_impls)]\nimpl Default for {name} {{ fn default() -> Self {{ Self {{\n"
    );
    for f in fields {
        out += &match &f.kind {
            Kind::Word(_) => format!("{}: 0,\n", f.name),
            Kind::Array(n, _) => format!("{}: [0; {n}],\n", f.name),
            Kind::MultiArray(dims, _) => {
                let value = dims
                    .iter()
                    .rev()
                    .fold("0".to_owned(), |v, n| format!("[{v}; {n}]"));
                format!("{}: {value},\n", f.name)
            }
            Kind::Record(_) => format!("{}: Default::default(),\n", f.name),
            Kind::RecordArray(_, _) => format!(
                "{}: core::array::from_fn(|_| Default::default()),\n",
                f.name
            ),
        };
    }
    if fields.is_empty() && extras.is_empty() {
        out += "recant_empty: 0,\n";
    }
    if !extras.is_empty() {
        out += &format!(
            "recant_slots: [0; {}],\nrecant_flags: [0; {}],\n",
            k.slots.max(1),
            k.words.len().max(1)
        );
    }
    out + "} } }\n"
}

fn expr(e: &Expr) -> String {
    match e {
        Expr::Lit(v) => format!("{v}u32"),
        Expr::Val(v) => format!("v[{}]", v.0),
        Expr::Not(a) => format!("u32::from({} == 0)", expr(a)),
        Expr::Wide(..) => unreachable!("host bindings refuse 64-bit lane operations"),
        Expr::Shift(op, a, n) => {
            let op = if *op == ShiftOp::Left {
                "checked_shl"
            } else {
                "checked_shr"
            };
            format!("({}).{op}({n}).unwrap_or(0)", expr(a))
        }
        Expr::Bin(op, a, b) => {
            let (a, b) = (expr(a), expr(b));
            match op {
                BinOp::Add => format!("({a}).wrapping_add({b})"),
                BinOp::Sub => format!("({a}).wrapping_sub({b})"),
                BinOp::Mul => format!("({a}).wrapping_mul({b})"),
                BinOp::Xor => format!("core::ops::BitXor::bitxor({a}, {b})"),
                BinOp::And => format!("core::ops::BitAnd::bitand({a}, {b})"),
                BinOp::Or => format!("core::ops::BitOr::bitor({a}, {b})"),
                BinOp::Eq => format!("u32::from({a} == {b})"),
                BinOp::Lt => format!("u32::from({a} < {b})"),
                BinOp::Shl => format!("({a}).checked_shl({b}).unwrap_or(0)"),
                BinOp::Shr => format!("({a}).checked_shr({b}).unwrap_or(0)"),
                BinOp::Sar => format!("(({a} as i32) >> ({b}).min(31)) as u32"),
                BinOp::Div => format!("({a}).checked_div({b}).ok_or(RecantStop::SAssert)?"),
                BinOp::Rem => format!("({a}).checked_rem({b}).ok_or(RecantStop::SAssert)?"),
                BinOp::SDiv => format!(
                    "({a} as i32).checked_div({b} as i32).ok_or(RecantStop::SAssert)? as u32"
                ),
                BinOp::SRem => format!(
                    "({a} as i32).checked_rem({b} as i32).ok_or(RecantStop::SAssert)? as u32"
                ),
            }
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
        format!(
            "if {} {{ return Err(RecantStop::SParked); }}\n",
            terms.join(" || ")
        )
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
            live(read_values(cond))
                + &format!(
                    "if ({} != 0) != (edge == {true_edge}) {{ return Err(RecantStop::SAssert); }}\n",
                    expr(cond)
                )
        }
        StepPlan::Assert {
            cond,
            expect_nonzero,
        } => {
            let op = if *expect_nonzero { "==" } else { "!=" };
            live(read_values(cond))
                + &format!(
                    "if {} {op} 0 {{ return Err(RecantStop::SAssert); }}\n",
                    expr(cond)
                )
        }
        StepPlan::Call {
            pre_stores,
            target,
            post_loads,
        } => {
            transfer(pre_stores, false)
                + &format!("{}(w, g, m)?;\n", k.function(*target))
                + &transfer(post_loads, true)
        }
        StepPlan::Instr(i) => instruction(i),
    }
}

fn instruction(i: &Instr) -> String {
    match i {
        Instr::Update { op, dst, src, e } => {
            let mut out = live(read_values(e).into_iter().chain([*src]));
            let (d, s) = (dst.0, src.0);
            let method = match op {
                UpdateOp::Add => "wrapping_add",
                UpdateOp::Sub => "wrapping_sub",
                UpdateOp::Rotl => "rotate_left",
                UpdateOp::Rotr => "rotate_right",
                UpdateOp::Xor => "",
            };
            let e = expr(e);
            let value = if method.is_empty() {
                format!("v[{s}] ^ {e}")
            } else {
                format!("v[{s}].{method}({e})")
            };
            out += &format!("v[{d}] = {value}; f[{d}] = 0;\n");
            out
        }
        Instr::Swap { dst, src } => {
            live([src.0, src.1])
                + &format!(
                    "v[{}] = v[{}]; v[{}] = v[{}]; f[{}] = 0; f[{}] = 0;\n",
                    dst.0.0, src.1.0, dst.1.0, src.0.0, dst.0.0, dst.1.0
                )
        }
        Instr::Call { .. } => unreachable!("calls are lowered via StepPlan::Call"),
        Instr::Mem { op, dst, src, addr } => {
            let mut out = live(read_values(addr).into_iter().chain([*src]));
            let (d, s) = (dst.0, src.0);
            out += &format!(
                "{{ let a = usize::try_from({}).map_err(|_| RecantStop::SMem)?;\nlet cell = m.get_mut(a).ok_or(RecantStop::SMem)?;\n",
                expr(addr)
            );
            out += &match op {
                recant_mir::ir::MemOp::Exch => format!("v[{d}] = *cell; *cell = v[{s}];\n"),
                recant_mir::ir::MemOp::Xor => format!("v[{d}] = v[{s}] ^ *cell;\n"),
            };
            out + &format!("f[{d}] = 0; }}\n")
        }
        Instr::Flag { op, dst, src } => {
            let (d, s) = (dst.0, src.0);
            let (want, set, zero) = match op {
                FlagOp::Park { z } => (0, if *z { 2 } else { 1 }, *z),
                FlagOp::Wake { z } => (if *z { 2 } else { 1 }, 0, *z),
                FlagOp::Burn => (0, 0, false),
                FlagOp::Unburn => return "return Err(RecantStop::SHorizon);\n".into(),
                FlagOp::InExch
                | FlagOp::InEnd
                | FlagOp::OutCommit
                | FlagOp::UnInExch
                | FlagOp::UnInEnd
                | FlagOp::UnOutCommit => {
                    unreachable!("I/O horizon modules are refused before Rust codegen")
                }
            };
            let mut out = format!("if f[{s}] != {want} {{ return Err(RecantStop::SParked); }}\n");
            if zero {
                out += &format!("if v[{s}] != 0 {{ return Err(RecantStop::SNull); }}\n");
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
        "#[allow(unused_mut, unused_variables, unused_assignments, unreachable_code)]\npub(super) fn {}(w: &mut [u32], g: &mut [u32], m: &mut [u32]) -> Result<(), RecantStop> {{\nlet mut v = [0u32; {n}];\nlet mut f = [0u32; {n}];\nlet mut pc = {}usize;\nlet mut edge = 0u32;\nloop {{ match pc {{\n",
        k.function(id),
        plan.entry
    );
    for (b, block) in plan.blocks.iter().enumerate() {
        out += &format!("{b} => {{\n");
        for s in &block.steps {
            out += &step(s, k);
        }
        match &block.tail {
            TailPlan::Return => out += "return Ok(());\n",
            TailPlan::Jump { edge, pc } => out += &format!("edge = {edge}; pc = {pc};\n"),
            TailPlan::Fork {
                cond,
                then_edge,
                then_pc,
                else_edge,
                else_pc,
            } => {
                out += &live(read_values(cond));
                out += &format!(
                    "if {} != 0 {{ edge = {then_edge}; pc = {then_pc}; }} else {{ edge = {else_edge}; pc = {else_pc}; }}\n",
                    expr(cond)
                );
            }
        }
        out += "}\n";
    }
    out + "_ => return Err(RecantStop::SCheck),\n}}\n}\n"
}
