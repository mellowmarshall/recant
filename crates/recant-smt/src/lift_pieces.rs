//! The bound lemma in pieces (#240): the claim of [`crate::lift_marks::bound`]
//! for a function of one parameter `x` that divides by a run-time value,
//! checked once per piece of `x`, each a fresh solve.
//!
//! - **The pieces.** A [`Piece`] is `x = 0`, or the words whose top set bit
//!   is `k` and whose `len` bits below it are `m`. The top pieces are `x =
//!   0` and each `k` with `len = 0`: one per bit of `x`'s sort.
//! - **Refinement.** A piece's claim that is undecided at the solver's
//!   limit (at most [`SPLIT_RLIMIT`] while it can be split) is split
//!   ([`split`]) into its two halves (the next bit below
//!   `len` is 0 or 1), each a piece of its own, recursively, until each is
//!   decided or fixes [`MAX_SPLIT_BITS`] bits (it is then undecided, and so
//!   is the claim). A refuted piece refutes the claim. So the solver's
//!   answers choose the depth, and the checker chooses the pieces: the
//!   lifter states only the iteration count.
//! - **Coverage, proved per certificate.** The bound certificate's own
//!   query is the claim that its top pieces cover every word of `x`'s
//!   sort; each split adds the lemma that the piece is in one of its
//!   halves. Each is a query on `x` alone (milliseconds), so a piece left
//!   out, or a piece of another width, is a claim refuted (or a query
//!   refused), never a proof.
//!
//! The suite's `isqrt_newton` (five chained 32-bit `udiv`s) is unknown as
//! one query at the long limit; it proves in pieces, the deepest after 4
//! splits.

use crate::cert::{Certificate, Claim, Outcome, Verdict};
use crate::smtlib::{Script, Sort, and, eq, lit, not, or};

/// The most bits below the top set bit a piece may fix: a piece still
/// undecided there is not split again (a bound on the work, as the
/// solver's rlimit is).
pub const MAX_SPLIT_BITS: u32 = 6;

/// The resource limit a piece that can still be split is tried at, when
/// the caller's is higher: an undecided try costs its limit, and its
/// halves are each cheaper (measured on `isqrt_newton`, #240: 50,000,000
/// costs less than 25,000,000 or the attempt limit).
pub const SPLIT_RLIMIT: u64 = 50_000_000;

/// The resource limit to try `c` at, for the caller's `rlimit`: a piece
/// with halves at most [`SPLIT_RLIMIT`]; anything else at `rlimit`.
pub(crate) fn limit(c: &Certificate, rlimit: u64) -> u64 {
    match c.refine.as_deref().and_then(|r| match r {
        Refine::Piece(p) => p.piece.halves(),
        Refine::Steps(_) => None,
    }) {
        Some(_) => rlimit.min(SPLIT_RLIMIT),
        None => rlimit,
    }
}

/// A set of words of `x` (above).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    /// `x = 0`.
    Zero,
    /// The top set bit of `x` is `k`, and its `len` bits below it are `m`.
    Top {
        /// The top set bit.
        k: u32,
        /// How many bits below it are fixed.
        len: u32,
        /// Their value.
        m: u64,
    },
}

impl Piece {
    /// The piece as a term on the `w`-bit word `x`.
    pub fn term(self, x: &str, w: u32) -> String {
        let bits = |hi: u32, lo: u32| format!("((_ extract {hi} {lo}) {x})");
        match self {
            Piece::Zero => eq(x, &lit(w, 0)),
            Piece::Top { k, len: 0, .. } => eq(&bits(w - 1, k), &lit(w - k, 1)),
            Piece::Top { k, len, m } => and(&[
                eq(&bits(w - 1, k), &lit(w - k, 1)),
                eq(&bits(k - 1, k - len), &lit(len, m)),
            ]),
        }
    }

    /// The piece's name in its lemma's name.
    pub fn label(self) -> String {
        match self {
            Piece::Zero => "= 0".into(),
            Piece::Top { k, len: 0, .. } => format!("top bit {k}"),
            Piece::Top { k, len, m } => format!("top bit {k}, then {m:0n$b}", n = len as usize),
        }
    }

    /// Its two halves, by the next bit below the fixed ones; `None` when
    /// it fixes every bit below the top, or [`MAX_SPLIT_BITS`] of them.
    pub fn halves(self) -> Option<[Piece; 2]> {
        match self {
            Piece::Top { k, len, m } if len < k && len < MAX_SPLIT_BITS => {
                let half = |b| Piece::Top {
                    k,
                    len: len + 1,
                    m: m << 1 | b,
                };
                Some([half(0), half(1)])
            }
            _ => None,
        }
    }
}

/// The top pieces of a `w`-bit word: `x = 0`, then each top set bit.
pub fn tops(w: u32) -> Vec<Piece> {
    std::iter::once(Piece::Zero)
        .chain((0..w).map(|k| Piece::Top { k, len: 0, m: 0 }))
        .collect()
}

/// What an undecided bound certificate is refined by
/// ([`Certificate::refine`]): a piece's halves ([`split`]), or, for the
/// bound by per-step facts (`crate::lift_steps`), the bound lemma it
/// falls back to.
#[derive(Clone, Debug)]
pub enum Refine {
    /// A piece of the bound in pieces.
    Piece(Part),
    /// The bound by steps: when it is not proved, its verdict is this
    /// certificate's.
    Steps(Certificate),
}

/// What a piece's certificate is made of: its halves are made from it
/// when it is undecided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// The premises' text (the function's encoding and preconditions).
    premises: String,
    /// The query's text before the piece: the premises again.
    script: String,
    /// The claim's negation: the run goes past the last iteration.
    beyond: String,
    /// The parameter and its width.
    x: String,
    w: u32,
    /// The bound lemma's name.
    name: String,
    /// The function's inputs, for a counterexample.
    inputs: Vec<String>,
    /// The piece.
    piece: Piece,
}

/// The query: the premises, `(check-sat)`, `(reset)`, then `script` with
/// `asserts` and `(check-sat)` (as `crate::cert::two_checks`), its bytes
/// charged (recant-meter).
pub(crate) fn query(premises: &str, script: &str, asserts: &[String]) -> String {
    let mut q = format!("{premises}(check-sat)\n(reset)\n{script}");
    for a in asserts {
        q += &format!("(assert {a})\n");
    }
    q += "(check-sat)\n";
    recant_meter::charge(recant_meter::Unit::Query, q.len() as u64);
    q
}

/// The certificate of the piece `r.piece`: no run in it goes past the
/// last iteration.
fn piece(r: Part) -> Certificate {
    let at = r.piece.term(&r.x, r.w);
    Certificate {
        claim: Claim::LiftBound,
        name: format!("lift-bound {} ({} {})", r.name, r.x, r.piece.label()),
        query: query(&r.premises, &r.script, &[at, r.beyond.clone()]),
        inputs: r.inputs.clone(),
        lemmas: Vec::new(),
        refine: Some(Box::new(Refine::Piece(r))),
    }
}

/// The claim that each word of `x`'s sort in `whole` (every word, for
/// `None`) is in one of `parts`.
fn coverage(name: &str, w: u32, whole: Option<Piece>, parts: &[Piece]) -> Certificate {
    let mut s = Script::new();
    let x = s.declare("x", Sort::Bv(w));
    let premises = s.text().to_string();
    let some = or(&parts.iter().map(|p| p.term(&x, w)).collect::<Vec<_>>());
    let gap = match whole {
        None => not(&some),
        Some(p) => and(&[p.term(&x, w), not(&some)]),
    };
    let what = whole.map_or("every word".into(), Piece::label);
    Certificate {
        claim: Claim::LiftBound,
        name: format!("lift-bound {name} (pieces cover {what})"),
        query: query(&premises, &premises, &[gap]),
        inputs: vec![x],
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The pieces of the certificates `cs` (those that are pieces).
fn pieces_of(cs: &[Certificate]) -> Vec<Piece> {
    cs.iter()
        .filter_map(|c| match c.refine.as_deref() {
            Some(Refine::Piece(r)) => Some(r.piece),
            _ => None,
        })
        .collect()
}

/// The bound lemma `name` in pieces of the `w`-bit parameter `x`: its
/// lemmas are the top pieces' claims, each split when undecided, and its
/// query the claim that the pieces of those lemmas cover every word.
/// `premises` is the encoding with the preconditions, and `beyond` the
/// claim negated.
pub fn bound(premises: &Script, beyond: &str, x: &str, w: u32, name: &str) -> Certificate {
    let lemmas: Vec<Certificate> = tops(w)
        .into_iter()
        .map(|p| {
            piece(Part {
                premises: premises.text().to_string(),
                script: premises.text().to_string(),
                beyond: beyond.to_string(),
                x: x.to_string(),
                w,
                name: name.to_string(),
                inputs: vec![x.to_string()],
                piece: p,
            })
        })
        .collect();
    let cover = coverage(name, w, None, &pieces_of(&lemmas));
    Certificate { lemmas, ..cover }
}

/// The pieces an undecided piece's certificate is split into: its two
/// halves' certificates, then the claim that their pieces cover it.
/// `None` when `c` is no piece, or its piece has no halves.
pub fn split(c: &Certificate) -> Option<Vec<Certificate>> {
    let Some(Refine::Piece(r)) = c.refine.as_deref() else {
        return None;
    };
    let mut out: Vec<Certificate> = r
        .piece
        .halves()?
        .into_iter()
        .map(|h| {
            piece(Part {
                piece: h,
                ..r.clone()
            })
        })
        .collect();
    out.push(coverage(&r.name, r.w, Some(r.piece), &pieces_of(&out)));
    Some(out)
}

/// `cert`'s verdict `v`, or, when `cert` is a piece undecided there, the
/// verdict of its halves and their coverage ([`split`]), each decided by
/// `prove` at once: proved when each is; refuted when a half is (its
/// counterexample is the claim's); else undecided. A bound by steps
/// (`crate::lift_steps`) that is not proved gets its fallback's verdict.
pub(crate) fn by_halves(
    cert: &Certificate,
    v: Verdict,
    prove: impl Fn(&Certificate) -> Result<Verdict, String> + Sync,
) -> Result<Verdict, String> {
    if let Some(Refine::Steps(fallback)) = cert.refine.as_deref() {
        if v.outcome == Outcome::Proved {
            return Ok(v);
        }
        let mut w = prove(fallback)?;
        w.secs += v.secs;
        return Ok(w);
    }
    let Outcome::Unknown(_) = &v.outcome else {
        return Ok(v);
    };
    let Some(parts) = split(cert) else {
        return Ok(v);
    };
    let verdicts = crate::cert_par::each(&parts, |p| prove(p));
    let (mut secs, mut spent) = (v.secs, v.rlimit);
    // a refuted half refutes the piece, whatever its sibling gives; else
    // the first part not proved (a half or the coverage) leaves it undecided
    let (mut refuted, mut undecided) = (None, None);
    for (p, r) in parts.iter().zip(verdicts) {
        let r = r?;
        secs += r.secs;
        spent = spent.max(r.rlimit);
        match (r.outcome, &p.refine) {
            (Outcome::Proved, _) => {}
            (Outcome::Refuted(cex), Some(_)) => {
                refuted.get_or_insert(cex);
            }
            (o, _) => {
                undecided.get_or_insert_with(|| format!("{}: {o:?}", p.name));
            }
        }
    }
    let outcome = match (refuted, undecided) {
        (Some(cex), _) => Outcome::Refuted(cex),
        (None, Some(why)) => Outcome::Unknown(why),
        (None, None) => Outcome::Proved,
    };
    Ok(Verdict {
        outcome,
        secs,
        rlimit: spent,
        query: cert.query.clone(),
        abstracted: false,
    })
}

#[cfg(test)]
mod tests {
    use super::{Piece, bound, by_halves};
    use crate::cert::{Certificate, Outcome, Verdict};
    use crate::smtlib::Script;

    fn verdict(outcome: Outcome) -> Verdict {
        Verdict {
            outcome,
            secs: 0.0,
            rlimit: 0,
            query: String::new(),
            abstracted: false,
        }
    }

    /// `by_halves` of the top-bit-3 piece of an 8-bit `x`, undecided, with
    /// each of its parts (half 0, half 1, their coverage) given `got`.
    fn combined(got: [Outcome; 3]) -> Outcome {
        let c = bound(&Script::new(), "true", "x", 8, "t");
        let piece = c
            .lemmas
            .iter()
            .find(|l| {
                l.refine
                    .as_ref()
                    .is_some_and(|r| matches!(r.as_ref(), super::Refine::Piece(p) if p.piece == Piece::Top { k: 3, len: 0, m: 0 }))
            })
            .expect("the piece");
        let parts = super::split(piece).expect("halves");
        let of = |p: &Certificate| {
            let i = parts.iter().position(|q| q.name == p.name).expect("a part");
            Ok(verdict(got[i].clone()))
        };
        by_halves(piece, verdict(Outcome::Unknown("u".into())), of)
            .expect("combined")
            .outcome
    }

    /// The combining rule (#240 review): proved only when both halves and
    /// the coverage are; a refuted half refutes, even beside an undecided
    /// sibling; any other part not proved leaves the piece undecided.
    #[test]
    fn a_piece_is_proved_only_when_both_halves_and_their_coverage_are() {
        use Outcome::{Proved, Refuted, Unknown};
        let u = || Unknown("u".into());
        let r = || Refuted(crate::cert::Cex::new(vec![]));
        assert_eq!(combined([Proved, Proved, Proved]), Proved);
        assert!(
            matches!(combined([u(), Proved, Proved]), Unknown(_)),
            "half 0"
        );
        assert!(
            matches!(combined([Proved, u(), Proved]), Unknown(_)),
            "half 1"
        );
        assert!(
            matches!(combined([Proved, Proved, u()]), Unknown(_)),
            "coverage"
        );
        assert!(
            matches!(combined([Proved, Proved, r()]), Unknown(_)),
            "coverage refuted"
        );
        assert!(
            matches!(combined([r(), Proved, Proved]), Refuted(_)),
            "half 0 refuted"
        );
        assert!(
            matches!(combined([u(), r(), Proved]), Refuted(_)),
            "refuted beside undecided"
        );
    }

    /// A bound by steps (#241): its own verdict when proved; else its
    /// fallback's, whatever that is (a refutation stays one).
    #[test]
    fn a_bound_by_steps_falls_back_when_not_proved() {
        use super::Refine;
        use Outcome::{Proved, Refuted, Unknown};
        let fallback = bound(&Script::new(), "true", "x", 8, "t");
        let steps = Certificate {
            refine: Some(Box::new(Refine::Steps(fallback))),
            ..bound(&Script::new(), "true", "x", 8, "s")
        };
        let back = |o: Outcome| {
            move |c: &Certificate| {
                assert!(c.name.contains("lift-bound t"), "{}", c.name);
                Ok(verdict(o.clone()))
            }
        };
        let got = |v: Outcome, fb: Outcome| {
            by_halves(&steps, verdict(v), back(fb))
                .expect("ran")
                .outcome
        };
        assert_eq!(got(Proved, Unknown("u".into())), Proved);
        assert!(matches!(
            got(Unknown("u".into()), Refuted(crate::cert::Cex::new(vec![]))),
            Refuted(_)
        ));
        assert!(matches!(
            got(Unknown("u".into()), Unknown("v".into())),
            Unknown(_)
        ));
        assert_eq!(got(Unknown("u".into()), Proved), Proved);
    }
}
