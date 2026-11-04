//! The labels the lowering states for each `if` and loop, as the
//! `lower-sim` certificate reads them (`crate::sim_lower`): a [`Pairing`]
//! of each form of a procedure's core terms with its labels
//! ([`recant_mir::lower::if_labels`], [`recant_mir::lower::loop_labels`]),
//! the cut point each label names, and the check in code that the fuel
//! argument needs (every loop form's top and exit are R-MIR loop forks with
//! its labels, and every R-MIR loop fork is one of these).
//!
//! The inverse of a procedure has the same labels with each block's head
//! and tail swapped, and core.bend's `inv` keeps each form's arms and
//! bodies, so for an inverted form the entries and exits swap
//! ([`Pairing::label`]).

use crate::core_seg::{Cut, Role};
use crate::core_terms::{Form, Stmt};
use crate::sim_lower::LowerError;
use recant_mir::ir::{Label, Link, Proc, Region};
use recant_mir::lower::{IfLabels, LoopLabels, if_labels, loop_labels};
use std::collections::HashMap;

/// The labels of one form, as the lowering states them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Labels {
    /// An `if`'s.
    If(IfLabels),
    /// A loop's.
    Loop(LoopLabels),
}

/// The labels of every form of a procedure, by its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pairing {
    /// Form `k`'s labels.
    pub forms: HashMap<u32, Labels>,
}

impl Pairing {
    /// The lowering's labels for the forms of `body`.
    pub fn of(body: &Stmt) -> Pairing {
        let forms = Cut::of(body)
            .forms()
            .filter_map(|s| match s {
                Stmt::If { form, .. } => Some((form.k, Labels::If(if_labels(form.k)))),
                Stmt::Loop { form, .. } => Some((form.k, Labels::Loop(loop_labels(form.k)))),
                _ => None,
            })
            .collect();
        Pairing { forms }
    }

    /// The label of cut point `role` of `form` (inverted forms swap their
    /// entries and exits, the module documentation).
    pub fn label(&self, form: Form, role: Role) -> Option<Label> {
        let inv = form.inverted;
        Some(match (self.forms.get(&form.k)?, role) {
            (Labels::If(l), Role::ThenIn) => [l.then_in, l.then_out][usize::from(inv)],
            (Labels::If(l), Role::ElseIn) => [l.else_in, l.else_out][usize::from(inv)],
            (Labels::If(l), Role::ThenOut) => [l.then_out, l.then_in][usize::from(inv)],
            (Labels::If(l), Role::ElseOut) => [l.else_out, l.else_in][usize::from(inv)],
            (Labels::Loop(l), Role::Entry) => [l.entry, l.out][usize::from(inv)],
            (Labels::Loop(l), Role::Back) => [l.back, l.ret][usize::from(inv)],
            (Labels::Loop(l), Role::Out) => [l.out, l.entry][usize::from(inv)],
            (Labels::Loop(l), Role::Ret) => [l.ret, l.back][usize::from(inv)],
            _ => return None,
        })
    }
}

/// The roles of each kind of form.
const IF_ROLES: [Role; 4] = [Role::ThenIn, Role::ElseIn, Role::ThenOut, Role::ElseOut];
const LOOP_ROLES: [Role; 4] = [Role::Entry, Role::Back, Role::Out, Role::Ret];

/// Each label of the pairing with its form and role.
pub(crate) fn roles(
    cut: &Cut,
    pairing: &Pairing,
) -> Result<HashMap<Label, (Form, Role)>, LowerError> {
    let mut out = HashMap::new();
    for s in cut.forms() {
        let (form, all) = match s {
            Stmt::If { form, .. } => (form, IF_ROLES),
            Stmt::Loop { form, .. } => (form, LOOP_ROLES),
            _ => continue,
        };
        for role in all {
            let l = pairing.label(*form, role).ok_or_else(|| {
                LowerError::Shape(format!("the pairing has no {role:?} for form {}", form.k))
            })?;
            if out.insert(l, (*form, role)).is_some() {
                return Err(LowerError::Shape(format!("L{} names two cut points", l.0)));
            }
        }
    }
    Ok(out)
}

/// The fuel argument's condition (the module documentation): every loop
/// form's top and exit are R-MIR loop forks with its labels, and every
/// R-MIR loop fork is one of these.
pub(crate) fn frames(p: &Proc, cut: &Cut, pairing: &Pairing) -> Result<(), LowerError> {
    let loops: Vec<Form> = cut
        .forms()
        .filter_map(|s| match s {
            Stmt::Loop { form, .. } => Some(*form),
            _ => None,
        })
        .collect();
    let mut want = Vec::new();
    for f in &loops {
        let l = |r| pairing.label(*f, r);
        let (Some(e), Some(b), Some(o), Some(r)) =
            (l(Role::Entry), l(Role::Back), l(Role::Out), l(Role::Ret))
        else {
            return Err(LowerError::Shape(format!("loop {} has no labels", f.k)));
        };
        want.push((true, [e, b]));
        want.push((false, [o, r]));
    }
    let mut got: Vec<(bool, [Label; 2])> = Vec::new();
    for b in &p.blocks {
        for (head, link) in [(true, &b.head), (false, &b.tail)] {
            if let Link::Fork(f) = link
                && f.region == Region::Loop
            {
                got.push((head, f.labels));
            }
        }
    }
    let key = |x: &(bool, [Label; 2])| (x.0, x.1[0].0, x.1[1].0);
    want.sort_by_key(key);
    got.sort_by_key(key);
    match want == got {
        true => Ok(()),
        false => Err(LowerError::Shape(format!(
            "{}: the loop forks are {got:?}, the loop forms' labels {want:?}",
            p.name
        ))),
    }
}
