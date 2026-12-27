//! Generate the intact theorem and mutant from the same assertion.
//! Every premise is checked separately, then again at a specific boundary.

use super::{Law, Obligation, pack, ring, ring::index, sequence};
use std::collections::BTreeMap;
use std::fmt::Write;

pub(super) fn emit(law: Law, n: usize, w: usize) -> Obligation {
    use Law::*;
    let (id, fault) = law.labels(n);
    let mut inputs = BTreeMap::new();
    let mut fields = Vec::new();
    for name in ["h", "t", "k", "committed"] {
        if law == Project && name == "t" {
            continue;
        }
        inputs.insert(name.to_string(), if name == "committed" { 1 } else { 32 });
        if law != Project || name == "k" {
            fields.push(name.to_string());
        }
    }
    for i in 0..n {
        let field = if law == Project {
            format!("a{i}")
        } else {
            format!("b{i}")
        };
        inputs.insert(field.clone(), w);
        fields.push(field);
    }
    if matches!(law, Send | SendUndo | Unrecv | Target | Commute) {
        inputs.insert("x".into(), w);
    }
    if matches!(law, Recv | RecvUndo | Commute) {
        inputs.insert("dst".into(), w);
    }
    let state = pack(fields.into_iter());
    let (binding, domain) = if law == Project {
        (format!("(a {state})"), "(canonical a)")
    } else {
        (format!("(q {state})"), "(wf q)")
    };
    let mut header = format!("(set-logic QF_BV)\n; {id} N={n} W={w}\n");
    for (name, bits) in &inputs {
        writeln!(header, "(declare-fun {name} () (_ BitVec {bits}))").unwrap();
    }
    let (guard, claim) = relation(law, n, w);
    let build = |bad: bool| {
        let mut s = header.clone();
        if bad {
            writeln!(s, "; Fault: {fault}\n(set-option :produce-models true)").unwrap();
        }
        s.push_str(&ring::definitions(n, w, bad.then_some(law)));
        s.push_str(&sequence::definitions(n, w, bad.then_some(law)));
        writeln!(s, "(assert (let ({binding}) (and {domain} {guard})))").unwrap();
        s
    };
    let violation = format!("(assert (let ({binding}) (not {claim})))\n(check-sat)\n");
    let prefix = build(false);
    Obligation {
        id,
        fault,
        law,
        inputs,
        premises: format!("{prefix}(check-sat)\n"),
        boundary: format!("{prefix}(assert {})\n(check-sat)\n", boundary(law, n, w)),
        theorem: format!("{prefix}{violation}"),
        mutant: format!("{}{violation}(get-model)\n", build(true)),
    }
}

pub(super) fn boundary(law: Law, n: usize, w: usize) -> String {
    use Law::*;
    let last = index(n - 1);
    match law {
        Send | SendUndo => format!("(= t {last})"),
        Recv | RecvUndo | Output => format!("(= h {last})"),
        Unsend => "(= t #x00000000)".into(),
        Unrecv => "(= h #x00000000)".into(),
        Space | Single => format!("(= k {})", index(n)),
        Data => "(= k #x00000000)".into(),
        Target => format!("(distinct x (_ bv0 {w}))"),
        Commute => "(bvugt h t)".into(),
        Commit => "(= committed #b1)".into(),
        Rebuild | Project => format!("(and (= h {last}) (= k {}))", index(n)),
    }
}

fn relation(law: Law, n: usize, w: usize) -> (String, String) {
    use Law::*;
    let z = format!("(_ bv0 {w})");
    let cap = index(n);
    let before = "(= (flag q) #b0)";
    let pop = format!("(and (data q) (= dst {z}))");
    let no_reverse =
        format!("(and (not (can_uncommit p)) (not (can_unsend p {z})) (not (can_unrecv p)))");
    match law {
        Send => (
            "(space q)".into(),
            format!(
                "(let ((s (send q x)))
  (let ((p (ring s)))
    (and (= (at q (tail q)) {z}) (wf p) (= (head p) (head q))
         (= (flag p) (flag q)) (= (reg s) {z})
         (= (alpha p) (kahn_push (alpha q) x)))))"
            ),
        ),
        Recv => (
            pop,
            format!(
                "(let ((s (recv q dst)))
  (let ((p (ring s)))
    (and (ready q dst) (wf p) (= (tail p) (tail q)) (= (flag p) (flag q))
         (= (reg s) (nth (alpha q) #x00000000)) (= (at p (head q)) {z})
         (= (alpha p) (kahn_pop (alpha q))))))"
            ),
        ),
        Unsend => (
            format!("(and {before} (data q))"),
            format!(
                "(let ((s (unsend q {z})))
  (let ((p (ring s)))
    (and (can_unsend q {z}) (wf p) (space p) (= (at p (tail p)) {z})
         (= (reg s) (nth (alpha q) (bvsub (size (alpha q)) #x00000001)))
         (= (alpha p) (kahn_drop_last (alpha q)))
         (= (send p (reg s)) (concat q {z})))))"
            ),
        ),
        Unrecv => (
            format!("(and {before} (space q))"),
            format!(
                "(let ((s (unrecv q x)))
  (let ((p (ring s)))
    (and (can_unrecv q) (wf p) (ready p (reg s)) (= (reg s) {z})
         (= (alpha p) (kahn_prepend (alpha q) x))
         (= (recv p (reg s)) (concat q x)))))"
            ),
        ),
        SendUndo => (
            format!("(and {before} (space q))"),
            "(let ((s (send q x)))
  (and (wf (ring s)) (can_unsend (ring s) (reg s))
       (= (unsend (ring s) (reg s)) (concat q x))))"
                .into(),
        ),
        RecvUndo => (
            format!("(and {before} {pop})"),
            "(let ((s (recv q dst)))
  (and (wf (ring s)) (can_unrecv (ring s))
       (= (unrecv (ring s) (reg s)) (concat q dst))))"
                .into(),
        ),
        Space => (
            "true".into(),
            format!(
                "(and (= (not (space q)) (= (size (alpha q)) {cap}))
  (=> (space q) (= (at q (tail q)) {z})))"
            ),
        ),
        Data => (
            "true".into(),
            "(= (not (data q)) (= (size (alpha q)) #x00000000))".into(),
        ),
        Target => ("(data q)".into(), format!("(= (ready q x) (= x {z}))")),
        Single => ("true".into(), "(not (and (space q) (data q)))".into()),
        Commute => (
            format!("(and (space q) {pop})"),
            format!(
                "(let ((s (send q x)) (r (recv q dst)))
  (let ((sr (recv (ring s) dst)) (rs (send (ring r) x)))
    (and (distinct (head q) (tail q))
         (wf (ring s)) (wf (ring r)) (ready (ring s) dst) (space (ring r))
         (wf (ring sr)) (wf (ring rs)) (= (ring sr) (ring rs))
         (= (reg s) {z}) (= (reg rs) {z}) (= (reg sr) (reg r)))))"
            ),
        ),
        Commit => (
            "true".into(),
            format!(
                "(let ((p (commit q)))
  (and (wf p) (= (flag p) #b1) (= (head p) (head q)) (= (tail p) (tail q))
       (= (alpha p) (alpha q)) (= (commit p) p) {no_reverse}))"
            ),
        ),
        Output => (
            "(data q)".into(),
            format!(
                "(let ((s (output q)))
  (let ((p (ring s)))
    (and (wf p) (= (flag p) #b1) {no_reverse}
         (= (reg s) (nth (alpha q) #x00000000))
         (= (alpha p) (kahn_pop (alpha q))) (= p (commit (ring (recv q {z})))))))"
            ),
        ),
        Project => (
            format!("(bvult h {cap})"),
            "(let ((p (rebuild a h committed)))
  (and (wf p) (= (head p) h) (= (flag p) committed) (= (alpha p) a)))"
                .into(),
        ),
        Rebuild => (
            "true".into(),
            "(= (rebuild (alpha q) (head q) (flag q)) q)".into(),
        ),
    }
}
