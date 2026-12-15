//! A call site run as its effect (#1026). Trusted code.
//!
//! The lifter emits a pure scalar call `%v = call iW @f(a)` as the site
//! `p__in ^= r; call p; t op= e; uncall p; p__in ^= r` (`recant_lift::
//! scall`), `p` the callee's compute half `C`. Inlining `p` into a
//! whole-run encoding runs `C` and `inv(C)` twice a site (`aes128::sbox`'s
//! `C` is 1,850 R-MIR instructions); this module lets the encoders
//! ([`crate::rmir`]'s `Body`) take a checked site's three middle
//! instructions as their effect, `f` an uninterpreted function
//! ([`crate::llvm_scall::uf`]) that the LLVM reading's `call @f` is too
//! ([`crate::llvm_bv`]).
//!
//! **The sites and their lemmas come from one check.** The structural
//! check ([`crate::lift_struct::check`], [`crate::lift_call`]) checks the
//! program's store, each procedure (the callee's compute half renamed),
//! each callee's own lift (its lemmas kept) and each site; it keeps each
//! site it matched (the callee and `%v`'s ancilla `t`). A certificate
//! whose encoding used an effect carries all of the check's lemmas
//! ([`Sites::lemmas`]).
//!
//! **The matcher is equality with the generator.** [`Sites::of`] lowers
//! each kept site's `call p; t op= e; uncall p` with the lifter's lowering
//! on the program's store and procedures, read by store variable; an
//! encoder takes three instructions of a block as a site only when they are
//! that code, read the same way (a call of the same procedure in the same
//! direction, every value passed in store order).
//!
//! **The effect.** With `x_k` the words of `p__in_k` and `g` = every
//! variable of `p` but its inputs, and every variable of the callee's own
//! callees, 0, and each `x_k < 2^w_k`: `t` becomes `t op zext(f(x))`, and
//! every other word stays. The run stops (an `SAssert` stop, so a claim
//! that the run ends fails) where `g` fails.
//!
//! **Why it holds** (the argument, written once). Under `g`, `call p; t
//! op= e; uncall p` is the callee's own lift `C; out op= e; inv(C)` with
//! `out` renamed `t` (`crate::lift_call`), on the store its certificate
//! starts from: from inputs `x` and zero ancillas it ends with `x`, `f(x)`
//! in `out` (`e` reads no `out`, so `t` gets `t op f(x)`) and zero
//! ancillas; `p` names no variable but its own and its callees', and
//! `uncall p` gives each back (core's inverse theorem). That the
//! callee's reading's function is `f` is its `lift-struct` lemmas', which
//! the certificate carries; `f` stays uninterpreted on both sides, so
//! no premise states what it is.

use crate::cert::Certificate;
use crate::llvm_ir::Func;
use crate::machine::{Code, Event};
use crate::rmir::{Enc, EncodeError};
use crate::rmir_div::var_level;
use crate::rmir_state::Side;
use crate::smtlib::{Sort, and, app, eq, extract, ite, lit, not, zext};
use recant_ast::ast::{Name, Procedure, Program, UpdateOp};
use recant_lift::Lifted;
use recant_mir::ir::{Dir, Instr, Value};
use std::collections::HashMap;

/// One site's code and what its effect reads and writes.
#[derive(Clone, Debug)]
struct Lowered {
    /// The procedure's index in the module.
    proc: usize,
    /// The copy, read by store variable.
    copy: Instr,
    /// The store index of `t`, and the copy's operator.
    t: (usize, UpdateOp),
    /// Each input's store index and width.
    ins: Vec<(usize, u32)>,
    /// The store index of every variable that must be 0.
    clean: Vec<usize>,
    /// The callee's function and its result's width.
    f: (String, u32),
    panic: Option<String>,
}

/// The checked sites of a lift, and the check's lemmas.
#[derive(Clone, Debug)]
pub struct Sites {
    list: Vec<Lowered>,
    check_domain: bool,
    /// The structural check's lemmas, callees' included.
    pub lemmas: Vec<Certificate>,
}

impl Sites {
    /// The sites of the lift `l` of `f`: none when `l` calls nothing or
    /// the structural check refuses it.
    pub fn of(f: &Func, l: &Lifted) -> Option<Sites> {
        if l.callees.is_empty() {
            return None;
        }
        let found = crate::lift_struct::check(f, l).ok()?;
        Self::from_found(f, l, found)
    }

    pub(crate) fn with_domain_checks(mut self) -> Self {
        self.check_domain = true;
        self
    }

    pub(crate) fn from_found(
        f: &Func,
        l: &Lifted,
        found: crate::lift_struct::Found,
    ) -> Option<Self> {
        let var = |x: &str| l.program.vars.iter().position(|v| v.text == x);
        let mut list = Vec::new();
        for (sym, t, site) in &found.calls {
            let callee = f.callees.iter().find(|c| c.name == *sym)?;
            let c = l.callees.iter().find(|c| c.symbol == *sym)?;
            let proc = l.module.procs.iter().position(|p| p.name == site.proc)?;
            let ins = (0..site.inputs)
                .map(|k| {
                    Some((
                        var(&format!("{}__in{k}", site.proc))?,
                        callee.params.get(k)?.width,
                    ))
                })
                .collect::<Option<Vec<_>>>()?;
            // every variable of `p` but its inputs, and of its own callees
            let mut clean = Vec::new();
            for (k, inner) in std::iter::once(c).chain(&c.lifted.callees).enumerate() {
                let own = crate::lift_call::renaming(&inner.lifted, &inner.proc).ok()?;
                for (_, to) in own.iter().skip(if k == 0 { site.inputs } else { 0 }) {
                    clean.push(var(to)?);
                }
            }
            // the site as `C` writes it, and as `inv(C)` does (`t -= e`
            // for `t += e`)
            let (op, e) = site.copy.clone();
            let back = match op {
                UpdateOp::Add => UpdateOp::Sub,
                UpdateOp::Sub => UpdateOp::Add,
                op => op,
            };
            for op in [op, back] {
                let low = Lowered {
                    proc,
                    copy: lowered(&l.program, t, (op, e.clone()))?,
                    t: (var(t)?, op),
                    ins: ins.clone(),
                    clean: clean.clone(),
                    f: (crate::llvm_scall::uf(sym), *callee.rets.first()?),
                    panic: crate::llvm_scall::guarded(f, sym)
                        .then(|| crate::llvm_scall::panic_uf(sym)),
                };
                if !list
                    .iter()
                    .any(|x: &Lowered| x.copy == low.copy && x.proc == low.proc)
                {
                    list.push(low);
                }
            }
        }
        Some(Sites {
            list,
            check_domain: false,
            lemmas: found.lemmas,
        })
    }
}

/// `t op= e` lowered by the lifter's lowering on the store of `p`, read by
/// store variable.
fn lowered(p: &Program, t: &str, (op, e): (UpdateOp, recant_ast::ast::Expr)) -> Option<Instr> {
    let main = Procedure {
        name: Name {
            text: recant_ast::check::MAIN.to_string(),
            span: Default::default(),
        },
        body: vec![recant_lift::walk::update(op, t, e)],
        span: Default::default(),
    };
    let prog = Program {
        vars: p.vars.clone(),
        procs: vec![main],
        span: Default::default(),
    };
    let m = recant_mir::lower::lower(&prog).ok()?;
    let [b] = m.main.blocks.as_slice() else {
        return None;
    };
    let [i] = b.body.as_slice() else {
        return None;
    };
    var_level(&b.head.values().to_vec(), i)
}

/// One block's sites in an encoder: the site at each instruction that
/// starts one, and the instructions it takes.
pub(crate) struct Block {
    at: HashMap<usize, Lowered>,
    check_domain: bool,
}

impl Block {
    /// The sites of the block whose head's values are `slots` and whose
    /// instructions are `body`.
    pub(crate) fn new(sites: Option<&Sites>, slots: &[Value], body: &[Instr]) -> Self {
        let mut at = HashMap::new();
        let Some(sites) = sites else {
            return Block {
                at,
                check_domain: false,
            };
        };
        let mut s = slots.to_vec();
        let mut levels = Vec::new();
        for i in body {
            levels.push((s.clone(), var_level(&s, i)));
            crate::rmir_block::advance(&mut s, i);
        }
        for j in 0..body.len().saturating_sub(2) {
            let call = |i: &Instr, dir: Dir, slots: &[Value]| -> Option<usize> {
                match i {
                    Instr::Call {
                        dir: d, proc, args, ..
                    } if *d == dir && args == slots => Some(*proc),
                    _ => None,
                }
            };
            let Some(p) = call(&body[j], Dir::Forward, &levels[j].0) else {
                continue;
            };
            let found = sites.list.iter().find(|x| {
                x.proc == p
                    && levels[j + 1].1.as_ref() == Some(&x.copy)
                    && call(&body[j + 2], Dir::Backward, &levels[j + 2].0) == Some(p)
            });
            if let Some(x) = found {
                at.insert(j, x.clone());
            }
        }
        Block {
            at,
            check_domain: sites.check_domain,
        }
    }

    /// Does a site start at instruction `j`?
    pub(crate) fn starts(&self, j: usize) -> bool {
        self.at.contains_key(&j)
    }

    /// Is instruction `j` a site's (its first, or one of the two after)?
    pub(crate) fn taken(&self, j: usize) -> bool {
        (0..3).any(|k| j.checked_sub(k).is_some_and(|s| self.at.contains_key(&s)))
    }

    /// The effect of the site at `j` of `body` on `env` and `side`: its
    /// stop event.
    pub(crate) fn run(
        &self,
        e: &mut Enc,
        (env, side): (&mut HashMap<Value, String>, &mut Side),
        (j, body): (usize, &[Instr]),
    ) -> Result<Event, EncodeError> {
        let (Some(x), Instr::Call { args, .. }, Instr::Call { results, .. }) =
            (self.at.get(&j), &body[j], &body[j + 2])
        else {
            return Err(EncodeError::Malformed {
                proc: "main".into(),
                msg: "no site".into(),
            });
        };
        let words = (args.iter())
            .map(|v| env.get(&v).cloned())
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| EncodeError::Malformed {
                proc: "main".into(),
                msg: "a site's word is not defined".into(),
            })?;
        // (a word that is the literal 0 needs no conjunct)
        let zero = lit(32, 0);
        let mut g: Vec<String> = (x.clean.iter())
            .filter(|&&k| words[k] != zero)
            .map(|&k| eq(&words[k], &zero))
            .collect();
        let mut xs = Vec::new();
        for &(k, w) in &x.ins {
            if w < 32 {
                g.push(eq(&extract(31, w, &words[k]), &lit(32 - w, 0)));
            }
            xs.push(extract(w - 1, 0, &words[k]));
        }
        let xs: Vec<&str> = xs.iter().map(String::as_str).collect();
        let code = match self.check_domain {
            true => ite(&and(&g), &Code::Assert.lit(), &lit(3, 0)),
            false => Code::Assert.lit(),
        };
        if let Some(panic) = &x.panic {
            g.push(not(&app(panic, &xs)));
        }
        let (uf, rw) = &x.f;
        let r = zext(32 - rw, &app(uf, &xs));
        let (t, op) = x.t;
        let new = match op {
            UpdateOp::Xor => app("bvxor", &[&words[t], &r]),
            UpdateOp::Add => app("bvadd", &[&words[t], &r]),
            UpdateOp::Sub => app("bvsub", &[&words[t], &r]),
            UpdateOp::Rotl | UpdateOp::Rotr => {
                return Err(EncodeError::Malformed {
                    proc: "main".into(),
                    msg: "a site's copy rotates".into(),
                });
            }
        };
        let new = e.s.define("w", Sort::Bv(32), &new);
        args.iter().for_each(|v| drop(env.remove(&v)));
        let parks = side.take(args);
        for (k, v) in results.iter().enumerate() {
            env.insert(
                v,
                if k == t {
                    new.clone()
                } else {
                    words[k].clone()
                },
            );
        }
        side.put(results, &parks);
        Ok((not(&and(&g)), code))
    }
}
