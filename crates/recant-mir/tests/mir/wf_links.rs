use crate::support::{all_examples, memory_programs, park_programs};
use recant_mir::ir::{Block, Expr, Instr, Label, Link, MemOp, Module, Region, Value};
use recant_mir::{invert, lower, park, parse, wf};
use std::path::PathBuf;
use std::sync::Arc;

fn assert_wf_and_park_parity(m: &Module, map: Option<&lower::SourceMap>, label: &str) {
    let full = wf::check(m);
    let links = wf::check_links(m);
    match (full, links) {
        (Ok(c), Ok(cl)) => {
            assert_eq!(c.procs().count(), cl.procs().count(), "{label}: proc count");
            for ((p1, i1), (p2, i2)) in c.procs().zip(cl.procs()) {
                assert_eq!(p1.name, p2.name, "{label}: proc name");
                assert_eq!(i1.heads, i2.heads, "{label}: {} heads", p1.name);
                assert_eq!(i1.tails, i2.tails, "{label}: {} tails", p1.name);
                assert_eq!(i1.begin, i2.begin, "{label}: {} begin", p1.name);
                assert_eq!(i1.end, i2.end, "{label}: {} end", p1.name);
                assert_eq!(
                    i1.lifetimes.iter().map(|b| b.len()).sum::<usize>(),
                    i1.values,
                    "{label}: {} complete lifetimes",
                    p1.name
                );
            }
            assert_eq!(
                park::check(&c),
                park::check_links(&cl),
                "{label}: park::check parity"
            );
            if let Some(map) = map {
                assert_eq!(
                    park::diagnostics(&c, map),
                    park::diagnostics_links(&cl, map),
                    "{label}: park::diagnostics parity"
                );
            }
        }
        (Err(e1), Err(e2)) => {
            assert_eq!(e1, e2, "{label}: WfError parity");
        }
        (Ok(_), Err(e)) => panic!("{label}: full accepted, links rejected: {e:?}"),
        (Err(e), Ok(_)) => panic!("{label}: full rejected {e:?}, links accepted"),
    }
}

fn lower_example(file: &str) -> (Module, lower::SourceMap) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples")
        .join(file);
    let src = std::fs::read_to_string(&path).expect("readable");
    let parsed = recant_syntax::contracts::parse_file(&path, &src).expect("parse");
    lower::lower_contracted(&parsed).expect("lower")
}

#[test]
fn examples_and_park_fixtures_match_full_check_exactly() {
    for ex in all_examples() {
        let parsed = recant_syntax::contracts::parse_file(&ex.path, &ex.src).expect("parse");
        let (m, map) = lower::lower_contracted(&parsed).expect("lower");
        assert_wf_and_park_parity(&m, Some(&map), &ex.file);
        assert_wf_and_park_parity(&invert::module(&m), None, &format!("{} (inv)", ex.file));
    }

    let park_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/park");
    let mut entries: Vec<PathBuf> = std::fs::read_dir(&park_dir)
        .expect("tests/park exists")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .collect();
    entries.sort();
    assert!(!entries.is_empty());
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let src = std::fs::read_to_string(&path).expect("readable");
        let Ok(parsed) = recant_syntax::contracts::parse_file(&path, &src) else {
            continue;
        };
        let Ok((m, map)) = lower::lower_contracted(&parsed) else {
            continue;
        };
        assert_wf_and_park_parity(&m, Some(&map), &name);
        assert_wf_and_park_parity(&invert::module(&m), None, &format!("{name} (inv)"));
    }
}

#[test]
fn generated_park_and_memory_programs_match_full_check_exactly() {
    for (idx, case) in park_programs(0x5219_1101, 80)
        .into_iter()
        .chain(memory_programs(0x5219_1102, 80))
        .enumerate()
    {
        let parsed = recant_syntax::contracts::parse(&case.src).expect("parse");
        let (m, map) = lower::lower_contracted(&parsed).expect("lower");
        assert_wf_and_park_parity(&m, Some(&map), &format!("gen_{idx}"));
        assert_wf_and_park_parity(&invert::module(&m), None, &format!("gen_{idx}_inv"));
    }
}

#[test]
fn malformed_variants_of_lowered_programs_match_exact_error_order() {
    let (chacha, _) = lower_example("chacha_quarter_round.rc");
    let (dot, _) = lower_example("dot_product.rc");
    let (sum_loop, _) = lower_example("sum_loop.rc");
    let (call_swap, _) = lower_example("call_swap.rc");
    let (mem_base, _) = lower_example("memory/array_reverse.rc");

    let mut dup_same_block = chacha.clone();
    if let Instr::Update { dst, .. } =
        &mut Arc::make_mut(&mut dup_same_block.main.blocks[0]).body[1]
    {
        *dst = Value(0);
    }
    assert_wf_and_park_parity(&dup_same_block, None, "dup_same_block");

    let mut dup_cross_block = sum_loop.clone();
    let v0 = dup_cross_block.main.blocks[0].head.values().at(0);
    if let Link::Fork(f) = &mut Arc::make_mut(&mut dup_cross_block.main.blocks[1]).head {
        f.values.edit(|l| l[0] = v0);
    }
    assert_wf_and_park_parity(&dup_cross_block, None, "dup_cross_block");

    let mut double_consume = chacha.clone();
    let src0 = match &double_consume.main.blocks[0].body[0] {
        Instr::Update { src, .. } => *src,
        _ => panic!("expected update"),
    };
    if let Instr::Update { src, .. } =
        &mut Arc::make_mut(&mut double_consume.main.blocks[0]).body[3]
    {
        *src = src0;
    }
    assert_wf_and_park_parity(&double_consume, None, "double_consume");

    let mut self_dep_update = chacha.clone();
    if let Instr::Update { src, e, .. } =
        &mut Arc::make_mut(&mut self_dep_update.main.blocks[0]).body[0]
    {
        *e = Expr::Val(*src);
    }
    assert_wf_and_park_parity(&self_dep_update, None, "self_dep_update");

    let mut self_dep_mem = mem_base.clone();
    let mut injected_mem = false;
    for b in &mut self_dep_mem.main.blocks {
        let blk = Arc::make_mut(b);
        for ins in &mut blk.body {
            if let Instr::Mem { src, addr, .. } = ins {
                *addr = Expr::Val(*src);
                injected_mem = true;
                break;
            }
        }
        if injected_mem {
            break;
        }
    }
    assert!(injected_mem, "expected memory instruction");
    assert_wf_and_park_parity(&self_dep_mem, None, "self_dep_mem");

    let mut unconsumed_multi = chacha.clone();
    if let Link::Ends(vs) = &mut Arc::make_mut(&mut unconsumed_multi.main.blocks[0]).tail {
        vs.edit(|l| {
            l[0] = l[3];
            l[1] = l[3];
        });
    }
    assert_wf_and_park_parity(&unconsumed_multi, None, "unconsumed_multi");

    let mut bad_arity = chacha.clone();
    if let Link::Ends(vs) = &mut Arc::make_mut(&mut bad_arity.main.blocks[0]).head {
        vs.edit(|l| _ = l.pop());
    }
    assert_wf_and_park_parity(&bad_arity, None, "bad_arity");

    let mut bad_call_target = dot.clone();
    if let Instr::Call { proc, results, .. } =
        &mut Arc::make_mut(&mut bad_call_target.main.blocks[0]).body[0]
    {
        *proc = 99;
        results.edit(|l| _ = l.pop());
    }
    assert_wf_and_park_parity(&bad_call_target, None, "bad_call_target_and_arity");

    let mut bad_borrows = call_swap.clone();
    bad_borrows.main.borrowed.push(0);
    bad_borrows.procs[0].borrowed = vec![1, 1, 99];
    assert_wf_and_park_parity(&bad_borrows, None, "bad_borrows");

    let mut bad_links = sum_loop.clone();
    if let Link::Jump(l, _) = &mut Arc::make_mut(&mut bad_links.main.blocks[0]).tail {
        *l = Label(77);
    }
    let last = bad_links.main.blocks.len() - 1;
    let vs = bad_links.main.blocks[last].head.values().to_vec();
    Arc::make_mut(&mut bad_links.main.blocks[last]).head = Link::Ends(vs.into());
    assert_wf_and_park_parity(&bad_links, None, "bad_links_and_two_begins");

    let mut bad_fork_to_fork = sum_loop.clone();
    if let Link::Fork(f) = &mut Arc::make_mut(&mut bad_fork_to_fork.main.blocks[1]).tail {
        f.labels[1] = Label(1);
    }
    bad_fork_to_fork.main.blocks.remove(2);
    assert_wf_and_park_parity(&bad_fork_to_fork, None, "fork_to_fork");

    let mut bad_region = call_swap.clone();
    if let Link::Fork(f) = &mut Arc::make_mut(&mut bad_region.procs[0].blocks[0]).tail {
        f.region = Region::Loop;
    }
    assert_wf_and_park_parity(&bad_region, None, "bad_region");

    let mut bad_head_cond = sum_loop.clone();
    if let Link::Fork(f) = &mut Arc::make_mut(&mut bad_head_cond.main.blocks[1]).head {
        f.cond = Expr::Val(Value(999_999));
    }
    assert_wf_and_park_parity(&bad_head_cond, None, "bad_head_cond");

    let mut bad_tail_cond = sum_loop.clone();
    if let Link::Fork(f) = &mut Arc::make_mut(&mut bad_tail_cond.main.blocks[1]).tail {
        f.cond = Expr::Val(Value(999_999));
    }
    assert_wf_and_park_parity(&bad_tail_cond, None, "bad_tail_cond");

    let mut sparse_high = Module {
        vars: vec!["x".into(), "y".into()],
        procs: vec![],
        main: recant_mir::ir::Proc {
            borrowed: vec![],
            name: "main".into(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(u32::MAX - 2), Value(u32::MAX)].into()),
                body: vec![Instr::Mem {
                    op: MemOp::Exch,
                    dst: Value(u32::MAX - 1),
                    src: Value(u32::MAX - 2),
                    addr: Expr::Val(Value(u32::MAX)),
                }],
                tail: Link::Ends(vec![Value(u32::MAX - 1), Value(u32::MAX)].into()),
            })],
        },
    };
    assert_wf_and_park_parity(&sparse_high, None, "sparse_high_valid");
    if let Instr::Mem { dst, .. } = &mut Arc::make_mut(&mut sparse_high.main.blocks[0]).body[0] {
        *dst = Value(u32::MAX);
    }
    assert_wf_and_park_parity(&sparse_high, None, "sparse_high_dup");
}

#[test]
fn backward_only_park_faults_and_non_settling_recursion_match_exactly() {
    let mutual_uncall = "\
x y
procedure a
  park x;
  uncall b
procedure b
  x += 1;
  uncall a
procedure main
  call a
";
    let parsed = recant_syntax::contracts::parse(mutual_uncall).expect("parse");
    let (m, map) = lower::lower_contracted(&parsed).expect("lower");
    assert_wf_and_park_parity(&m, Some(&map), "mutual_uncall");

    let non_settling = "\
x y
procedure spin
  if y == 0 then
    park x;
    call spin
  else
    skip
  fi y == 0
procedure main
  call spin
";
    let parsed2 = recant_syntax::contracts::parse(non_settling).expect("parse");
    let (m2, map2) = lower::lower_contracted(&parsed2).expect("lower");
    assert_wf_and_park_parity(&m2, Some(&map2), "non_settling_recursion");

    let mir_bwd_only = r#"
vars x y

proc p
begin(%0, %1)
  %2 := park %0
  end(%2, %1)

proc main
begin(%0, %1)
  (%2, %3) := call p(%0, %1)
  %4 := wake %2
  end(%4, %3)
"#;
    let m3 = parse::parse(mir_bwd_only).expect("parse");
    assert_wf_and_park_parity(&m3, None, "mir_clean_with_park_summary");
    assert_wf_and_park_parity(
        &invert::module(&m3),
        None,
        "mir_clean_with_park_summary_inv",
    );
}
