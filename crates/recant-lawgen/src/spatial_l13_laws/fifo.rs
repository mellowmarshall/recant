#![doc = "Q packs head, tail, length and every physical cell. L appends a port register."]
#![doc = "Four index bits suffice even for head + len and i + N before reduction."]

use super::Law;
use std::fmt::Write;

pub(crate) fn pack(parts: impl DoubleEndedIterator<Item = String>) -> String {
    parts
        .rev()
        .reduce(|tail, head| format!("(concat {head} {tail})"))
        .unwrap()
}

pub(super) fn definitions(n: usize, w: usize, fault: Option<Law>) -> String {
    let cells = n * w;
    let q = cells + 12;
    let lane = q + w;
    let zero = format!("(_ bv0 {w})");
    let mut out = format!(
        "(define-sort I () (_ BitVec 4))
(define-sort Q () (_ BitVec {q}))
(define-sort L () (_ BitVec {lane}))
(define-fun head ((q Q)) I ((_ extract {} {}) q))
(define-fun tail ((q Q)) I ((_ extract {} {}) q))
(define-fun len ((q Q)) I ((_ extract {} {cells}) q))
(define-fun fifo ((l L)) Q ((_ extract {} {w}) l))
(define-fun reg ((l L)) W ((_ extract {} 0) l))
(define-fun inc ((i I)) I (bvurem (bvadd i #x1) #x{n}))
(define-fun dec ((i I)) I (bvurem (bvsub (bvadd i #x{n}) #x1) #x{n}))
(define-fun space ((q Q)) Bool (bvult (len q) #x{n}))
(define-fun data ((q Q)) Bool (bvugt (len q) #x0))
(define-fun resident ((q Q) (i I)) Bool
  (bvult (bvurem (bvsub (bvadd i #x{n}) (head q)) #x{n}) (len q)))
(define-fun fits ((x W) (bits W)) Bool (= (bvlshr x bits) {zero}))
",
        q - 1,
        q - 4,
        q - 5,
        q - 8,
        q - 9,
        lane - 1,
        w - 1
    );
    let mut read = zero.clone();
    let mut wf = format!(
        "(bvult (head q) #x{n}) (bvule (len q) #x{n})
    (= (tail q) (bvurem (bvadd (head q) (len q)) #x{n}))"
    );
    let mut narrow = Vec::new();
    for i in 0..n {
        let low = cells - (i + 1) * w;
        writeln!(
            out,
            "(define-fun slot{i} ((q Q)) W ((_ extract {} {low}) q))",
            low + w - 1
        )
        .unwrap();
        read = format!("(ite (= i #x{i}) (slot{i} q) {read})");
        write!(wf, "\n    (or (resident q #x{i}) (= (slot{i} q) {zero}))").unwrap();
        narrow.push(format!("(=> (resident q #x{i}) (fits (slot{i} q) bits))"));
    }
    let narrow = if n == 1 {
        narrow.pop().unwrap()
    } else {
        format!("(and {})", narrow.join(" "))
    };
    let write_cells = pack((0..n).map(|i| format!("(ite (= i #x{i}) x (slot{i} q))")));
    let sender = if fault == Some(Law::Send) { "x" } else { &zero };
    let unsent = if fault == Some(Law::Unsend) {
        &zero
    } else {
        "(at q t)"
    };
    let received = if fault == Some(Law::EmptySlots) {
        "(at q (head q))"
    } else {
        &zero
    };
    let prev = if fault == Some(Law::Unrecv) {
        "(bvsub (head q) #x1)"
    } else {
        "(dec (head q))"
    };
    write!(
        out,
        "(define-fun at ((q Q) (i I)) W {read})
(define-fun put ((q Q) (h I) (t I) (k I) (i I) (x W)) Q
  (concat h (concat t (concat k {write_cells}))))
(define-fun wf ((q Q)) Bool
  (and {wf}))
(define-fun narrow ((q Q) (bits W)) Bool {narrow})
(define-fun send ((q Q) (x W)) L
  (concat (put q (head q) (inc (tail q)) (bvadd (len q) #x1) (tail q) x) {sender}))
(define-fun unsend ((q Q)) L
  (let ((t (dec (tail q))))
    (concat (put q (head q) t (bvsub (len q) #x1) t {zero}) {unsent})))
(define-fun recv ((q Q)) L
  (concat (put q (inc (head q)) (tail q) (bvsub (len q) #x1) (head q) {received}) (at q (head q))))
(define-fun unrecv ((q Q) (x W)) L
  (let ((h {prev}))
    (concat (put q h (tail q) (bvadd (len q) #x1) h x) {zero})))
(define-fun commit ((q Q)) Q
  (put q (inc (head q)) (tail q) (bvsub (len q) #x1) (head q) {zero}))
"
    )
    .unwrap();
    out
}

/// A pair of independently addressed regions with one symbolic register
/// and channel per region. A blocked step stutters. Opcode 5 is a local XOR.
pub(super) fn regions(n: usize, w: usize, broadcast: bool) -> String {
    let lane = (n + 1) * w + 12;
    let select = |id| {
        if broadcast {
            "true".to_owned()
        } else {
            format!("(= id #x{id})")
        }
    };
    format!(
        "(define-sort S () (_ BitVec {}))
(define-fun select_lane ((s S) (id I)) L
  (ite (= id #x0) ((_ extract {} {lane}) s) ((_ extract {} 0) s)))
(define-fun ready ((l L) (op I)) Bool
  (let ((q (fifo l)))
    (or (and (or (= op #x0) (= op #x3)) (space q))
        (and (or (= op #x1) (= op #x2)) (data q) (= (reg l) (_ bv0 {w})))
        (and (= op #x4) (data q)) (= op #x5))))
(define-fun run ((l L) (op I)) L
  (let ((q (fifo l)) (x (reg l)))
    (ite (not (ready l op)) l
    (ite (= op #x0) (send q x)
    (ite (= op #x1) (recv q)
    (ite (= op #x2) (unsend q)
    (ite (= op #x3) (unrecv q x)
    (ite (= op #x4) (concat (commit q) x) (concat q (bvnot x))))))))))
(define-fun step ((s S) (id I) (op I)) S
  (let ((updated (run (select_lane s id) op)))
    (concat (ite {} updated (select_lane s #x0))
            (ite {} updated (select_lane s #x1)))))
",
        lane * 2,
        lane * 2 - 1,
        lane - 1,
        select(0),
        select(1)
    )
}
