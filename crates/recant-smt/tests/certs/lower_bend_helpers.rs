use recant_ast::corebend::{Exec, exec_all};
use recant_ast::lower::CoreTerms;
use recant_ast::runs::Outcome as Run;
use recant_mir::ir::{Expr, Instr, Link, Module, Proc, Value};
use std::sync::Arc;

const WORDS: &str = "x y z i n s
procedure p
  z += x * y
procedure main
  s ^= x << 32;
  s += y >> 40;
  s ^= x << 31;
  s -= y >> 1;
  z rotl= 33;
  s ^= x < y;
  from i == 0 do
    i += 1;
    call p;
    x ^= y;
    uncall p
  loop
    skip
  until i == n
";

pub(crate) fn words_program() -> (CoreTerms, Module) {
    let p = recant_syntax::parse(WORDS).unwrap_or_else(|d| panic!("{d:?}"));
    let t = recant_ast::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    let m = recant_mir::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
    (t, m)
}

pub(crate) fn words_starts() -> Vec<Vec<u32>> {
    vec![
        vec![0x8000_0003, 0xffff_fff0, 7, 0, 1, 0],
        vec![5, 0x8000_0001, 0x1234_5678, 0, 2, 9],
        vec![0xdead_beef, 3, 0, 0, 3, 0],
    ]
}

pub(crate) fn bend_runs(t: &CoreTerms, starts: &[Vec<u32>], tag: &str) -> Vec<Run> {
    let execs: Vec<Exec> = starts
        .iter()
        .flat_map(|s| {
            [false, true].map(|inverse| Exec {
                procs: t.procs.clone(),
                prog: t.prog.clone(),
                inverse,
                and_back: false,
                fuel: 4,
                budget: 4,
                start: s.clone(),
                vars: t.vars,
            })
        })
        .collect();
    let core_bend = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../spec/core/core.bend"
    ))
    .expect("core.bend");
    exec_all(&core_bend, &execs, tag)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_iter()
        .map(|o| o[0].clone())
        .collect()
}

fn rename_expr(e: &mut Expr, a: Value, b: Value) {
    match e {
        Expr::Val(v) if *v == a => *v = b,
        Expr::Bin(_, x, y) => {
            rename_expr(x, a, b);
            rename_expr(y, a, b);
        }
        Expr::Not(x) | Expr::Shift(_, x, _) => rename_expr(x, a, b),
        _ => {}
    }
}

pub(crate) fn drop_between_calls(p: &mut Proc) -> bool {
    for blk in p.blocks.iter_mut().map(Arc::make_mut) {
        for k in 1..blk.body.len().saturating_sub(1) {
            let calls = |i: &Instr| matches!(i, Instr::Call { .. });
            let (before, after) = (calls(&blk.body[k - 1]), calls(&blk.body[k + 1]));
            let Instr::Update { dst, src, .. } = blk.body[k].clone() else {
                continue;
            };
            if !(before && after) {
                continue;
            }
            blk.body.remove(k);
            let swap = |v: &mut Value| {
                if *v == dst {
                    *v = src;
                }
            };
            for i in &mut blk.body[k..] {
                match i {
                    Instr::Update { src: s, e, .. } => {
                        swap(s);
                        rename_expr(e, dst, src);
                    }
                    Instr::Swap { src: (x, y), .. } => {
                        swap(x);
                        swap(y);
                    }
                    Instr::Call { args, .. } => args.edit(|l| l.iter_mut().for_each(swap)),
                    Instr::Mem { src: s, addr, .. } => {
                        swap(s);
                        rename_expr(addr, dst, src);
                    }
                    Instr::Flag { src: s, .. } => swap(s),
                }
            }
            match &mut blk.tail {
                Link::Ends(vs) | Link::Jump(_, vs) => vs.edit(|l| l.iter_mut().for_each(swap)),
                Link::Fork(f) => {
                    f.values.edit(|l| l.iter_mut().for_each(swap));
                    rename_expr(&mut f.cond, dst, src);
                }
            }
            return true;
        }
    }
    false
}
