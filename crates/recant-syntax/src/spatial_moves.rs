#![doc = "Track exclusive places across procedure boundaries without expanding calls or loops."]

use crate::borrow::Borrow;
use crate::engine::Cst;
use crate::grammar::Rule::*;
use crate::read::{Reader, kids};
use crate::spatial_check::ownership;
use crate::spatial_parse::state_id;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Access {
    Send,
    Recv,
    Park,
    Wake,
    Write,
}

impl Access {
    fn inverse(self) -> Self {
        match self {
            Self::Send => Self::Recv,
            Self::Recv => Self::Send,
            Self::Park => Self::Wake,
            Self::Wake => Self::Park,
            Self::Write => Self::Write,
        }
    }

    fn transfer(self) -> bool {
        matches!(self, Self::Send | Self::Recv)
    }
}

#[derive(Clone, Default)]
struct Trace {
    first: BTreeMap<Access, Span>,
    last: BTreeMap<Access, Span>,
    optional: bool,
    transfer: bool,
}

#[derive(Clone, Default)]
pub(crate) struct Moves(BTreeMap<String, Trace>);

fn spelling(r: &Reader<'_>, node: &Cst) -> String {
    r.toks[node.start..node.end]
        .iter()
        .map(|t| t.text.as_str())
        .collect()
}

fn operands(node: &Cst) -> impl Iterator<Item = &Cst> {
    node.kids
        .iter()
        .filter(|n| matches!(n.rule, Place | ArrayElement | SliceArgument))
}

struct Actual {
    place: String,
    offset: Option<String>,
}

impl Actual {
    fn new(r: &Reader<'_>, node: &Cst) -> Self {
        if node.rule == SliceArgument {
            Self {
                place: spelling(r, kids(node, Place)[0]),
                offset: Some(spelling(r, kids(node, Expression)[0])),
            }
        } else {
            Self {
                place: spelling(r, node),
                offset: None,
            }
        }
    }

    fn resolve(&self, suffix: &str) -> String {
        if let Some(start) = &self.offset
            && let Some(index) = suffix.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
        {
            let index = match (start.as_str(), index) {
                ("0", i) => i.to_owned(),
                (lo, "0") => lo.to_owned(),
                (lo, i) => lo
                    .parse::<u32>()
                    .ok()
                    .zip(i.parse::<u32>().ok())
                    .and_then(|(a, b)| a.checked_add(b))
                    .map_or_else(|| format!("({lo})+({i})"), |n| n.to_string()),
            };
            return format!("{}[{index}]", self.place);
        }
        format!("{}{suffix}", self.place)
    }
}

impl Moves {
    pub(crate) fn statement(r: &Reader<'_>, node: &Cst) -> Self {
        let access = match node.rule {
            ChannelStatement if r.toks[node.start].text == "send" => Access::Send,
            ChannelStatement => Access::Recv,
            ParkStatement => Access::Park,
            WakeStatement => Access::Wake,
            Update | Swap | IndexedSwap | SwapStatement | ArrayUpdate | ArrayExchange
            | ArrayXor | MemoryExchange | MemoryXor | InExchStatement | BurnStatement => {
                Access::Write
            }
            _ => return Self::default(),
        };
        let mut moves = Self::default();
        for place in operands(node).filter(|p| node.rule != ArrayXor || p.rule == Place) {
            let edge = BTreeMap::from([(access, r.span(node))]);
            moves.0.insert(
                spelling(r, place),
                Trace {
                    first: edge.clone(),
                    last: edge,
                    optional: false,
                    transfer: access.transfer(),
                },
            );
        }
        moves
    }

    pub(crate) fn append(&mut self, next: Self) -> Result<(), Diagnostic> {
        for (name, mut rhs) in next.0 {
            let Some(lhs) = self.0.get_mut(&name) else {
                self.0.insert(name, rhs);
                continue;
            };
            for (&op, &span) in &rhs.first {
                if op.transfer()
                    && (lhs.last.contains_key(&Access::Park) || lhs.last.contains_key(&op))
                {
                    return Err(ownership(
                        span,
                        format!(
                            "place `{name}` is parked or already transferred without being restored"
                        ),
                    ));
                }
            }
            if lhs.optional {
                lhs.first.extend(rhs.first);
            }
            if rhs.optional {
                rhs.last.extend(lhs.last.iter());
            }
            lhs.last = rhs.last;
            lhs.optional &= rhs.optional;
            lhs.transfer |= rhs.transfer;
        }
        Ok(())
    }

    pub(crate) fn branch(&mut self, other: Self) {
        for (name, trace) in &mut self.0 {
            trace.optional |= !other.0.contains_key(name);
        }
        for (name, trace) in other.0 {
            let target = self.0.entry(name).or_insert_with(|| Trace {
                optional: true,
                ..Trace::default()
            });
            target.first.extend(trace.first);
            target.last.extend(trace.last);
            target.optional |= trace.optional;
            target.transfer |= trace.transfer;
        }
    }

    pub(crate) fn forget(&mut self, binding: &str) {
        self.0
            .retain(|k, _| k != binding && !k.contains(&format!("[{binding}]")));
    }

    pub(crate) fn call(
        &mut self,
        r: &Reader<'_>,
        proc: &Cst,
        call: &Cst,
    ) -> Result<(), Diagnostic> {
        let params = kids(proc, ParameterList)
            .into_iter()
            .flat_map(|n| kids(n, Parameter));
        let args = kids(call, ArgumentList)
            .into_iter()
            .flat_map(|n| kids(n, Argument));
        let mut mapping = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let transfers = self.0.values().any(|v| v.transfer);
        for (param, arg) in params.zip(args) {
            let Some(decl) = kids(param, ParameterDeclaration)
                .first()
                .and_then(|d| d.kids.first())
            else {
                continue;
            };
            let Some(place) = operands(arg).next() else {
                continue;
            };
            if transfers && !seen.insert(spelling(r, place)) {
                return Err(ownership(
                    r.span(arg),
                    "channel procedure arguments alias the same place",
                ));
            }
            mapping.insert(spelling(r, state_id(decl)), Actual::new(r, place));
        }
        let mut resolved = BTreeMap::new();
        for (name, mut trace) in std::mem::take(&mut self.0) {
            let base = name.split(['[', '.']).next().unwrap_or_default();
            let name = mapping
                .get(base)
                .map_or_else(|| name.clone(), |a| a.resolve(&name[base.len()..]));
            if call.rule == UncallStatement {
                let inverse = |m: BTreeMap<Access, Span>| {
                    m.into_iter().map(|(a, s)| (a.inverse(), s)).collect()
                };
                (trace.first, trace.last) = (inverse(trace.last), inverse(trace.first));
            }
            if resolved.insert(name, trace).is_some() && transfers {
                return Err(ownership(
                    r.span(call),
                    "channel call aliases state used by its callee",
                ));
            }
        }
        self.0 = resolved;
        Ok(())
    }

    pub(crate) fn parameters(&self, r: &Reader<'_>, proc: &Cst) -> Result<(), Diagnostic> {
        for param in kids(proc, ParameterList)
            .into_iter()
            .flat_map(|p| kids(p, Parameter))
        {
            if !Borrow::read(param).shared() {
                continue;
            }
            let Some(decl) = kids(param, ParameterDeclaration)
                .first()
                .and_then(|d| d.kids.first())
            else {
                continue;
            };
            let name = spelling(r, state_id(decl));
            if self
                .0
                .iter()
                .any(|(k, v)| k.split(['[', '.']).next() == Some(&name) && v.transfer)
            {
                return Err(ownership(
                    r.span(param),
                    "a shared parameter cannot be transferred",
                ));
            }
        }
        Ok(())
    }
}
