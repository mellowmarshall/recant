//! A core term cut at its `if`s and loops, and the QF_BV reading of one
//! segment between two cut points, for the `lower-sim` certificate
//! (`crate::sim_lower`). The cut points come from the way the term nests:
//! the start and end of each `if` arm, each `if`'s join, each loop's top
//! (entered or returned to), the start of its return body, the code after
//! it, and the procedure's start and end. A segment is the straight-line
//! code between two of them; it meets no `if` or loop inside.
//!
//! Each step is the one of `exec` (spec/core/core.bend), as
//! `crate::core_exec` reads it: an `if`'s exit assertion is checked at its
//! join (`exit`: it must be true after the then-branch and false after the
//! else-branch); a loop's entry assertion at its top (`entry`: true on
//! entry, false on each return); its exit condition after its body (`lb`:
//! true leaves the loop, false runs the return body). A sequence is cut
//! into its statements (`exec` runs `SSeq{a, b}`'s parts with the same fuel
//! and budget, so the cut keeps the meaning). A call is not inlined: a
//! [`Calls`] gives its outcome. Fuel and the iteration budget are not
//! modelled here (the `lower-sim` documentation says how they agree).
//!
//! The state is `crate::core_exec`'s (words, park flags, data memory). A
//! segment's stops are its events in run order: the start's checks (a
//! parked read, then the assertion), each statement's (`crate::core_state`)
//! and each call's, and the parked read of the `if` condition or exit
//! condition it ends at.

use crate::core_exec::Out;
use crate::core_state::{Store, check};
use crate::core_terms::{Exp, Form, Stmt};
use crate::core_word::{eval, truth};
use crate::machine::{self, Event};
use crate::smtlib::{Script, Sort, not};
use std::collections::HashMap;
use std::fmt;

/// A cut point of a form: where a segment starts or ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    /// The start of an `if`'s then-branch.
    ThenIn,
    /// The start of its else-branch.
    ElseIn,
    /// The end of its then-branch (its join, entered from there).
    ThenOut,
    /// The end of its else-branch.
    ElseOut,
    /// A loop's top, entered.
    Entry,
    /// A loop's top, returned to.
    Back,
    /// The code after a loop.
    Out,
    /// The start of a loop's return body.
    Ret,
}

/// Where a segment starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// The procedure's start.
    Begin,
    /// The start of form `k`'s then-branch (true) or else-branch (false).
    Arm(u32, bool),
    /// Form `k`'s join; the `Bool` that the run came from the then-branch.
    Join(u32, String),
    /// Form `k`'s top; the `Bool` that the run enters the loop (`first`).
    Top(u32, String),
    /// The code after loop `k`.
    Out(u32),
    /// The start of loop `k`'s return body.
    Ret(u32),
}

/// Where a segment ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// The procedure's end.
    End,
    /// A cut point of a form.
    At(Form, Role),
}

/// What a call does, as the certificate's [`Calls`] gives it.
#[derive(Clone, Debug)]
pub struct Called {
    /// The callee's outcome: `ok`, the stop's reason, the end store.
    pub out: Out,
}

/// The outcome of each call a segment makes, in order.
pub trait Calls {
    /// The outcome of `call` (`uncall` when `uncall`) of procedure `proc`
    /// on the store `args` (its words, park flags and memory).
    fn call(&mut self, s: &mut Script, uncall: bool, proc: usize, args: &Out) -> Called;
}

/// A segment's run.
#[derive(Clone, Debug)]
pub struct Ran {
    /// Its stop events in run order (the module documentation).
    pub events: Vec<Event>,
    /// Its calls, in order.
    pub calls: Vec<Called>,
    /// Each way it ends: the `Bool` that it ends there, where, and the
    /// store there.
    pub exits: Vec<(String, Exit, Out)>,
}

/// Why a segment is not encoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegError(pub String);

impl fmt::Display for SegError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "core segment: {}", self.0)
    }
}

impl std::error::Error for SegError {}

/// What follows the last statement of a list.
#[derive(Clone, Copy, Debug)]
enum End {
    /// The procedure ends.
    Proc,
    /// An arm of form `k` ends (true: the then-branch).
    Arm(Form, bool),
    /// Loop `k`'s body ends: its exit condition.
    Body(Form),
    /// Loop `k`'s return body ends.
    Ret(Form),
}

/// A statement list: a body, an arm, a loop's body or return body.
struct List<'t> {
    items: Vec<&'t Stmt>,
    end: End,
}

/// Where a form is: its list and index, and the lists inside it (the
/// branches, or the body and the return body).
struct Place<'t> {
    list: usize,
    index: usize,
    stmt: &'t Stmt,
    kids: [usize; 2],
}

/// A procedure's term cut at its forms.
pub struct Cut<'t> {
    lists: Vec<List<'t>>,
    forms: HashMap<u32, Place<'t>>,
}

fn flatten<'t>(s: &'t Stmt, out: &mut Vec<&'t Stmt>) {
    match s {
        Stmt::Seq(a, b) => {
            flatten(a, out);
            flatten(b, out);
        }
        _ => out.push(s),
    }
}

impl<'t> Cut<'t> {
    /// The cut of the procedure body `body`.
    pub fn of(body: &'t Stmt) -> Cut<'t> {
        let mut c = Cut {
            lists: Vec::new(),
            forms: HashMap::new(),
        };
        c.list(body, End::Proc);
        c
    }

    fn list(&mut self, s: &'t Stmt, end: End) -> usize {
        let mut items = Vec::new();
        flatten(s, &mut items);
        let id = self.lists.len();
        self.lists.push(List {
            items: items.clone(),
            end,
        });
        for (index, item) in items.into_iter().enumerate() {
            let (form, kids) = match item {
                Stmt::If { t, f, form, .. } => (
                    form,
                    [
                        self.list(t, End::Arm(*form, true)),
                        self.list(f, End::Arm(*form, false)),
                    ],
                ),
                Stmt::Loop { b, r, form, .. } => (
                    form,
                    [
                        self.list(b, End::Body(*form)),
                        self.list(r, End::Ret(*form)),
                    ],
                ),
                _ => continue,
            };
            self.forms.insert(
                form.k,
                Place {
                    list: id,
                    index,
                    stmt: item,
                    kids,
                },
            );
        }
        id
    }

    /// Every form of the term, by number.
    pub fn forms(&self) -> impl Iterator<Item = &'t Stmt> + '_ {
        self.forms.values().map(|p| p.stmt)
    }

    fn place(&self, k: u32) -> Result<&Place<'t>, SegError> {
        self.forms
            .get(&k)
            .ok_or_else(|| SegError(format!("the term has no form {k}")))
    }

    /// Run the segment from `start` with the store `st`; each call's
    /// outcome comes from `calls`.
    pub fn run(
        &self,
        s: &mut Script,
        calls: &mut dyn Calls,
        start: &Start,
        st: &Out,
    ) -> Result<Ran, SegError> {
        let mut env = st.clone();
        let checks = |s: &mut Script, e: &Exp, env: &Out, want: Option<&str>| {
            let evs = check(e, &env.store, &env.parks, want)
                .ok_or_else(|| SegError(format!("{e:?} reads past the store")))?;
            Ok::<_, SegError>(
                evs.into_iter()
                    .map(|(c, k)| match c.as_str() {
                        "true" | "false" => (c, k),
                        _ => (s.define("g", Sort::Bool, &c), k),
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let (mut events, list, index) = match start {
            Start::Begin => (Vec::new(), 0, 0),
            Start::Arm(k, then) => {
                let p = self.place(*k)?;
                (Vec::new(), p.kids[usize::from(!then)], 0)
            }
            Start::Join(k, then) => {
                let p = self.place(*k)?;
                let Stmt::If { d, .. } = p.stmt else {
                    return Err(SegError(format!("form {k} is not an `if`")));
                };
                (checks(s, d, &env, Some(then))?, p.list, p.index + 1)
            }
            Start::Top(k, first) => {
                let p = self.place(*k)?;
                let Stmt::Loop { a, .. } = p.stmt else {
                    return Err(SegError(format!("form {k} is not a loop")));
                };
                (checks(s, a, &env, Some(first))?, p.kids[0], 0)
            }
            Start::Out(k) => {
                let p = self.place(*k)?;
                (Vec::new(), p.list, p.index + 1)
            }
            Start::Ret(k) => (Vec::new(), self.place(*k)?.kids[1], 0),
        };
        let mut done = Vec::new();
        let l = &self.lists[list];
        for item in l.items.iter().skip(index) {
            match item {
                Stmt::Skip => {}
                Stmt::Call(p) | Stmt::Uncall(p) => {
                    let c = calls.call(s, matches!(item, Stmt::Uncall(_)), *p, &env);
                    events.push((not(&c.out.ok), c.out.stop.clone()));
                    env = Out::with(c.out.store.clone(), c.out.parks.clone(), c.out.mem.clone());
                    done.push(c);
                }
                Stmt::If { c, form, .. } => {
                    events.extend(checks(s, c, &env, None)?);
                    let cond = s.define("g", Sort::Bool, &truth(&word(c, &env.store)?));
                    let exits = vec![
                        (cond.clone(), Exit::At(*form, Role::ThenIn), env.clone()),
                        (not(&cond), Exit::At(*form, Role::ElseIn), env),
                    ];
                    return Ok(Ran {
                        events,
                        calls: done,
                        exits,
                    });
                }
                Stmt::Loop { form, .. } => {
                    return Ok(Ran {
                        events,
                        calls: done,
                        exits: vec![("true".to_string(), Exit::At(*form, Role::Entry), env)],
                    });
                }
                Stmt::Seq(..) => return Err(SegError("a sequence after the cut".to_string())),
                _ => {
                    let fx = Store {
                        words: &env.store,
                        parks: &env.parks,
                        mem: env.mem.as_ref(),
                    }
                    .effect(item)
                    .ok_or_else(|| SegError(format!("{item:?} on the store")))?;
                    for (c, k) in fx.events {
                        events.push(match c.as_str() {
                            "true" | "false" => (c, k),
                            _ => (s.define("g", Sort::Bool, &c), k),
                        });
                    }
                    if let Some((x, w, p)) = fx.set {
                        env.store[x] = s.define("k", Sort::Bv(32), &w);
                        env.parks[x] = match p == machine::live() {
                            true => p,
                            false => s.define("p", machine::PARK, &p),
                        };
                    }
                    if let (Some(a), Some(m)) = (fx.mem, env.mem.as_mut()) {
                        m.array = s.define("m", Sort::Mem, &a);
                    }
                }
            }
        }
        let to = |form, role, env| vec![("true".to_string(), Exit::At(form, role), env)];
        let exits = match l.end {
            End::Proc => vec![("true".to_string(), Exit::End, env)],
            End::Arm(form, true) => to(form, Role::ThenOut, env),
            End::Arm(form, false) => to(form, Role::ElseOut, env),
            End::Ret(form) => to(form, Role::Back, env),
            End::Body(form) => {
                let Stmt::Loop { c, .. } = self.place(form.k)?.stmt else {
                    return Err(SegError(format!("form {} is not a loop", form.k)));
                };
                events.extend(checks(s, c, &env, None)?);
                let done = s.define("g", Sort::Bool, &truth(&word(c, &env.store)?));
                vec![
                    (done.clone(), Exit::At(form, Role::Out), env.clone()),
                    (not(&done), Exit::At(form, Role::Ret), env),
                ]
            }
        };
        Ok(Ran {
            events,
            calls: done,
            exits,
        })
    }
}

/// The word of `e` on `env`.
fn word(e: &Exp, env: &[String]) -> Result<String, SegError> {
    eval(e, env).ok_or_else(|| SegError(format!("{e:?} reads past the store")))
}
