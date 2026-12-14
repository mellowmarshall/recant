use recant_mir::ir::{Expr, Instr, Module, Proc, Value};
use recant_mir::parse::parse as parse_mir;
use recant_opt::pipeline;

fn reads(e: &Expr) -> Vec<Value> {
    let mut out = Vec::new();
    e.each_value(&mut |v| out.push(v));
    out
}

fn operands(p: &Proc) -> Vec<Vec<Value>> {
    p.blocks
        .iter()
        .flat_map(|b| &b.body)
        .filter_map(|i| match i {
            Instr::Update { e, .. } => Some(reads(e)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_procedure_whose_kept_rewrites_change_its_flags_is_rewritten_one_at_a_time() {
    let m: Module = parse_mir(
        "\
vars a b c

proc step borrows 0
begin(%0, %1, %2)
  %3 := %2 += %0
  %4 := %3 += (%0 ^ %0)
  %5 := %4 += (%1 ^ %1)
  end(%0, %1, %5)

proc main
begin(%0, %1, %2)
  (%3, %4, %5) := call step(%0, %1, %2)
  end(%3, %4, %5)
",
    )
    .expect("valid textual R-MIR");
    let (r, q) = (Value(0), Value(1));
    assert_eq!(operands(&m.procs[0]), [vec![r], vec![r, r], vec![q, q]]);
    let (out, report) = pipeline::optimize(&m);
    assert_eq!(operands(&out.procs[0]), [vec![r], vec![q, q]]);
    let log: Vec<(Vec<Value>, bool)> = report
        .updates
        .iter()
        .filter(|s| s.proc == "step")
        .map(|s| (reads(&s.old), s.accepted))
        .collect();
    assert_eq!(log, [(vec![q, q], false), (vec![r, r], true)]);
}
