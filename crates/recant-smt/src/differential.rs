//! Differential characteristics of a straight-line ARX program, and
//! bounds on them proved by Z3 (#1056): the XOR differences of every
//! word along `main`, single key (the variables named `fixed` have no
//! difference).
//!
//! A characteristic gives each variable an input difference and each
//! addition an output difference `γ`; everything else follows exactly:
//! `x ^= y` XORs the differences, `x ^= c` keeps it, `rotl=`/`rotr=`
//! rotate it. An addition `x += y` with input differences `(α, β)` must
//! have `xdp+(α, β → γ) > 0`, stated by Lipmaa and Moriai's exact test
//! ([`crate::differential_pair`]); `x -= y` is the addition run backward
//! (`x = x' + y`), so it needs `xdp+(γ, β → α) > 0`. An addition is
//! **active** when `α` or `β` is not 0, and its **weight** is
//! `-log2 xdp+`; a characteristic's probability is at most `2^-weight`
//! of all its additions (the usual independence assumption).
//!
//! [`Model::active`] and [`Model::weight`] are certificates
//! ([`Claim::Differential`]): their premises (a characteristic with a
//! nonzero input difference exists) must be `sat`, and with the bound's
//! negation `unsat` proves that every such characteristic has at least
//! that many active additions, or that much weight. A refutation's inputs
//! are a characteristic below the bound, which [`Model::replay`] checks
//! natively, step by step.

use crate::cert::{Certificate, Claim, two_checks};
use crate::differential_pair::{valid, weight};
use crate::model::Val;
use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, not, or};
use recant_mir::ir::{Expr, Instr, Link};
use recant_mir::wf::Checked;
use recant_syntax::ast::UpdateOp;
use std::collections::HashMap;

/// Why a program has no characteristic model here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffError {
    /// Not one block of `main` from its entry to its exit, with no
    /// procedure.
    NotStraightLine,
    /// A statement other than `+=`, `-=` or `^=` of a variable, `^=` of a
    /// constant, or a rotation by a constant.
    Unsupported(String),
    /// A `fixed` name that is not a variable.
    UnknownVar(String),
}

impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiffError::NotStraightLine => f.write_str("not one straight-line block of main"),
            DiffError::Unsupported(s) => write!(f, "unsupported statement: {s}"),
            DiffError::UnknownVar(v) => write!(f, "no variable `{v}`"),
        }
    }
}

/// One statement on differences, values as dense slots.
#[derive(Clone, Copy, Debug)]
enum Step {
    /// `dst = src ^ v`.
    Xor(usize, usize, usize),
    /// `dst = src` (a constant XORed in).
    Keep(usize, usize),
    /// `dst = rotl(src, n)`.
    Rotl(usize, usize, u32),
    /// The `k`th addition (`sub`: a subtraction): `dst` from `src` and `v`.
    Add {
        dst: usize,
        src: usize,
        v: usize,
        sub: bool,
    },
}

/// The characteristic model of a program: its premises (every
/// characteristic, any input difference), and how to read one back.
#[derive(Clone, Debug)]
pub struct Model {
    /// The premises: declarations, the additions' validity.
    script: Script,
    /// The declared names: the free variables' input differences, then
    /// each addition's output difference.
    inputs: Vec<String>,
    /// Each addition's `(α, β, γ)` terms.
    adds: Vec<[String; 3]>,
    /// The input differences' terms, by variable.
    start: Vec<String>,
    /// The program on differences.
    steps: Vec<Step>,
    /// The slots of the variables at the entry.
    entry: Vec<usize>,
    /// The slots of the variables at the exit.
    exit: Vec<usize>,
    /// The variable names.
    vars: Vec<String>,
    /// Which variables are fixed.
    fixed: Vec<bool>,
}

/// A characteristic read back from a model and checked natively.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trail {
    /// The input difference of each variable.
    pub input: Vec<u32>,
    /// Each addition's `(α, β, γ)`, in program order.
    pub adds: Vec<(u32, u32, u32)>,
    /// The output difference of each variable.
    pub output: Vec<u32>,
}

impl Trail {
    /// The active additions.
    pub fn active(&self) -> usize {
        self.adds
            .iter()
            .filter(|(a, b, _)| *a != 0 || *b != 0)
            .count()
    }

    /// The total weight of the additions.
    pub fn weight(&self) -> u32 {
        self.adds.iter().map(|&(a, b, g)| weight(a, b, g)).sum()
    }
}

/// `(_ bv0 32)`.
fn zero() -> String {
    lit(32, 0)
}

impl Model {
    /// The model of `c`'s `main`, the variables `fixed` without a
    /// difference.
    pub fn of(c: &Checked, fixed: &[&str]) -> Result<Model, DiffError> {
        let m = c.module();
        let [block] = m.main.blocks.as_slice() else {
            return Err(DiffError::NotStraightLine);
        };
        let (Link::Ends(head), Link::Ends(tail)) = (&block.head, &block.tail) else {
            return Err(DiffError::NotStraightLine);
        };
        if !m.procs.is_empty() {
            return Err(DiffError::NotStraightLine);
        }
        for f in fixed {
            if !m.vars.iter().any(|v| v == f) {
                return Err(DiffError::UnknownVar(f.to_string()));
            }
        }
        let is_fixed: Vec<bool> = m.vars.iter().map(|v| fixed.contains(&v.as_str())).collect();
        let mut s = Script::new();
        s.comment("recant-smt differential characteristic (single key): XOR differences through every statement, Lipmaa-Moriai validity at every addition");
        let mut slot: HashMap<u32, usize> = HashMap::new();
        let mut term: Vec<String> = Vec::new();
        let mut inputs = Vec::new();
        let mut entry = Vec::new();
        for (i, v) in head.iter().enumerate() {
            let t = if is_fixed[i] {
                zero()
            } else {
                let n = s.declare(&format!("d_{}", m.vars[i]), Sort::Bv(32));
                inputs.push(n.clone());
                n
            };
            slot.insert(v.0, term.len());
            entry.push(term.len());
            term.push(t);
        }
        let start = entry.iter().map(|&e| term[e].clone()).collect();
        let (mut steps, mut adds) = (Vec::new(), Vec::new());
        for ins in &block.body {
            let bad = || DiffError::Unsupported(format!("{ins:?}"));
            let Instr::Update { op, dst, src, e } = ins else {
                return Err(bad());
            };
            let src_slot = *slot.get(&src.0).ok_or_else(bad)?;
            let (step, t) = match (op, e) {
                (UpdateOp::Xor, Expr::Val(v)) => {
                    let v = *slot.get(&v.0).ok_or_else(bad)?;
                    let t = s.define(
                        "x",
                        Sort::Bv(32),
                        &app("bvxor", &[&term[src_slot], &term[v]]),
                    );
                    (Step::Xor(term.len(), src_slot, v), t)
                }
                (UpdateOp::Xor, Expr::Lit(_)) => {
                    (Step::Keep(term.len(), src_slot), term[src_slot].clone())
                }
                (UpdateOp::Rotl | UpdateOp::Rotr, Expr::Lit(n)) => {
                    let n = if *op == UpdateOp::Rotl {
                        n % 32
                    } else {
                        (32 - n % 32) % 32
                    };
                    let r = format!("((_ rotate_left {n}) {})", term[src_slot]);
                    (
                        Step::Rotl(term.len(), src_slot, n),
                        s.define("r", Sort::Bv(32), &r),
                    )
                }
                (UpdateOp::Add | UpdateOp::Sub, Expr::Val(v)) => {
                    let v = *slot.get(&v.0).ok_or_else(bad)?;
                    let g = s.declare(&format!("g{}", adds.len()), Sort::Bv(32));
                    inputs.push(g.clone());
                    let sub = *op == UpdateOp::Sub;
                    let (a, b) = (term[src_slot].clone(), term[v].clone());
                    let [x, y, z] = if sub { [&g, &b, &a] } else { [&a, &b, &g] };
                    s.assert(&lm_valid(x, y, z));
                    adds.push([a, b, g.clone()]);
                    let dst = term.len();
                    (
                        Step::Add {
                            dst,
                            src: src_slot,
                            v,
                            sub,
                        },
                        g,
                    )
                }
                _ => return Err(bad()),
            };
            steps.push(step);
            slot.insert(dst.0, term.len());
            term.push(t);
        }
        let exit = tail
            .iter()
            .map(|v| slot.get(&v.0).copied().ok_or(DiffError::NotStraightLine))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Model {
            script: s,
            inputs,
            adds,
            start,
            steps,
            entry,
            exit,
            vars: m.vars.clone(),
            fixed: is_fixed,
        })
    }

    /// The additions of the program.
    pub fn additions(&self) -> usize {
        self.adds.len()
    }

    /// The premises: the model and a nonzero input difference.
    fn premises(&self) -> Script {
        let mut p = self.script.clone();
        let nz: Vec<String> = self
            .start
            .iter()
            .zip(&self.fixed)
            .filter(|(_, f)| !**f)
            .map(|(t, _)| not(&eq(t, &zero())))
            .collect();
        p.assert_named("nonzero_input_difference", &or(&nz));
        p
    }

    /// The certificate that `count` (a 16-bit sum) is at least `bound`.
    fn at_least(&self, name: &str, what: &str, count: &[String], bound: u32) -> Certificate {
        let premises = self.premises();
        let mut s = premises.clone();
        s.comment(&format!(
            "claim: every characteristic with a nonzero input difference has at least {bound} {what}\nthe first check-sat (one exists) must be sat, the second (fewer) unsat"
        ));
        let mut args = vec![lit(16, 0), lit(16, 0)];
        args.extend(count.iter().cloned());
        let sum = app(
            "bvadd",
            &args.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        s.assert_named(
            "below_the_bound",
            &app("bvult", &[&sum, &lit(16, u64::from(bound))]),
        );
        Certificate {
            claim: Claim::Differential,
            name: format!("{name}: at least {bound} {what}"),
            query: two_checks(&premises, &s),
            inputs: self.inputs.clone(),
            lemmas: Vec::new(),
            refine: None,
        }
    }

    /// Every characteristic with a nonzero input difference has at least
    /// `bound` active additions.
    pub fn active(&self, name: &str, bound: u32) -> Certificate {
        let count: Vec<String> = self
            .adds
            .iter()
            .map(|[a, b, _]| {
                let on = or(&[not(&eq(a, &zero())), not(&eq(b, &zero()))]);
                ite(&on, &lit(16, 1), &lit(16, 0))
            })
            .collect();
        self.at_least(name, "active additions", &count, bound)
    }

    /// Every characteristic with a nonzero input difference has at least
    /// `bound` weight: `-log2` of its probability.
    pub fn weight(&self, name: &str, bound: u32) -> Certificate {
        let mut count = Vec::new();
        for [a, b, g] in &self.adds {
            let w = format!("(bvand (bvnot {}) #x7fffffff)", lm_eq(a, b, g));
            count
                .extend((0..31).map(|k| format!("((_ zero_extend 15) ((_ extract {k} {k}) {w}))")));
        }
        self.at_least(name, "weight", &count, bound)
    }

    /// The characteristic of a refutation's `values` (its inputs, in
    /// order), run natively: an error when an addition's differential is
    /// not valid.
    pub fn replay(&self, values: &[(String, Val)]) -> Result<Trail, String> {
        let word = |n: &str| -> Result<u32, String> {
            match values.iter().find(|(k, _)| k == n) {
                Some((_, Val::Bv(b))) => Ok(*b as u32),
                _ => Err(format!("no word `{n}` in the model")),
            }
        };
        let mut d: Vec<u32> = vec![0; self.entry.len() + self.steps.len()];
        let mut input = Vec::new();
        for (i, &e) in self.entry.iter().enumerate() {
            d[e] = if self.fixed[i] {
                0
            } else {
                word(&format!("d_{}", self.vars[i]))?
            };
            input.push(d[e]);
        }
        let mut adds = Vec::new();
        for st in &self.steps {
            match *st {
                Step::Xor(t, a, b) => d[t] = d[a] ^ d[b],
                Step::Keep(t, a) => d[t] = d[a],
                Step::Rotl(t, a, n) => d[t] = d[a].rotate_left(n),
                Step::Add { dst, src, v, sub } => {
                    let g = word(&format!("g{}", adds.len()))?;
                    let (a, b) = (d[src], d[v]);
                    let ok = if sub { valid(g, b, a) } else { valid(a, b, g) };
                    if !ok {
                        return Err(format!(
                            "addition {}: ({a:#x}, {b:#x} -> {g:#x}) invalid",
                            adds.len()
                        ));
                    }
                    adds.push((a, b, g));
                    d[dst] = g;
                }
            }
        }
        let output = self.exit.iter().map(|&e| d[e]).collect();
        Ok(Trail {
            input,
            adds,
            output,
        })
    }
}

/// `eq(a, b, c)` as a term.
fn lm_eq(a: &str, b: &str, c: &str) -> String {
    let na = app("bvnot", &[a]);
    app(
        "bvand",
        &[&app("bvxor", &[&na, b]), &app("bvxor", &[&na, c])],
    )
}

/// Lipmaa and Moriai's `xdp+(α, β → γ) > 0` as a term.
fn lm_valid(a: &str, b: &str, g: &str) -> String {
    let one = lit(32, 1);
    let sh = |t: &str| app("bvshl", &[t, &one]);
    let (a1, b1, g1) = (sh(a), sh(b), sh(g));
    let x = app("bvxor", &[a, b, g, &b1]);
    and(&[eq(&app("bvand", &[&lm_eq(&a1, &b1, &g1), &x]), &zero())])
}
