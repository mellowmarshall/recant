use crate::opt_park::{compiled, kernel, mir, on};
use recant_ast::corebend::{Exec, exec_all};
use recant_ast::runs::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::{
    BinOp, Block, Dir, Expr, FlagOp, Instr, Label, Link, MemOp, Module, Proc, Region, ShiftOp,
    UpdateOp, Value,
};
use recant_opt::pipeline::optimize;
use std::collections::HashMap;

fn core_seq(stmts: &[String]) -> String {
    let Some((last, init)) = stmts.split_last() else {
        return String::from("SSkip{}");
    };
    let mut head = String::new();
    for s in init {
        head += &format!("SSeq{{{s}, ");
    }
    head + last + &"}".repeat(init.len())
}

fn core_expr(e: &Expr, slot: &HashMap<Value, usize>) -> String {
    match e {
        Expr::Lit(v) => format!("ELit{{lit({v})}}"),
        Expr::Val(v) => format!("EVar{{{}n}}", slot[v]),
        Expr::Bin(op, a, b) => {
            let c = match op {
                BinOp::Add => "EAdd",
                BinOp::Sub => "ESub",
                BinOp::Xor => "EXor",
                BinOp::And => "EAnd",
                BinOp::Or => "EOr",
                BinOp::Eq => "EEq",
                BinOp::Lt => "ELt",
                BinOp::Mul => "EMul",
                other => panic!("unsupported core binop: {other:?}"),
            };
            format!("{c}{{{}, {}}}", core_expr(a, slot), core_expr(b, slot))
        }
        Expr::Not(a) => format!("ENot{{{}}}", core_expr(a, slot)),
        Expr::Wide(lane, _) => panic!("unsupported core lane operation: {lane:?}"),
        Expr::Shift(op, a, k) => {
            let c = match op {
                ShiftOp::Left => "EShl",
                ShiftOp::Right => "EShr",
            };
            format!("{c}{{{}, {k}n}}", core_expr(a, slot))
        }
    }
}

fn block_slots(b: &Block) -> HashMap<Value, usize> {
    let mut slot: HashMap<Value, usize> = b
        .head
        .values()
        .iter()
        .enumerate()
        .map(|(s, &v)| (v, s))
        .collect();
    for i in &b.body {
        match i {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                slot.insert(*dst, slot[src]);
            }
            Instr::Swap { dst, src } => {
                slot.insert(dst.0, slot[&src.0]);
                slot.insert(dst.1, slot[&src.1]);
            }
            Instr::Call { results, .. } => {
                slot.extend(results.iter().enumerate().map(|(s, &v)| (v, s)));
            }
        }
    }
    slot
}

fn core_instr(i: &Instr, slot: &HashMap<Value, usize>) -> String {
    match i {
        Instr::Update { op, src, e, .. } => {
            let op = match op {
                UpdateOp::Add => "OAdd",
                UpdateOp::Sub => "OSub",
                UpdateOp::Xor => "OXor",
                UpdateOp::Rotl => "ORotl",
                UpdateOp::Rotr => "ORotr",
            };
            format!("SUpd{{{op}{{}}, {}n, {}}}", slot[src], core_expr(e, slot))
        }
        Instr::Swap { src, .. } => format!("swap({}n, {}n)", slot[&src.0], slot[&src.1]),
        Instr::Mem { op, src, addr, .. } => {
            let c = match op {
                MemOp::Exch => "SExch",
                MemOp::Xor => "SMxor",
            };
            format!("{c}{{{}n, {}}}", slot[src], core_expr(addr, slot))
        }
        Instr::Flag { op, src, .. } => match op {
            FlagOp::Park { z } => {
                format!(
                    "SPark{{{}, {}n}}",
                    if *z { "True{}" } else { "False{}" },
                    slot[src]
                )
            }
            FlagOp::Wake { z } => {
                format!(
                    "SWake{{{}, {}n}}",
                    if *z { "True{}" } else { "False{}" },
                    slot[src]
                )
            }
            FlagOp::Burn => format!("SBurn{{{}n}}", slot[src]),
            other => panic!("unsupported core flag: {other:?}"),
        },
        Instr::Call { dir, proc, .. } => match dir {
            Dir::Forward => format!("SCall{{{proc}n}}"),
            Dir::Backward => format!("SUncall{{{proc}n}}"),
        },
    }
}

fn core_proc(p: &Proc) -> String {
    let mut heads: HashMap<Label, usize> = HashMap::new();
    for (bi, b) in p.blocks.iter().enumerate() {
        for &l in b.head.labels() {
            heads.insert(l, bi);
        }
    }
    let begin = p
        .blocks
        .iter()
        .position(|b| matches!(b.head, Link::Ends(_)))
        .expect("begin block");
    fn walk(p: &Proc, heads: &HashMap<Label, usize>, mut cur: usize) -> (String, Option<Label>) {
        let mut stmts = Vec::new();
        loop {
            let b = &p.blocks[cur];
            let slot = block_slots(b);
            for i in &b.body {
                stmts.push(core_instr(i, &slot));
            }
            match &b.tail {
                Link::Ends(_) => return (core_seq(&stmts), None),
                Link::Jump(l, _) => {
                    let next = heads[l];
                    if matches!(p.blocks[next].head, Link::Fork(ref f) if f.region == Region::If) {
                        return (core_seq(&stmts), Some(*l));
                    }
                    cur = next;
                }
                Link::Fork(f) if f.region == Region::If => {
                    let c = core_expr(&f.cond, &slot);
                    let (t, t_out) = walk(p, heads, heads[&f.labels[0]]);
                    let (e, e_out) = walk(p, heads, heads[&f.labels[1]]);
                    let join = heads[&t_out.expect("then join")];
                    let Link::Fork(jf) = &p.blocks[join].head else {
                        panic!("expected if join");
                    };
                    assert_eq!(e_out, Some(jf.labels[1]));
                    let jslot: HashMap<Value, usize> =
                        jf.values.iter().enumerate().map(|(s, &v)| (v, s)).collect();
                    let d = core_expr(&jf.cond, &jslot);
                    stmts.push(format!("SIf{{{c}, {t}, {e}, {d}}}"));
                    cur = join;
                }
                other => panic!("unexpected tail for core_proc: {other:?}"),
            }
        }
    }
    walk(p, &heads, begin).0
}

fn core_terms(m: &Module) -> (String, String) {
    let mut procs = String::new();
    let mut close = String::new();
    for p in &m.procs {
        procs += &format!("PCon{{{}, ", core_proc(p));
        close += "}";
    }
    (format!("{procs}PNil{{}}{close}"), core_proc(&m.main))
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn parked_fft8_q15_holds_on_core_bend_forward_and_backward() {
    let p = kernel("fft8_q15", true);
    let m = &p.module;
    let (o, _) = optimize(m);
    let root = crate::support::examples_dir().join("../../..");
    let core = std::fs::read_to_string(root.join("spec/core/core.bend")).expect("core.bend");
    for (tag, md) in [("parked", m), ("parked+opt", &o)] {
        let (procs, prog) = core_terms(md);
        let b = compiled(md, p.msize).expect("compiles");
        let mut execs = Vec::new();
        let mut wants = Vec::new();
        for (start, fuel, budget) in &p.runs {
            let fb = (fuel.saturating_mul(4), *budget);
            let end = mir(md, Dir::Forward, fb, start).expect("mir forward");
            assert_eq!(on(&b, EmuDir::Forward, start), Ok(end.clone()));
            assert_eq!(on(&b, EmuDir::Backward, &end), Ok(start.clone()));
            execs.push(Exec {
                procs: procs.clone(),
                prog: prog.clone(),
                inverse: false,
                and_back: true,
                fuel: fb.0,
                budget: fb.1,
                start: start.clone(),
                vars: md.vars.len(),
            });
            wants.push((start.clone(), end));
        }
        let got = exec_all(&core, &execs, &format!("recant-cli-opt-park-fft8-{tag}"))
            .unwrap_or_else(|e| panic!("{tag}: {e}"));
        for ((start, end), got) in wants.iter().zip(&got) {
            assert_eq!(got[0], Outcome::Ok(end.clone()), "{tag}: core.bend forward");
            assert_eq!(
                got[1],
                Outcome::Ok(start.clone()),
                "{tag}: core.bend backward"
            );
        }
    }
}
