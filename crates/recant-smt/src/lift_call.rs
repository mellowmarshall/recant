//! Calls of pure scalar functions in the structural lift check (#1026,
//! [`crate::lift_struct`]), written apart from the lifter's
//! (`recant_lift::scall`). Trusted code, with the rest of the check.
//!
//! **The callees.** The lift's callees must be this crate's own reading's
//! ([`flat`]: each callee once, each after its own callees, in the order of
//! its first call), each lifted alone under the copy contract to one result
//! word, and each checked by this check itself (its lemmas kept): so each
//! lift `C; out op= r; inv(C)` maps its inputs and zero ancillas to its
//! inputs, `f(a)` in `out` and zero ancillas, `f` the callee's reading.
//! A callee's own callees are the caller's entries for them (the same
//! program).
//!
//! **The store and the procedures.** The program's variables are its own
//! (inputs, outputs, ancillas), then each callee's own but its output, in
//! the callees' order, renamed `<p>__in<k>` (input `k`) and `<p>__<v>`
//! (ancilla `v`), `p` the callee's procedure `p_<symbol>` ([`proc_of`]).
//! The procedures are one per callee in that order, each its lift's
//! compute half `C` (the statements before the first that writes `out`)
//! renamed, then `main`. Only the program's own ancillas are the walk's.
//!
//! **A call site** ([`St::call`]): `%v = call iW @f(a0, ..., an-1)` is
//! exactly
//! `p__in0 ^= r0; ...; call p; t op= e; uncall p; p__in{n-1} ^= r{n-1}; ...;
//! p__in0 ^= r0`, `r_k` the read of `a_k`, `t` `%v`'s fresh ancilla, and
//! `t op= e` the callee's copy renamed. Every variable of the procedure is
//! 0 between the sites (0 at the start, and each site gives each back:
//! the inputs by the two copies, the rest by `uncall p` after `call p`,
//! core's inverse theorem), so `call p; t op= e; uncall p` is the callee's
//! own checked lift on inputs `r` (each `a_k`'s word: its bits
//! zero-extended, below `2^w`) with `out` renamed `t`: `t` gets `f(a)`,
//! and the site writes no variable of the caller's but `t`.

use crate::cert::Certificate;
use crate::lift_struct_path::{Loc, Path, St, xor};
use crate::llvm_ir::{Func, Ins, Kind};
use recant_ast::ast::{Expr, ExprKind, Name, Procedure, Stmt, StmtKind, UpdateOp};
use recant_lift::{Contract, Lifted};
use std::collections::{BTreeMap, HashMap};

/// What a call site of a callee is checked against.
#[derive(Clone, Debug)]
pub(crate) struct Site {
    /// The callee's procedure.
    pub(crate) proc: String,
    /// Its parameters' count.
    pub(crate) inputs: usize,
    /// Its copy, renamed into the store: the operator and the expression.
    pub(crate) copy: (UpdateOp, Expr),
}

/// The procedure of callee `@f`: `p_` and its symbol, every character
/// outside `[A-Za-z0-9_]` `_`.
fn proc_of(f: &str) -> String {
    let id: String = f
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("p_{id}")
}

/// The callees of `f` in `table`, each once after its own callees, in the
/// order of its first call (a cycle refused by name).
pub(crate) fn flat<'t>(f: &Func, table: &'t [Func]) -> Result<Vec<&'t Func>, String> {
    fn down<'t>(
        f: &Func,
        table: &'t [Func],
        stack: &mut Vec<String>,
        out: &mut Vec<&'t Func>,
    ) -> Result<(), String> {
        for g in crate::llvm_scall::called(f) {
            if stack.contains(&g) {
                return Err(format!("a recursive call of `@{g}`"));
            }
            if out.iter().any(|c| c.name == g) {
                continue;
            }
            let c = table
                .iter()
                .find(|c| c.name == g)
                .ok_or(format!("the callee `@{g}` is not read"))?;
            stack.push(g);
            down(c, table, stack, out)?;
            stack.pop();
            out.push(c);
        }
        Ok(())
    }
    let mut out = Vec::new();
    down(f, table, &mut vec![f.name.clone()], &mut out)?;
    Ok(out)
}

/// The count of `l`'s own variables: its store but its callees'.
fn own(l: &Lifted) -> Result<usize, String> {
    let mut n = l.program.vars.len();
    for c in &l.callees {
        let k = own(&c.lifted)?;
        n = n
            .checked_sub(k.saturating_sub(1))
            .ok_or("a store shorter than its callees'")?;
    }
    Ok(n)
}

/// Each own variable of callee lift `l` but its output, with its name in a
/// caller's store, procedure `p`.
pub(crate) fn renaming(l: &Lifted, p: &str) -> Result<Vec<(String, String)>, String> {
    let n = l.inputs.len();
    if l.contract != Contract::Copy || l.outputs != [n] || l.out_widths.len() != 1 {
        return Err("a callee not lifted to one word under the copy contract".into());
    }
    let vars = l.program.vars.get(..own(l)?).ok_or("a callee's store")?;
    Ok((vars.iter().enumerate())
        .filter(|(j, _)| *j != n)
        .map(|(j, v)| {
            let to = if j < n {
                format!("in{j}")
            } else {
                v.text.clone()
            };
            (v.text.clone(), format!("{p}__{to}"))
        })
        .collect())
}

/// `l`'s `main` (its last procedure), its compute half `C` and its copy:
/// the statements before the first that writes the output, and that one.
pub(crate) fn halves(l: &Lifted) -> Result<(&Procedure, usize), String> {
    let main = (l.program.procs.last())
        .filter(|p| p.name.text == recant_ast::check::MAIN)
        .ok_or("no `main` last")?;
    let out = (l.outputs.first())
        .and_then(|&o| l.program.vars.get(o))
        .ok_or("no output")?;
    let at = (main.body.iter())
        .position(|s| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == out.text))
        .ok_or("no copy of the result")?;
    Ok((main, at))
}

fn name(x: &Name, map: &HashMap<String, String>) -> Name {
    Name {
        text: map.get(&x.text).cloned().unwrap_or_else(|| x.text.clone()),
        span: x.span,
    }
}

/// `e` with the variables of `map` renamed.
fn expr(e: &Expr, map: &HashMap<String, String>) -> Expr {
    let kind = match &e.kind {
        ExprKind::Var(x) => ExprKind::Var(name(x, map)),
        ExprKind::Bin(o, a, b) => ExprKind::Bin(*o, Box::new(expr(a, map)), Box::new(expr(b, map))),
        ExprKind::Not(a) => ExprKind::Not(Box::new(expr(a, map))),
        ExprKind::Shift(o, a, k) => ExprKind::Shift(*o, Box::new(expr(a, map)), *k),
        ExprKind::Wide(lane, args) => {
            ExprKind::Wide(*lane, Box::new(args.each_ref().map(|a| expr(a, map))))
        }
        k @ ExprKind::Lit(_) => k.clone(),
    };
    Expr { kind, span: e.span }
}

/// `body` with the variables of `map` renamed (an update's, a branch's, a
/// loop's; a memory statement is refused: a callee touches no array).
fn stmts(body: &[Stmt], map: &HashMap<String, String>) -> Result<Vec<Stmt>, String> {
    let one = |s: &Stmt| -> Result<Stmt, String> {
        let kind = match &s.kind {
            StmtKind::Update { op, x, e } => StmtKind::Update {
                op: *op,
                x: name(x, map),
                e: expr(e, map),
            },
            StmtKind::Swap(a, b) => StmtKind::Swap(name(a, map), name(b, map)),
            StmtKind::If { c, t, f, d } => StmtKind::If {
                c: expr(c, map),
                t: stmts(t, map)?,
                f: stmts(f, map)?,
                d: expr(d, map),
            },
            StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
                a: expr(a, map),
                b: stmts(b, map)?,
                r: stmts(r, map)?,
                c: expr(c, map),
            },
            k @ (StmtKind::Skip | StmtKind::Call(_) | StmtKind::Uncall(_)) => k.clone(),
            _ => return Err("a callee statement of no renaming".into()),
        };
        Ok(Stmt { kind, span: s.span })
    };
    body.iter().map(one).collect()
}

/// What [`procs`] finds: each callee's site by symbol, the callees' own
/// checks' lemmas, and the count of the program's own variables.
pub(crate) type Procs = (HashMap<String, Site>, Vec<Certificate>, usize);

/// The callees, store and procedures of `l` against `f`'s reading (module
/// doc), each callee's reading in `table`: each callee's site, by symbol,
/// the lemmas of the callees' own checks, and the count of `l`'s own
/// variables.
pub(crate) fn procs(f: &Func, l: &Lifted, table: &[Func]) -> Result<Procs, String> {
    if l.program.procs.last().map(|p| p.name.text.as_str()) != Some(recant_ast::check::MAIN) {
        return Err("no `main` last".into());
    }
    let want: Vec<&str> = flat(f, table)?.iter().map(|c| c.name.as_str()).collect();
    let got: Vec<&str> = l.callees.iter().map(|c| c.symbol.as_str()).collect();
    if got != want {
        return Err(format!(
            "the callees {got:?} are not the function's {want:?}"
        ));
    }
    if l.program.procs.len() != l.callees.len() + 1 {
        return Err("not one procedure per callee and `main`".into());
    }
    let own_n = own(l)?;
    let (mut sites, mut lemmas, mut theirs) = (HashMap::new(), BTreeMap::new(), Vec::new());
    for (c, proc) in l.callees.iter().zip(&l.program.procs) {
        let p = proc_of(&c.symbol);
        if c.proc != p || proc.name.text != p {
            return Err(format!("`@{}`'s procedure is not `{p}`", c.symbol));
        }
        for inner in &c.lifted.callees {
            let mine = l.callees.iter().find(|o| o.symbol == inner.symbol);
            if mine.map(|o| &o.lifted.program) != Some(&inner.lifted.program) {
                return Err(format!(
                    "`@{}`'s callee `@{}` is not the caller's",
                    c.symbol, inner.symbol
                ));
            }
        }
        let cf = table
            .iter()
            .find(|t| t.name == c.symbol)
            .ok_or("no reading")?;
        let found = crate::lift_struct::check_in(cf, &c.lifted, table)
            .map_err(|e| format!("the callee `@{}`: {e}", c.symbol))?;
        let dependencies = flat(cf, table)?;
        let direct_panic = crate::llvm_scall::direct_panic(cf);
        if direct_panic
            || dependencies
                .iter()
                .any(|f| crate::llvm_scall::direct_panic(f))
        {
            if direct_panic && !c.lifted.guarded_panics {
                return Err(format!("the callee @{} has no panic assertions", c.symbol));
            }
            let mut source = cf.clone();
            source.callees = dependencies.into_iter().cloned().collect();
            let sites = if source.callees.is_empty() {
                None
            } else {
                let found = found.clone();
                Some(
                    crate::rmir_scall::Sites::from_found(&source, &c.lifted, found)
                        .ok_or("the guarded callee has no checked call sites")?,
                )
            };
            let proof = crate::sim_lift_panic::certificate(&source, &c.lifted, sites.as_ref())?;
            lemmas.insert(proof.query.clone(), proof);
            let result = crate::lift_struct::certificate_from(
                found,
                &format!("{}: scalar result", c.symbol),
                &format!("; guarded scalar callee @{}\n", c.symbol),
            );
            lemmas.insert(result.query.clone(), result);
        } else {
            lemmas.extend(found.lemmas.into_iter().map(|c| (c.query.clone(), c)));
        }
        let renamed = renaming(&c.lifted, &p)?;
        theirs.extend(renamed.iter().map(|(_, to)| to.clone()));
        let map: HashMap<String, String> = renamed.into_iter().collect();
        let (main, at) = halves(&c.lifted)?;
        let body = crate::lift_struct::bare(&main.body);
        if crate::lift_struct::bare(&proc.body) != stmts(&body[..at], &map)? {
            return Err(format!("`{p}` is not `@{}`'s compute half", c.symbol));
        }
        let StmtKind::Update { op, e, .. } = &body[at].kind else {
            return Err("a copy that is no update".into());
        };
        let copy = (*op, expr(e, &map));
        let inputs = c.lifted.inputs.len();
        sites.insert(
            c.symbol.clone(),
            Site {
                proc: p,
                inputs,
                copy,
            },
        );
    }
    let store: Vec<&str> = l.program.vars[own_n..]
        .iter()
        .map(|v| v.text.as_str())
        .collect();
    if store != theirs {
        return Err("the callees' variables are not the store's last".into());
    }
    Ok((sites, lemmas.into_values().collect(), own_n))
}

/// `call p` (`back`: `uncall p`), as the lifter writes it.
fn call(p: &str, back: bool) -> Stmt {
    let n = Name {
        text: p.to_string(),
        span: Default::default(),
    };
    Stmt {
        kind: if back {
            StmtKind::Uncall(n)
        } else {
            StmtKind::Call(n)
        },
        span: Default::default(),
    }
}

impl St<'_> {
    /// The call `i` of `@g` against `stmts` from `at` (module doc).
    pub(crate) fn call(
        &mut self,
        p: &mut Path,
        (i, g): (&Ins, &str),
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let Kind::Call(_, args) = &i.kind else {
            return Err("not a call".into());
        };
        let v = i.name.as_deref().ok_or("a call of no value")?;
        let cited = self.l.rules.get(v).copied();
        if cited != Some("call") {
            return Err(format!(
                "`%{v}`: the lifter cites {cited:?}, the rule is call"
            ));
        }
        let site = (self.sites.get(g).cloned()).ok_or(format!("`%{v}`: `@{g}` is no callee"))?;
        if args.len() != site.inputs {
            return Err(format!("`%{v}`: not `@{g}`'s arguments"));
        }
        let t = self.fresh(p, v)?;
        let reads = (args.iter())
            .map(|(_, a)| self.read(p, a))
            .collect::<Result<Vec<_>, _>>()?;
        let input = |k: usize| xor(&format!("{}__in{k}", site.proc), reads[k].clone());
        let mut want: Vec<Stmt> = (0..reads.len()).map(input).collect();
        want.push(call(&site.proc, false));
        want.push(recant_lift::walk::update(
            site.copy.0,
            &t,
            site.copy.1.clone(),
        ));
        want.push(call(&site.proc, true));
        want.extend((0..reads.len()).rev().map(input));
        if reads.iter().any(|r| recant_lift::ops::reads(r, &t))
            || stmts.get(*at..*at + want.len()) != Some(&want[..])
        {
            return Err(format!("`%{v}`: not its call site of `@{g}`"));
        }
        *at += want.len();
        self.instances += 1;
        self.calls.push((g.to_string(), t.clone(), site));
        p.written.insert(t.clone());
        p.held.insert(t.clone(), v.to_string());
        p.env.insert(v.to_string(), Loc::Var(t));
        Ok(())
    }
}
