use super::*;
use recant_mir::ir::{Expr, Link, Proc, UpdateOp, Value};

fn spilled_module(nvars: usize, hot_var: usize, hot_reps: usize) -> Module {
    let head_vals: Vec<Value> = (0..nvars as u32).map(Value).collect();
    let mut live = head_vals.clone();
    let mut body = Vec::new();
    for next in (nvars as u32..).take(hot_reps) {
        let dst = Value(next);
        body.push(Instr::Update {
            op: UpdateOp::Xor,
            dst,
            src: live[hot_var],
            e: Expr::Val(live[(hot_var + 1) % nvars]),
        });
        live[hot_var] = dst;
    }
    let b0 = Arc::new(Block {
        head: Link::Ends(head_vals),
        body,
        tail: Link::Ends(live),
    });
    Module {
        vars: (0..nvars).map(|i| format!("v{i}")).collect(),
        procs: Vec::new(),
        main: Proc {
            borrowed: Vec::new(),
            name: "main".into(),
            blocks: vec![b0],
        },
    }
}

#[test]
fn incremental_spill_model_matches_full_spilled_for() {
    let base = spilled_module(34, 0, 10);
    let model = SpillModel::of(&base).expect("spilled model");
    let min_res = Layout::min_resident_for(base.vars.len(), 0);
    assert_eq!(
        model.layout(2, min_res).unwrap(),
        Layout::spilled_for(&base, 2).unwrap()
    );
    let same_rank = spilled_module(34, 0, 12);
    let (l1, m1) = model.update(&same_rank, None, 2).expect("update 1");
    assert_eq!(l1, Layout::spilled_for(&same_rank, 2).unwrap());
    let rank_change = spilled_module(34, 30, 50);
    let (l2, _) = m1.update(&rank_change, None, 2).expect("update 2");
    assert_eq!(l2, Layout::spilled_for(&rank_change, 2).unwrap());
}

#[test]
fn shape_update_matches_full_spilled_for_across_cfg_and_call_weight_shifts() {
    let vars: String = (0..30)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let parse_mod = |p_body: &str| {
        let src = format!(
            "{vars}\n\
             procedure helper\n  v25 += 1;\n  v26 ^= v25;\n  v27 += v26\n\
             procedure p\n  {p_body}\n\
             procedure main\n  v0 += 1;\n  call p;\n  uncall p\n"
        );
        recant_mir::lower::lower(&recant_syntax::parse(&src).expect("parse")).expect("lower")
    };
    let m0 = parse_mod("call helper;\n  v1 += 1");
    let m1 = parse_mod(
        "if v0 == 0 then\n    call helper;\n    v1 += 2\n  else\n    call helper;\n    v2 += 3\n  fi v0 == 0",
    );
    let m2 = parse_mod(
        "from v28 == 0 do\n    v28 += 1;\n    call helper\n  loop skip until v28 == 4;\n  v28 -= 4",
    );
    let min_res = Layout::min_resident_for(m0.vars.len(), 0);
    let sm0 = SpillModel::of(&m0).expect("sm0");
    fn resolve_all<'a>(
        sm: &SpillModel,
        m: &'a Module,
        proc: Option<usize>,
    ) -> Vec<ResolvedTarget<'a>> {
        sm.targets
            .iter()
            .map(|tm| {
                if target_changed(tm.target, proc) {
                    let code = tm.target.code(m).expect("code");
                    let src = match tm.target {
                        Target::Proc(i, Dir::Backward) => {
                            m.procs[i].blocks.iter().rev().cloned().collect()
                        }
                        _ => Vec::new(),
                    };
                    Some((code, src))
                } else {
                    None
                }
            })
            .collect()
    }
    let r1 = resolve_all(&sm0, &m1, Some(1));
    let sm1 = sm0
        .update_shape_resolved(m1.vars.len(), Some(1), &r1)
        .expect("sm1");
    assert_eq!(
        sm1.layout(0, min_res).unwrap(),
        Layout::spilled_for(&m1, 0).unwrap()
    );
    let r2 = resolve_all(&sm1, &m2, Some(1));
    let sm2 = sm1
        .update_shape_resolved(m2.vars.len(), Some(1), &r2)
        .expect("sm2");
    assert_eq!(
        sm2.layout(0, min_res).unwrap(),
        Layout::spilled_for(&m2, 0).unwrap()
    );
}
