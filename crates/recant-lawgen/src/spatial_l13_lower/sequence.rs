//! A linear FIFO value A has a size and N words, zero-padded to the right.
//! Its operations never inspect ring cursors or physical storage.

use super::{Law, pack, ring::index};

pub(super) fn definitions(n: usize, w: usize, fault: Option<Law>) -> String {
    let cells = n * w;
    let zero = format!("(_ bv0 {w})");
    let mut nth = zero.clone();
    let mut seq = Vec::new();
    let mut canonical = vec![format!("(bvule (size a) {})", index(n))];
    let mut rebuild = Vec::new();
    let mut push = Vec::new();
    let mut pop = Vec::new();
    let mut back = Vec::new();
    let mut front = Vec::new();
    for k in 0..n {
        let i = index(k);
        let lo = (n - k - 1) * w;
        let word = format!("((_ extract {} {lo}) a)", lo + w - 1);
        nth = format!("(ite (= i {i}) {word} {nth})");
        canonical.push(format!("(or (bvult {i} (size a)) (= {word} {zero}))"));
        seq.push(if fault == Some(Law::Project) && k == 0 {
            zero.clone()
        } else {
            format!("(ite (bvult {i} (len q)) (at q (wrap (bvadd (head q) {i}))) {zero})")
        });
        rebuild.push(if fault == Some(Law::Rebuild) && k == 0 {
            zero.clone()
        } else {
            format!("(nth a (wrap (bvsub (bvadd {i} {}) h)))", index(n))
        });
        push.push(format!("(ite (= (size a) {i}) x {word})"));
        pop.push(format!("(nth a {})", index(k + 1)));
        back.push(format!("(ite (= (size a) {}) {zero} {word})", index(k + 1)));
        front.push(if k == 0 {
            "x".into()
        } else {
            format!("(nth a {})", index(k - 1))
        });
    }
    format!(
        "(define-sort A () (_ BitVec {}))
(define-fun size ((a A)) I ((_ extract {} {cells}) a))
(define-fun nth ((a A) (i I)) W {nth})
(define-fun canonical ((a A)) Bool (and {}))
(define-fun alpha ((q R)) A (concat (len q) {}))
(define-fun kahn_push ((a A) (x W)) A (concat (bvadd (size a) #x00000001) {}))
(define-fun kahn_pop ((a A)) A (concat (bvsub (size a) #x00000001) {}))
(define-fun kahn_drop_last ((a A)) A (concat (bvsub (size a) #x00000001) {}))
(define-fun kahn_prepend ((a A) (x W)) A (concat (bvadd (size a) #x00000001) {}))
(define-fun rebuild ((a A) (h I) (b (_ BitVec 1))) R
  (concat h (concat (wrap (bvadd h (size a))) (concat (size a) (concat b {})))))
",
        cells + 32,
        cells + 31,
        canonical.join(" "),
        pack(seq.into_iter()),
        pack(push.into_iter()),
        pack(pop.into_iter()),
        pack(back.into_iter()),
        pack(front.into_iter()),
        pack(rebuild.into_iter())
    )
}
