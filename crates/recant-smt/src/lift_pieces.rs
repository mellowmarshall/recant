//! The bound lemma in pieces (#240): the claim of [`crate::lift_marks::bound`]
//! for a function of one parameter `x` that divides by a run-time value,
//! checked once per piece of `x`, each a fresh solve.
//!
//! - **The pieces.** A [`Piece`] is `x = 0`, or the words whose top set bit
//!   is `k` and whose `len` bits below it are `m`. The top pieces are `x =
//!   0` and each `k` with `len = 0`: one per bit of `x`'s sort.
//! - **Refinement.** A piece's claim that is undecided at the solver's
//!   limit (at most [`SPLIT_RLIMIT`] while it can be split) is split ([`split`]) into its two halves (the next bit below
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
    match c.refine.as_deref().and_then(|r| r.piece.halves()) {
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

/// What a piece's certificate is made of ([`Certificate::refine`]): its
/// halves are made from it when it is undecided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refine {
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
fn query(premises: &str, script: &str, asserts: &[String]) -> String {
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
fn piece(r: Refine) -> Certificate {
    let at = r.piece.term(&r.x, r.w);
    Certificate {
        claim: Claim::LiftBound,
        name: format!("lift-bound {} ({} {})", r.name, r.x, r.piece.label()),
        query: query(&r.premises, &r.script, &[at, r.beyond.clone()]),
        inputs: r.inputs.clone(),
        lemmas: Vec::new(),
        refine: Some(Box::new(r)),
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
        .filter_map(|c| c.refine.as_ref().map(|r| r.piece))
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
            piece(Refine {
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
    let r = c.refine.as_deref()?;
    let mut out: Vec<Certificate> = r
        .piece
        .halves()?
        .into_iter()
        .map(|h| {
            piece(Refine {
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
/// counterexample is the claim's); else undecided.
pub(crate) fn by_halves(
    cert: &Certificate,
    v: Verdict,
    prove: impl Fn(&Certificate) -> Result<Verdict, String> + Sync,
) -> Result<Verdict, String> {
    let Outcome::Unknown(_) = &v.outcome else {
        return Ok(v);
    };
    let Some(parts) = split(cert) else {
        return Ok(v);
    };
    let verdicts = crate::cert_par::each(&parts, |p| prove(p));
    let (mut secs, mut spent, mut outcome) = (v.secs, v.rlimit, Outcome::Proved);
    for (p, r) in parts.iter().zip(verdicts) {
        let r = r?;
        secs += r.secs;
        spent = spent.max(r.rlimit);
        if outcome != Outcome::Proved || r.outcome == Outcome::Proved {
            continue;
        }
        outcome = match (r.outcome, &p.refine) {
            (Outcome::Refuted(cex), Some(_)) => Outcome::Refuted(cex),
            (o, _) => Outcome::Unknown(format!("{}: {o:?}", p.name)),
        };
    }
    Ok(Verdict {
        outcome,
        secs,
        rlimit: spent,
        query: cert.query.clone(),
        abstracted: false,
    })
}
