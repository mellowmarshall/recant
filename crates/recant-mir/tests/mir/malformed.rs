//! The well-formedness check refuses R-MIR that breaks one rule: each case
//! is a lowered example with one mistake, and the check must name it. The
//! unchanged examples pass (tests/programs.rs).

use recant_mir::ir::{Block, Expr, Instr, Label, Link, Module, Region, Value};
use recant_mir::{lower::lower, parse::parse, print::print, wf};
use std::sync::Arc;

fn example(file: &str) -> Module {
    let path = format!(
        "{}/../../spec/lang/examples/{file}",
        env!("CARGO_MANIFEST_DIR")
    );
    let src = std::fs::read_to_string(&path).expect("readable");
    let p = recant_syntax::parse(&src).expect("parses");
    let m = lower(&p).expect("lowers");
    assert!(wf::check(&m).is_ok(), "{file} is well formed");
    m
}

/// A program in Recant syntax, lowered.
fn program(src: &str) -> Module {
    let m = lower(&recant_syntax::parse(src).expect("parses")).expect("lowers");
    assert!(wf::check(&m).is_ok());
    m
}

fn rejects(m: &Module, needle: &str) {
    match wf::check(m) {
        Ok(_) => panic!("accepted, want {needle:?}:\n{}", print(m)),
        Err(es) => {
            let all: Vec<String> = es.iter().map(ToString::to_string).collect();
            assert!(
                all.iter().any(|e| e.contains(needle)),
                "want {needle:?}, got {all:?}"
            );
        }
    }
}

fn main_block(m: &mut Module, b: usize) -> &mut Block {
    Arc::make_mut(&mut m.main.blocks[b])
}

/// The i-th instruction of `main`'s first block, which must be an update.
fn update(m: &mut Module, k: usize) -> (&mut Value, &mut Value, &mut Expr) {
    match &mut main_block(m, 0).body[k] {
        Instr::Update { dst, src, e, .. } => (dst, src, e),
        _ => panic!("an update"),
    }
}

#[test]
fn ssa_and_linearity() {
    let base = example("chacha_quarter_round.rc");
    // a value defined twice
    let mut m = base.clone();
    *update(&mut m, 1).0 = Value(0);
    rejects(&m, "defined twice");
    // a value consumed twice
    let mut m = base.clone();
    let src0 = *update(&mut m, 0).1;
    *update(&mut m, 3).1 = src0;
    rejects(&m, "consumed but not live");
    // an update that reads its own source (R-CHK)
    let mut m = base.clone();
    let (_, src, e) = update(&mut m, 0);
    *e = Expr::Val(*src);
    rejects(&m, "own source");
    // a value never consumed: the tail passes one value twice
    let mut m = base.clone();
    if let Link::Ends(vs) = &mut main_block(&mut m, 0).tail {
        vs.edit(|l| l[0] = l[1]);
    }
    rejects(&m, "never consumed");
    // a link of the wrong width
    let mut m = base;
    if let Link::Ends(vs) = &mut main_block(&mut m, 0).head {
        vs.edit(|l| _ = l.pop());
    }
    rejects(&m, "passes 3 values, not 4");
}

#[test]
fn calls() {
    let mut m = example("dot_product.rc");
    if let Instr::Call { proc, .. } = &mut main_block(&mut m, 0).body[0] {
        *proc = 7;
    }
    rejects(&m, "not in the table");
    let mut m = example("dot_product.rc");
    if let Instr::Call { results, .. } = &mut main_block(&mut m, 0).body[0] {
        results.edit(|l| _ = l.pop());
    }
    rejects(&m, "a call does not pass 8 values");
}

#[test]
fn links() {
    let base = example("sum_loop.rc");
    // two begins: the block after the loop starts as a procedure
    let mut m = base.clone();
    let last = m.main.blocks.len() - 1;
    let vs = main_block(&mut m, last).head.values().to_vec();
    main_block(&mut m, last).head = Link::Ends(vs.into());
    rejects(&m, "2 `begin` links, not one");
    // a jump to a label that lands nowhere
    let mut m = base.clone();
    if let Link::Jump(l, _) = &mut main_block(&mut m, 0).tail {
        *l = Label(99);
    }
    rejects(&m, "L99 lands nowhere");
    rejects(&m, "nothing jumps to L0");
    // a label that lands twice
    let mut m = base.clone();
    let last = m.main.blocks.len() - 1;
    let vs = main_block(&mut m, last).head.values().to_vec();
    main_block(&mut m, last).head = Link::Jump(Label(3), vs.into());
    rejects(&m, "L3 is used twice on the same side");
    // the loop's exit jumps straight back to the top: a fork to a fork
    let mut m = base;
    if let Link::Fork(f) = &mut main_block(&mut m, 1).tail {
        f.labels[1] = Label(1);
    }
    m.main.blocks.remove(2);
    rejects(&m, "L1 links a fork to a fork");
}

#[test]
fn structure() {
    // the loop entered by its back edge, and left back to its top
    let mut m = example("sum_loop.rc");
    if let Link::Jump(l, _) = &mut main_block(&mut m, 0).tail {
        *l = Label(1);
    }
    if let Link::Jump(l, _) = &mut main_block(&mut m, 2).tail {
        *l = Label(0);
    }
    rejects(&m, "back edge comes from outside the loop");
    // an if fork used as a loop exit
    let mut m = example("call_swap.rc");
    if let Link::Fork(f) = &mut Arc::make_mut(&mut m.procs[0].blocks[0]).tail {
        f.region = Region::Loop;
    }
    rejects(&m, "a loop exit outside a loop's body");
    // a join whose arms come from two different ifs
    let two = "x y\nprocedure main\n  if x == 0 then y += 1 else y += 2 fi x == 0;\n  \
               if x == 1 then y += 3 else y += 4 fi x == 1\n";
    let mut m = program(two);
    // blocks: 0 fork, 1 and 2 arms, 3 join and fork, 4 and 5 arms, 6 join;
    // the true arms trade joins
    let exit = |m: &Module, b: usize| m.main.blocks[b].tail.labels()[0];
    let (a, b) = (exit(&m, 1), exit(&m, 4));
    for (blk, l) in [(1, b), (4, a)] {
        if let Link::Jump(x, _) = &mut Arc::make_mut(&mut m.main.blocks[blk]).tail {
            *x = l;
        }
    }
    rejects(&m, "two ways into the block are in different regions");
    // a block nothing reaches
    let mut m = example("shift_rotate.rc");
    let vs: Vec<Value> = (100..103).map(Value).collect();
    m.main.blocks.push(Arc::new(Block {
        head: Link::Jump(Label(50), vs.clone().into()),
        body: Vec::new(),
        tail: Link::Jump(Label(50), vs.into()),
    }));
    rejects(&m, "not reached from `begin`");
}

/// Trade the targets of the tails that jump to `a` and to `b`.
fn trade(m: &mut Module, a: u32, b: u32) {
    let mut n = 0;
    for blk in m.main.blocks.iter_mut().map(Arc::make_mut) {
        if let Link::Jump(l, _) = &mut blk.tail {
            if *l == Label(a) {
                *l = Label(b);
                n += 1;
            } else if *l == Label(b) {
                *l = Label(a);
                n += 1;
            }
        }
    }
    assert_eq!(n, 2, "a jump to L{a} and one to L{b}");
}

#[test]
fn loops_and_ifs_keep_their_shape() {
    // labels: the loop's L0 (in), L1 (back), L2 (out), L3 (return part);
    // the if's L4, L5 (arms), L6, L7 (join)
    let src = "x y\nprocedure main\n  from x == 0 do\n    \
               if y == 0 then x += 1 else x += 2 fi y == 0\n  \
               loop skip until x == 3\n";
    // the then-arm jumps back to the loop's top from inside the if
    let mut m = program(src);
    trade(&mut m, 6, 1);
    rejects(&m, "back edge comes from outside the loop's return part");
    // the arms land on each other's labels
    let mut m = program(src);
    trade(&mut m, 6, 7);
    rejects(&m, "an if join reached other than by the arms of one fork");
}

/// A loop with no exit, and a loop with two, would spend no budget on
/// some returns to the top (so a run might not end, and a backward run
/// would not undo a forward one): the check refuses both.
#[test]
fn a_loop_has_one_exit() {
    let none = "vars x\n\nproc main\nbegin(%0)\n  -> L0(%0)\n\
                L0 L1 (%1) <- loop (%1 == 0)\n  %2 := %1 += 1\n  -> L1(%2)\n\
                L9(%9) <-\n  end(%9)\n";
    let m = parse(none).expect("reads");
    rejects(&m, "back edge comes from outside the loop's return part");
    let two = "vars x\n\nproc main\nbegin(%0)\n  -> L0(%0)\n\
               L0 L1 (%1) <- loop (%1 == 0)\n  %2 := %1 += 1\n  loop (%2 == 3) -> L2 L3 (%2)\n\
               L3(%3) <-\n  loop (%3 == 77) -> L4 L5 (%3)\n\
               L5(%4) <-\n  -> L1(%4)\n\
               L2(%5) <-\n  end(%5)\n\
               L4(%6) <-\n  -> L6(%6)\n\
               L6 L7 (%7) <- loop (%7 == 2)\n  %8 := %7 += 1\n  -> L7(%8)\n";
    let m = parse(two).expect("reads");
    rejects(&m, "a loop exit outside a loop's body");
}

/// Value and label numbers read only in the printed (decimal) form.
#[test]
fn numbers_read_as_printed() {
    let text = "vars x\n\nproc main\nbegin(%0x0)\n  end(%0x0)\n";
    let e = parse(text).expect_err("refused");
    assert!(e.msg.contains("is not a value"), "{e}");
}

/// A run of values (#2074) reads as its values; a run that is backward,
/// shorter than the printed form's or longer than the store is refused.
#[test]
fn runs_read_as_printed() {
    let vars = "vars a b c d e f g h i\n\nproc main\n";
    let text = format!("{vars}begin(%0..%7, %9)\n  %10 := %9 += 1\n  end(%0..%7, %10)\n");
    let m = parse(&text).expect("reads");
    assert_eq!(m.main.blocks[0].head.values().len(), 9);
    assert!(wf::check(&m).is_ok());
    assert_eq!(print(&m), text);
    for bad in ["%7..%0", "%0..%6", "%0..%9"] {
        let text = format!("{vars}begin({bad})\n  end({bad})\n");
        let e = parse(&text).expect_err("refused");
        assert!(e.msg.contains("is not a run of values"), "{bad}: {e}");
    }
    let top = "vars a\n\nproc main\nbegin(%4294967295)\n  end(%4294967295)\n";
    assert_eq!(print(&parse(top).expect("reads")), top);
}

#[test]
fn duplicate_value_in_block_head_rejected_by_dense_block_lin() {
    let empty_dup = r#"
vars a b

proc main
begin(%0, %0)
  end(%0, %0)
"#;
    let m = parse(empty_dup).expect("parse");
    let full = wf::check(&m).expect_err("empty duplicate head rejected");
    let links = wf::check_links(&m).expect_err("empty duplicate head links rejected");
    assert_eq!(full, links);
    assert!(full.iter().any(|e| e.msg.contains("%0 is defined twice")));
    assert!(
        full.iter()
            .any(|e| e.msg.contains("%0 is consumed but not live"))
    );

    let body_dup = r#"
vars a b c

proc main
begin(%0, %1, %0)
  %2 := %1 += 1
  end(%0, %2, %0)
"#;
    let m2 = parse(body_dup).expect("parse");
    let full2 = wf::check(&m2).expect_err("body duplicate head rejected");
    let links2 = wf::check_links(&m2).expect_err("body duplicate head links rejected");
    assert_eq!(full2, links2);
    assert!(full2.iter().any(|e| e.msg.contains("%0 is defined twice")));
    assert!(
        full2
            .iter()
            .any(|e| e.msg.contains("%0 is consumed but not live"))
    );

    let sparse_dup = r#"
vars a b c

proc main
begin(%4294967294, %500000, %4294967294)
  %500001 := %500000 += 1
  end(%4294967294, %500001, %4294967294)
"#;
    let m3 = parse(sparse_dup).expect("parse");
    let full3 = wf::check(&m3).expect_err("sparse duplicate head rejected");
    let links3 = wf::check_links(&m3).expect_err("sparse duplicate head links rejected");
    assert_eq!(full3, links3);
    assert!(
        full3
            .iter()
            .any(|e| e.msg.contains("%4294967294 is defined twice"))
    );

    let mixed_unconsumed = r#"
vars a b c

proc main
begin(%10, %11, %500000)
  %12 := %10 += 1
  end(%12, %12, %12)
"#;
    let m4 = parse(mixed_unconsumed).expect("parse");
    let full4 = wf::check(&m4).expect_err("unconsumed dense+sparse rejected");
    let links4 = wf::check_links(&m4).expect_err("unconsumed dense+sparse links rejected");
    assert_eq!(full4, links4);
    let left: Vec<&str> = full4
        .iter()
        .map(|e| e.msg.as_str())
        .filter(|msg| msg.contains("is never consumed"))
        .collect();
    assert_eq!(left, ["%11 is never consumed", "%500000 is never consumed"]);
}
