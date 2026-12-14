use crate::support::all_examples;
use recant_ast::diag::Code;
use recant_mir::ir::{Block, Dir, Expr, Fork, Instr, Link, Module, Proc, UpdateOp, Value, Values};
use recant_mir::{invert, lower, park, parse, wf};
use std::collections::HashMap;
use std::sync::Arc;

fn remap_expr(e: &Expr, f: &mut impl FnMut(Value) -> Value) -> Expr {
    match e {
        Expr::Lit(n) => Expr::Lit(*n),
        Expr::Val(v) => Expr::Val(f(*v)),
        Expr::Bin(op, a, b) => {
            Expr::Bin(*op, Box::new(remap_expr(a, f)), Box::new(remap_expr(b, f)))
        }
        Expr::Not(a) => Expr::Not(Box::new(remap_expr(a, f))),
        Expr::Shift(op, a, k) => Expr::Shift(*op, Box::new(remap_expr(a, f)), *k),
        Expr::Wide(lane, args) => {
            Expr::Wide(*lane, Box::new(args.each_ref().map(|a| remap_expr(a, f))))
        }
    }
}

fn remap_link(l: &Link, f: &mut impl FnMut(Value) -> Value) -> Link {
    match l {
        Link::Ends(vs) => Link::Ends(vs.iter().map(&mut *f).collect()),
        Link::Jump(lbl, vs) => Link::Jump(*lbl, vs.iter().map(&mut *f).collect()),
        Link::Fork(fork) => Link::Fork(Fork {
            region: fork.region,
            cond: remap_expr(&fork.cond, f),
            labels: fork.labels,
            values: fork.values.iter().map(&mut *f).collect(),
        }),
    }
}

fn remap_block(b: &Block, f: &mut impl FnMut(Value) -> Value) -> Block {
    let head = remap_link(&b.head, f);
    let body = b
        .body
        .iter()
        .map(|ins| match ins {
            Instr::Update { op, dst, src, e } => Instr::Update {
                op: *op,
                dst: f(*dst),
                src: f(*src),
                e: remap_expr(e, f),
            },
            Instr::Swap { dst, src } => Instr::Swap {
                dst: (f(dst.0), f(dst.1)),
                src: (f(src.0), f(src.1)),
            },
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => Instr::Call {
                dir: *dir,
                proc: *proc,
                args: args.iter().map(&mut *f).collect(),
                results: results.iter().map(&mut *f).collect(),
            },
            Instr::Mem { op, dst, src, addr } => Instr::Mem {
                op: *op,
                dst: f(*dst),
                src: f(*src),
                addr: remap_expr(addr, f),
            },
            Instr::Flag { op, dst, src } => Instr::Flag {
                op: *op,
                dst: f(*dst),
                src: f(*src),
            },
        })
        .collect();
    let tail = remap_link(&b.tail, f);
    Block { head, body, tail }
}

fn remap_proc(p: &Proc, mut f: impl FnMut(Value) -> Value) -> Proc {
    Proc {
        borrowed: p.borrowed.clone(),
        name: p.name.clone(),
        blocks: p
            .blocks
            .iter()
            .map(|b| Arc::new(remap_block(b, &mut f)))
            .collect(),
    }
}

fn remap_module(m: &Module, mut f: impl FnMut(Value) -> Value) -> Module {
    Module {
        vars: m.vars.clone(),
        procs: m.procs.iter().map(|p| remap_proc(p, &mut f)).collect(),
        main: remap_proc(&m.main, &mut f),
    }
}

fn assert_park_parity_once(base: &Module, other: &Module, label: &str) {
    let cb = wf::check(base).unwrap_or_else(|e| panic!("{label}: base wf: {e:?}"));
    let co = wf::check(other).unwrap_or_else(|e| panic!("{label}: other wf: {e:?}"));
    assert_eq!(park::check(&cb), park::check(&co), "{label}: check");
    let (sb, mb) = park::summaries(&cb);
    let (so, mo) = park::summaries(&co);
    assert_eq!(sb, so, "{label}: summaries");
    assert_eq!(mb, mo, "{label}: moved");
    assert_eq!(park::mirror(&cb), park::mirror(&co), "{label}: mirror");
    assert_eq!(
        park::trace_main(&cb),
        park::trace_main(&co),
        "{label}: trace_main"
    );
    assert_eq!(
        park::barriers_main(&cb),
        park::barriers_main(&co),
        "{label}: barriers_main"
    );
    for p in 0..base.procs.len() {
        assert_eq!(
            park::check_proc_with_sums(&cb, p, &sb),
            park::check_proc_with_sums(&co, p, &so),
            "{label}: proc {p}"
        );
    }
    assert_eq!(
        park::main_barriers_with_sums(&cb, &sb),
        park::main_barriers_with_sums(&co, &so),
        "{label}: main_barriers_with_sums"
    );
}

fn assert_park_parity(base: &Module, other: &Module, label: &str) {
    assert_park_parity_once(base, other, label);
    assert_park_parity_once(
        &invert::module(base),
        &invert::module(other),
        &format!("{label} (inverted)"),
    );
}

fn lower_src(src: &str) -> Module {
    let parsed = recant_syntax::contracts::parse(src).expect("parse");
    lower::lower_contracted(&parsed).expect("lower").0
}

fn sparse_variants(m: &Module) -> Vec<(&'static str, Module)> {
    let descending = remap_module(m, |v| Value(u32::MAX - v.0));
    let strided = remap_module(m, |v| {
        Value(v.0.wrapping_mul(1_000_003).wrapping_add(u32::MAX - 17))
    });
    let mixed = remap_module(m, |v| {
        if v.0 % 3 == 0 {
            Value(u32::MAX - 3 - v.0)
        } else {
            Value(500_000 + v.0)
        }
    });
    let wrapped = remap_module(m, |v| Value((u32::MAX - 2).wrapping_add(v.0)));
    vec![
        ("descending_u32_max", descending),
        ("strided_wrap", strided),
        ("mixed_dense_sparse", mixed),
        ("wrap_u32_max_boundary", wrapped),
    ]
}

#[test]
fn sparse_non_monotonic_and_large_value_ids_preserve_exact_park_results() {
    let programs = [
        (
            "clean_park_call_loop_borrow",
            "u32 c\nu32 x\nu32 y\nu32 z\n\
procedure bump(&u32 r, &mut u32 w) w += r\n\
procedure toggle(u32 a) park a; y += 1; wake a\n\
procedure main\n\
  call bump(&c, &mut x); call toggle(x);\n\
  if c == 0 then park z; call bump(&c, &mut y); wake z\n\
  else park z; y += 2; wake z fi c == 0;\n\
  from y == 0 do y += 1; park x; z += 1; wake x\n\
  loop z += 2 until y == 3; uncall toggle(x)\n",
            false,
        ),
        (
            "multi_fault_ordering",
            "u32 a\nu32 b\nu32 c\n\
procedure bad_borrow(u32 p, &mut u32 q) p += 1; q += p\n\
procedure bad_wake(u32 p) wake p\n\
procedure main\n\
  park a; a += b; b += a;\n\
  call bad_borrow(a, &mut c); call bad_wake(b);\n\
  if b == 0 then park c else b += 1 fi a == 0;\n\
  from c == 0 do c += 1 loop park b until c == 2; wakez a\n",
            true,
        ),
    ];
    for (name, src, inject_borrow) in programs {
        let mut base = lower_src(src);
        if inject_borrow {
            base.procs[0].borrowed.push(0);
        }
        for (variant, remapped) in sparse_variants(&base) {
            assert_park_parity(&base, &remapped, &format!("{name}/{variant}"));
        }
    }

    let targets = [
        "park_wake.rc",
        "call_park.rc",
        "burn.rc",
        "park_stops.rc",
        "park_cross.rc",
        "parked_bounds.rc",
        "pid_struct.rc",
    ];
    let mut matched = 0usize;
    for ex in all_examples() {
        if !targets.contains(&ex.file.as_str()) {
            continue;
        }
        matched += 1;
        let parsed = recant_syntax::contracts::parse_file(&ex.path, &ex.src).expect("parse");
        let (base, _) = lower::lower_contracted(&parsed).expect("lower");
        for (variant, remapped) in sparse_variants(&base) {
            assert_park_parity(&base, &remapped, &format!("{}/{variant}", ex.file));
        }
    }
    assert_eq!(matched, targets.len());
}

#[test]
fn empty_blocks_preserve_keep_borrow_origin_writes_and_fork_checks() {
    let mir = r#"
vars x y

proc swap_then_empty
begin(%0, %1)
  -> L0(%1, %0)
L0(%2, %3) <-
  end(%2, %3)

proc bad_borrower borrows 0
begin(%0, %1)
  (%2, %3) := call swap_then_empty(%0, %1)
  end(%2, %3)

proc main
begin(%0, %1)
  (%2, %3) := call bad_borrower(%0, %1)
  end(%2, %3)
"#;
    let base = parse::parse(mir).expect("parse");
    let c = wf::check(&base).expect("wf");
    let faults = park::check(&c).expect_err("must reject borrow mutation through empty block");
    assert!(
        faults.iter().any(|f| f.code == Code::BorrowMutation),
        "{faults:#?}"
    );
    for (variant, remapped) in sparse_variants(&base) {
        assert_park_parity(&base, &remapped, &format!("empty_origin_write/{variant}"));
    }

    let empty_fork = r#"
vars a b

proc main
begin(%0, %1)
  %2 := park %0
  -> L0(%2, %1)
L0(%3, %4) <-
  if (%3 == 0) -> L1 L2 (%3, %4)
L1(%5, %6) <-
  -> L3(%5, %6)
L2(%7, %8) <-
  -> L4(%7, %8)
L3 L4 (%9, %10) <- if (%9 == 0)
  %11 := wake %9
  end(%11, %10)
"#;
    let fork_mod = parse::parse(empty_fork).expect("parse");
    let fc = wf::check(&fork_mod).expect("wf");
    let ff = park::check(&fc).expect_err("parked read in empty fork block");
    assert_eq!(ff.len(), 2, "{ff:#?}");
    assert!(ff.iter().all(|f| f.code == Code::ParkedAccess));
    for (variant, remapped) in sparse_variants(&fork_mod) {
        assert_park_parity(&fork_mod, &remapped, &format!("empty_fork/{variant}"));
    }

    let mut wide_cond = Expr::Val(Value(3));
    for _ in 0..10 {
        wide_cond = Expr::Bin(
            recant_mir::ir::BinOp::Xor,
            Box::new(wide_cond),
            Box::new(Expr::Val(Value(4))),
        );
    }
    let mut wide_fork_mod = fork_mod.clone();
    if let Link::Fork(f) = &mut Arc::make_mut(&mut wide_fork_mod.main.blocks[1]).tail {
        f.cond = wide_cond;
    }
    if let Link::Fork(f) = &mut Arc::make_mut(&mut wide_fork_mod.main.blocks[4]).head {
        f.cond = Expr::Lit(0);
    }
    let wfc = wf::check(&wide_fork_mod).expect("wf");
    let wff = park::check(&wfc).expect_err("parked read in wide empty fork");
    assert_eq!(wff.len(), 1, "{wff:#?}");
    assert_eq!(wff[0].code, Code::ParkedAccess);
    for (variant, remapped) in sparse_variants(&wide_fork_mod) {
        assert_park_parity(
            &wide_fork_mod,
            &remapped,
            &format!("wide_empty_fork/{variant}"),
        );
    }

    let empty_store = Module {
        vars: vec![],
        procs: vec![],
        main: Proc {
            borrowed: vec![],
            name: "main".into(),
            blocks: vec![Arc::new(Block {
                head: Link::Ends(Values::new()),
                body: vec![],
                tail: Link::Ends(Values::new()),
            })],
        },
    };
    let ec = wf::check(&empty_store).expect("empty store wf");
    park::check(&ec).expect("empty store clean");
    let tr = park::trace_main(&ec).expect("empty store trace");
    assert_eq!(tr.blocks, vec![Some(vec![vec![]])]);
    let (_, bar) = park::barriers_main(&ec).expect("empty store barriers");
    assert_eq!(bar, vec![Some(vec![vec![], vec![]])]);
}

#[test]
fn backward_head_differs_from_forward_head_across_updates_and_calls() {
    let mut main_blocks = Vec::new();
    let head0: Vec<Value> = (0..12).map(Value).collect();
    let mut body0 = Vec::new();
    let mut cur = head0.clone();
    let mut next_id = 12u32;
    for slot in 0..4 {
        let dst = Value(u32::MAX - 20 - slot as u32);
        body0.push(Instr::Update {
            op: UpdateOp::Add,
            dst,
            src: cur[slot],
            e: Expr::Val(cur[11]),
        });
        cur[slot] = dst;
    }
    for step in 0..3 {
        let base = if step == 1 { u32::MAX - 200 } else { next_id };
        if step != 1 {
            next_id += 12;
        }
        let results: Vec<Value> = (0..12).map(|k| Value(base + k)).collect();
        body0.push(Instr::Call {
            dir: if step == 1 {
                Dir::Backward
            } else {
                Dir::Forward
            },
            proc: 0,
            args: cur.clone().into(),
            results: results.clone().into(),
        });
        cur = results;
        let dst = Value(u32::MAX - 40 - step as u32);
        body0.push(Instr::Update {
            op: UpdateOp::Xor,
            dst,
            src: cur[0],
            e: Expr::Lit(1),
        });
        cur[0] = dst;
    }
    main_blocks.push(Arc::new(Block {
        head: Link::Ends(head0.into()),
        body: body0,
        tail: Link::Ends(cur.into()),
    }));

    let callee_head: Vec<Value> = (100..112).map(Value).collect();
    let callee = Proc {
        borrowed: vec![11],
        name: "callee".into(),
        blocks: vec![Arc::new(Block {
            head: Link::Ends(callee_head.clone().into()),
            body: vec![Instr::Update {
                op: UpdateOp::Add,
                dst: Value(500),
                src: callee_head[0],
                e: Expr::Val(callee_head[11]),
            }],
            tail: Link::Ends({
                let mut t = callee_head;
                t[0] = Value(500);
                t.into()
            }),
        })],
    };

    let m = Module {
        vars: (0..12).map(|i| format!("v{i}")).collect(),
        procs: vec![callee],
        main: Proc {
            borrowed: vec![],
            name: "main".into(),
            blocks: main_blocks,
        },
    };
    let dense = {
        let mut next = 0u32;
        let mut map = HashMap::new();
        remap_module(&m, |v| {
            *map.entry(v).or_insert_with(|| {
                let id = next;
                next += 1;
                Value(id)
            })
        })
    };
    assert_park_parity(&dense, &m, "backward_head_multi_call");
    for (variant, remapped) in sparse_variants(&dense) {
        assert_park_parity(&dense, &remapped, &format!("backward_head/{variant}"));
    }
}

#[test]
fn local_recheck_with_sparse_and_large_value_ids_matches_whole_check() {
    let base = lower_src(
        "\
u32 a
u32 b
u32 c
procedure step(&u32 r, &mut u32 w)
  w += r
procedure main
  call step(&a, &mut b);
  if a == 0 then
    park c;
    b += 1;
    wake c
  else
    park c;
    b += 2;
    wake c
  fi a == 0;
  uncall step(&a, &mut b)
",
    );
    let kept = wf::check(&base).expect("wf").kept();
    let target_block = base
        .main
        .blocks
        .iter()
        .position(|b| !b.body.is_empty())
        .expect("non-empty block");
    let mut cand = base.clone();
    let mut map = HashMap::new();
    let mut cursor = u32::MAX - 3;
    let renamed = remap_block(&cand.main.blocks[target_block], &mut |v| {
        *map.entry(v).or_insert_with(|| {
            let out = Value(cursor);
            cursor = cursor.wrapping_sub(17_001);
            out
        })
    });
    cand.main.blocks[target_block] = Arc::new(renamed);

    let (local_res, path) = kept.recheck(&cand, None);
    assert_eq!(path, wf::Path::Local(1));
    let local_checked = local_res.expect("local recheck passes");
    let whole_checked = wf::check(&cand).expect("whole check passes");
    let base_checked = wf::check(&base).expect("base check");

    assert_eq!(park::check(&local_checked), park::check(&whole_checked));
    assert_eq!(park::check(&local_checked), park::check(&base_checked));
    assert_eq!(
        park::summaries(&local_checked),
        park::summaries(&whole_checked)
    );
    assert_eq!(
        park::trace_main(&local_checked),
        park::trace_main(&whole_checked)
    );
    assert_eq!(
        park::barriers_main(&local_checked),
        park::barriers_main(&whole_checked)
    );
    let sums = park::summaries(&local_checked).0;
    assert_eq!(
        park::main_barriers_with_sums(&local_checked, &sums),
        park::main_barriers_with_sums(&base_checked, &sums)
    );
    assert_eq!(
        park::check_proc_with_sums(&local_checked, 0, &sums),
        park::check_proc_with_sums(&base_checked, 0, &sums)
    );
}
