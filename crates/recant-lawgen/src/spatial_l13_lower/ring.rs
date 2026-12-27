//! Packed ring R = head, tail, count, committed, cells. A transfer T
//! appends its register to R. All cursor arithmetic uses the lowering's u32.

use super::{Law, pack};
use std::fmt::Write;

pub(super) fn index(i: usize) -> String {
    format!("#x{i:08x}")
}

pub(super) fn definitions(n: usize, w: usize, fault: Option<Law>) -> String {
    use Law::*;
    let cells = n * w;
    let bits = cells + 97;
    let cap = index(n);
    let last = index(n - 1);
    let mut wf = format!(
        "(bvult (head q) {cap}) (bvult (tail q) {cap}) (bvule (len q) {cap})
   (= (tail q) (wrap (bvadd (head q) (len q))))"
    );
    let mut read = format!("(_ bv0 {w})");
    let mut slots = Vec::new();
    for i in 0..n {
        let lo = (n - 1 - i) * w;
        let cell = format!("((_ extract {} {lo}) q)", lo + w - 1);
        let addr = index(i);
        read = format!("(ite (= i {addr}) {cell} {read})");
        slots.push(format!("(ite (= i {addr}) v {cell})"));
        write!(
            wf,
            "
   (or (bvult (offset q {addr}) (len q)) (= {cell} (_ bv0 {w})))"
        )
        .unwrap();
    }
    let write = pack(slots.into_iter());
    let mut out = format!(
        "(define-sort I () (_ BitVec 32))
(define-sort W () (_ BitVec {w}))
(define-sort R () (_ BitVec {bits}))
(define-sort T () (_ BitVec {}))
(define-fun head ((q R)) I ((_ extract {} {}) q))
(define-fun tail ((q R)) I ((_ extract {} {}) q))
(define-fun len ((q R)) I ((_ extract {} {}) q))
(define-fun flag ((q R)) (_ BitVec 1) ((_ extract {cells} {cells}) q))
(define-fun ring ((s T)) R ((_ extract {} {w}) s))
(define-fun reg ((s T)) W ((_ extract {} 0) s))
(define-fun at ((q R) (i I)) W {read})
; All sums reduced here are below 2N on well-formed inputs.
(define-fun wrap ((i I)) I (ite (bvult i {cap}) i (bvsub i {cap})))
(define-fun offset ((q R) (i I)) I (wrap (bvsub (bvadd i {cap}) (head q))))
(define-fun wf ((q R)) Bool
  (and {wf}))
(define-fun advance ((i I)) I
  (ite (= i {last}) (bvsub i {last}) (bvadd i #x00000001)))
(define-fun retreat ((i I)) I
  (ite (= i #x00000000) (bvadd i {last}) (bvsub i #x00000001)))
(define-fun put ((q R) (h I) (t I) (k I) (i I) (v W)) R
  (concat h (concat t (concat k (concat (flag q) {write})))))
",
        bits + w,
        bits - 1,
        bits - 32,
        bits - 33,
        bits - 64,
        bits - 65,
        bits - 96,
        bits + w - 1,
        w - 1
    );
    let space = if matches!(fault, Some(Space | Single)) {
        "true".into()
    } else {
        format!("(bvult (len q) {cap})")
    };
    let data = if fault == Some(Data) {
        "true"
    } else {
        "(bvult #x00000000 (len q))"
    };
    let clean = if fault == Some(Target) {
        "true".into()
    } else {
        format!("(= d (_ bv0 {w}))")
    };
    let open = if fault == Some(Commit) {
        "true"
    } else {
        "(= (flag q) #b0)"
    };
    let next = if fault == Some(Send) {
        "(bvadd (tail q) #x00000001)"
    } else {
        "(advance (tail q))"
    };
    let send_slot = if fault == Some(Commute) {
        "(head q)"
    } else {
        "(tail q)"
    };
    let add = if fault == Some(SendUndo) {
        "(len q)"
    } else {
        "(bvadd (len q) #x00000001)"
    };
    let sub = if fault == Some(RecvUndo) {
        "(len q)"
    } else {
        "(bvsub (len q) #x00000001)"
    };
    let prev_tail = match fault {
        Some(Unsend) if n == 1 => "(bvsub (tail q) #x00000001)",
        Some(Unsend) => "(retreat (head q))",
        _ => "(retreat (tail q))",
    };
    let prev_head = if fault == Some(Unrecv) {
        "(bvsub (head q) #x00000001)"
    } else {
        "(retreat (head q))"
    };
    let cleanup = if fault == Some(Recv) {
        "tmp"
    } else {
        "(bvxor tmp r)"
    };
    let receipt = if fault == Some(Output) {
        format!("(_ bv0 {w})")
    } else {
        "(reg s)".into()
    };
    write!(
        out,
        "(define-fun space ((q R)) Bool {space})
(define-fun data ((q R)) Bool {data})
(define-fun ready ((q R) (d W)) Bool (and (data q) {clean}))
(define-fun reversible ((q R)) Bool {open})
(define-fun can_unsend ((q R) (d W)) Bool (and (reversible q) (ready q d)))
(define-fun can_unrecv ((q R)) Bool (and (reversible q) (space q)))
(define-fun can_uncommit ((q R)) Bool (and (= (flag q) #b1) (reversible q)))
(define-fun exch ((q R) (h I) (t I) (k I) (i I) (x W)) T
  (let ((tmp (bvxor (at q i) x)))
    (let ((r (bvxor x tmp)))
      (concat (put q h t k i {cleanup}) r))))
(define-fun send ((q R) (x W)) T
  (exch q (head q) {next} {add} {send_slot} x))
(define-fun recv ((q R) (d W)) T
  (exch q (advance (head q)) (tail q) {sub} (head q) d))
(define-fun unsend ((q R) (d W)) T
  (let ((i {prev_tail}))
    (exch q (head q) i (bvsub (len q) #x00000001) i d)))
(define-fun unrecv ((q R) (x W)) T
  (let ((i {prev_head}))
    (exch q i (tail q) (bvadd (len q) #x00000001) i x)))
(define-fun commit ((q R)) R
  (concat ((_ extract {} {}) q) (concat #b1 ((_ extract {} 0) q))))
(define-fun output ((q R)) T
  (let ((s (recv q (_ bv0 {w})))) (concat (commit (ring s)) {receipt})))
",
        bits - 1,
        cells + 1,
        cells - 1
    )
    .unwrap();
    out
}
