#![doc = "Construct each negative query from the same guarded relation as the corresponding proof."]

use super::{COST, Law, Obligation, fifo};
use std::collections::BTreeMap;
use std::fmt::Write;

pub(super) fn emit(law: Law, n: usize, w: usize) -> Obligation {
    let (id, fault) = law.labels();
    let mut inputs = BTreeMap::new();
    let mut bindings = String::new();
    let mut queue = |prefix| {
        let mut fields = vec![
            format!("{prefix}_head"),
            format!("{prefix}_tail"),
            format!("{prefix}_len"),
        ];
        fields.extend((0..n).map(|i| format!("{prefix}_b{i}")));
        for (i, name) in fields.iter().enumerate() {
            inputs.insert(name.clone(), if i < 3 { 4 } else { w });
        }
        write!(bindings, " ({prefix} {})", fifo::pack(fields.into_iter())).unwrap();
    };
    if law != Law::Optical {
        queue("q");
    }
    if matches!(law, Law::Disjoint | Law::Isolation | Law::Commit) {
        queue("p");
    }
    let words: &[&str] = match law {
        Law::Optical => &["SyncWire", "HybridBond", "SerDes", "OpticalWdm", "c_eoe"],
        Law::Commit => &["channel_q", "channel_p"],
        Law::Disjoint | Law::Isolation => &["x", "y"],
        Law::Narrow => &["x", "bits"],
        Law::Single => &[],
        _ => &["x"],
    };
    inputs.extend(words.iter().map(|&name| (name.to_owned(), w)));
    if matches!(law, Law::Disjoint | Law::Isolation) {
        for name in ["a", "b", "op_a"] {
            inputs.insert(name.into(), 4);
        }
        if law == Law::Disjoint {
            inputs.insert("op_b".into(), 4);
        }
    }
    let mut header =
        format!("(set-logic QF_BV)\n; {id} N={n} W={w}\n(define-sort W () (_ BitVec {w}))\n");
    if law == Law::Optical {
        writeln!(header, "; {COST}").unwrap();
    }
    for (name, bits) in &inputs {
        writeln!(header, "(declare-fun {name} () (_ BitVec {bits}))").unwrap();
    }
    let assertion = |expr: &str| {
        if bindings.is_empty() {
            format!("(assert {expr})\n")
        } else {
            format!("(assert (let ({bindings}) {expr}))\n")
        }
    };
    let build = |mutated: bool| {
        let mut script = header.clone();
        if mutated {
            writeln!(
                script,
                "; Fault: {fault}\n(set-option :produce-models true)"
            )
            .unwrap();
        }
        if law != Law::Optical {
            script.push_str(&fifo::definitions(n, w, mutated.then_some(law)));
        }
        if matches!(law, Law::Disjoint | Law::Isolation) {
            script.push_str(&fifo::regions(n, w, mutated && law == Law::Isolation));
        }
        let (guard, claim) = relation(law, w, mutated);
        script.push_str(&assertion(&guard));
        let premises = format!("{script}(check-sat)\n");
        script.push_str(&assertion(&format!("(not {claim})")));
        script.push_str("(check-sat)\n");
        if mutated {
            script.push_str("(get-model)\n");
        }
        (premises, script)
    };
    let (premises, theorem) = build(false);
    let (_, mutant) = build(true);
    Obligation {
        id,
        fault,
        premises,
        theorem,
        mutant,
        law,
        inputs,
    }
}

fn relation(law: Law, w: usize, faulty: bool) -> (String, String) {
    use Law::*;
    let zero = format!("(_ bv0 {w})");
    let clean = format!("(= x {zero})");
    let relax = |guard: &str| {
        if faulty {
            "true".to_owned()
        } else {
            guard.to_owned()
        }
    };
    match law {
        Send | Recv | Unsend | Unrecv => {
            let push = matches!(law, Send | Unrecv);
            let guard = if push {
                "(and (wf q) (space q))".into()
            } else {
                format!(
                    "(and (wf q) (data q) {})",
                    if law == Recv { relax(&clean) } else { clean }
                )
            };
            let (first, second) = match law {
                Send => ("(send q x)", "(unsend (fifo mid))"),
                Recv => ("(recv q)", "(unrecv (fifo mid) (reg mid))"),
                Unsend => ("(unsend q)", "(send (fifo mid) (reg mid))"),
                Unrecv => ("(unrecv q x)", "(recv (fifo mid))"),
                _ => unreachable!(),
            };
            let mid_guard = if push {
                format!("(and (data (fifo mid)) (= (reg mid) {zero}))")
            } else {
                "(space (fifo mid))".into()
            };
            (
                guard,
                format!(
                    "(let ((mid {first}))
    (and (wf (fifo mid)) {mid_guard} (= {second} (concat q x))))"
                ),
            )
        }
        EmptySlots | Narrow => {
            let guard = if law == Narrow {
                format!(
                    "(and (wf q) (bvugt bits {zero}) (bvult bits (_ bv{w} {w}))
    (narrow q bits) {})",
                    relax("(fits x bits)")
                )
            } else {
                "(wf q)".into()
            };
            let check = |post: &str| {
                if law == Narrow {
                    format!("(narrow {post} bits)")
                } else {
                    format!("(wf {post})")
                }
            };
            let pushes = ["(fifo (send q x))", "(fifo (unrecv q x))"]
                .map(check)
                .join(" ");
            let mut pops = ["(fifo (recv q))", "(fifo (unsend q))", "(commit q)"]
                .map(check)
                .join(" ");
            if law == Narrow {
                pops.push_str(" (fits (reg (recv q)) bits) (fits (reg (unsend q)) bits)");
            }
            (
                guard,
                format!("(and (=> (space q) (and {pushes})) (=> (data q) (and {pops})))"),
            )
        }
        Concurrent => (
            format!(
                "(and (wf q) (data q) {})",
                if faulty {
                    "(distinct x (at q (head q)))"
                } else {
                    "(space q)"
                }
            ),
            format!(
                "(let ((s (send q x)) (r (recv q)))
    (let ((sr (recv (fifo s))) (rs (send (fifo r) x)))
      (and (wf (fifo s)) (wf (fifo r)) (wf (fifo sr)) (wf (fifo rs))
           (= (fifo sr) (fifo rs)) (= (reg sr) (reg r))
           (= (reg s) {zero}) (= (reg rs) {zero}))))"
            ),
        ),
        Single => (
            "(wf q)".into(),
            format!("(not (and (data q) {}))", relax("(space q)")),
        ),
        Disjoint | Isolation => {
            let s = "(concat (concat q x) (concat p y))";
            let mut guard = format!(
                "(let ((s {s}))
    (and (wf q) (wf p) (bvule a #x1) (bvule b #x1) (ready (select_lane s a) op_a)"
            );
            let claim = if law == Disjoint {
                write!(
                    guard,
                    " (bvule op_a #x4) (bvule op_b #x4) (ready (select_lane s b) op_b) {}",
                    relax("(distinct a b)")
                )
                .unwrap();
                "(= (step (step s a op_a) b op_b) (step (step s b op_b) a op_a))"
            } else {
                guard.push_str(" (distinct a b)");
                "(= (select_lane (step s a op_a) b) (select_lane s b))"
            };
            (guard + "))", format!("(let ((s {s})) {claim})"))
        }
        Commit => {
            let receipts = if faulty {
                "(= channel_q channel_p)"
            } else {
                "(= (concat channel_q (at q (head q))) (concat channel_p (at p (head p))))"
            };
            (
                "(and (wf q) (wf p) (data q) (data p))".into(),
                format!(
                    "(let ((partner (put q (head q) (tail q) (len q) (head q)
                        (bvxor (at q (head q)) (_ bv1 {w})))))
    (and (wf partner) (distinct q partner) (= (commit q) (commit partner))
         (=> (and (= (commit q) (commit p)) {receipts})
             (= (concat channel_q q) (concat channel_p p)))))"
                ),
            )
        }
        Optical => {
            let mut guard = format!("(and (bvugt c_eoe {zero})");
            let mut claim = "(and".to_owned();
            for link in ["SyncWire", "HybridBond", "SerDes"] {
                let cost = if faulty && link == "SerDes" {
                    &zero
                } else {
                    "c_eoe"
                };
                write!(guard, " (bvule OpticalWdm {link})").unwrap();
                let total =
                    format!("(bvadd ((_ zero_extend 1) {link}) ((_ zero_extend 1) {cost}))");
                write!(
                    claim,
                    "\n    (bvugt {total} ((_ zero_extend 1) OpticalWdm))"
                )
                .unwrap();
            }
            (guard + ")", claim + ")")
        }
    }
}
