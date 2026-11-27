//! What the encoders refuse, on the real programs, without the solver:
//! loops and recursion. The expected answer comes from another reading of
//! each program: for the examples, the source syntax (a `from` loop, a
//! cycle of calls); for the lifted functions, the LLVM IR's control flow
//! (a cycle), read by `recant_smt::llvm_ir`, never from the R-MIR form the
//! encoder reads.

use crate::support::{LIFTED_FUNCTIONS, LIFTED_LOOPS, demangled, examples, ir, lifted, targets};
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::llvm_bv::LlvmError;
use recant_smt::llvm_ir;
use recant_smt::llvm_walk;
use recant_smt::rmir::{EncodeError, encode};
use recant_smt::smtlib::{Script, Sort};
use recant_syntax::ast::{Program, Stmt, StmtKind};
use std::collections::HashSet;

/// What the source says of a procedure: it loops, it recurses, or neither.
#[derive(Debug, PartialEq, Eq)]
enum Shape {
    Loop,
    Recursion,
    Straight,
}

fn calls(body: &[Stmt], out: &mut Vec<String>, looped: &mut bool) {
    for s in body {
        match &s.kind {
            StmtKind::Call(p) | StmtKind::Uncall(p) => out.push(p.text.clone()),
            StmtKind::If { t, f, .. } => {
                calls(t, out, looped);
                calls(f, out, looped);
            }
            StmtKind::Loop { b, r, .. } => {
                *looped = true;
                calls(b, out, looped);
                calls(r, out, looped);
            }
            _ => {}
        }
    }
}

/// The shape of `name` in `p`, following its calls depth first, as the
/// encoder inlines them: the first loop or repeated call found decides, a
/// procedure's own loop before its calls.
fn shape(p: &Program, name: &str, stack: &mut Vec<String>) -> Shape {
    if stack.iter().any(|s| s == name) {
        return Shape::Recursion;
    }
    let proc = p
        .procs
        .iter()
        .find(|q| q.name.text == name)
        .expect("a procedure");
    let (mut callees, mut looped) = (Vec::new(), false);
    calls(&proc.body, &mut callees, &mut looped);
    // the encoder looks for a loop in the procedure before it inlines a call
    if looped {
        return Shape::Loop;
    }
    stack.push(name.to_string());
    let mut out = Shape::Straight;
    for c in callees {
        match shape(p, &c, stack) {
            Shape::Straight => {}
            s => {
                out = s;
                break;
            }
        }
    }
    stack.pop();
    out
}

#[test]
fn examples_with_loops_or_recursion_are_refused_and_the_rest_encode() {
    let mut seen = HashSet::new();
    for ex in examples() {
        let c = wf::check(&ex.module).expect("checked");
        for (name, target) in targets(&c) {
            let mut s = Script::new();
            let x: Vec<String> = (0..ex.module.vars.len())
                .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
                .collect();
            let got = encode(&mut s, &c, target, Dir::Forward, &x);
            let want = shape(&ex.program, &name, &mut Vec::new());
            let what = format!("{} {name}", ex.file);
            match (&want, &got) {
                (Shape::Straight, Ok(_)) => {}
                (Shape::Loop, Err(EncodeError::Loop { .. }))
                | (Shape::Recursion, Err(EncodeError::Recursion { .. })) => {
                    let msg = got
                        .as_ref()
                        .err()
                        .map(ToString::to_string)
                        .unwrap_or_default();
                    assert!(msg.contains("does not unroll"), "{what}: {msg}");
                }
                _ => panic!("{what}: the source says {want:?}, the encoder gives {got:?}"),
            }
            seen.insert(want == Shape::Straight);
        }
    }
    assert_eq!(seen.len(), 2, "both encoded and refused procedures occur");
}

#[test]
fn lifted_loops_are_refused_where_the_llvm_control_flow_has_a_cycle() {
    let smt_gated = llvm_ir::gate(ir::ir_host()).expect("gate");
    let (mut looped, mut straight) = (0, 0);
    for (sym, l) in lifted() {
        let what = demangled(&sym);
        let f = llvm_ir::read_gated(&smt_gated, &sym).unwrap_or_else(|e| panic!("{what}: {e}"));
        let cyclic = match llvm_walk::encode(&mut Script::new(), &f, "p") {
            Ok(_) => false,
            Err(LlvmError::Loop(_)) => true,
            Err(e) => panic!("{what}: the LLVM reading fails: {e}"),
        };
        let c = l.checked().expect("checked");
        let mut s = Script::new();
        let x: Vec<String> = (0..l.module.vars.len())
            .map(|i| s.declare(&format!("x{i}"), Sort::Bv(32)))
            .collect();
        let got = encode(&mut s, &c, recant_smt::rmir::Target::Main, Dir::Forward, &x);
        match (cyclic, &got) {
            (true, Err(EncodeError::Loop { .. })) => looped += 1,
            (false, Ok(_)) => straight += 1,
            _ => panic!("{what}: the IR has a cycle: {cyclic}; the encoder gives {got:?}"),
        }
    }
    assert!(
        looped >= 1 && straight >= 1,
        "{looped} loops, {straight} loop-free"
    );
}

/// A certificate's text does not depend on hash order: building each lift
/// query twice gives the same text (every map has its own random seed).
fn check_lift_queries_repeat(step: usize, expect_all: bool) {
    let smt_gated = llvm_ir::gate(ir::ir_host()).expect("gate");
    let mut built = 0;
    for (i, (sym, l)) in lifted().into_iter().enumerate() {
        if i % step != 0 {
            continue;
        }
        let f = llvm_ir::read_gated(&smt_gated, &sym).expect("read");
        let c = l.checked().expect("checked");
        let make = || recant_smt::cert_lift::lift(&f, &c, &recant_smt::cert_lift::Io::of(&l), &sym);
        if let (Ok(a), Ok(b)) = (make(), make()) {
            assert_eq!(a.query, b.query, "{}", demangled(&sym));
            built += 1;
        }
    }
    if expect_all {
        assert_eq!(
            built,
            LIFTED_FUNCTIONS - LIFTED_LOOPS,
            "loop-free lifted functions"
        );
    } else {
        assert!(built >= 4, "sample loop-free lifted functions: {built}");
    }
}

#[test]
fn lift_queries_sample_are_the_same_on_every_build() {
    check_lift_queries_repeat(5, false);
}

#[test]
#[ignore = "tier2"]
fn tier2_lift_queries_are_the_same_on_every_build() {
    let _budget = recant_meter_budgets::budget!();
    check_lift_queries_repeat(1, true);
}
