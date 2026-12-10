use super::{
    cmd::index,
    cond_enum::{self, Rhs},
    cond_lex::{self, Op, Tok},
    engine::Session,
    path::{self, Host},
};
use crate::{named_store, named_store_render::scalar_int};
use recant_mir::interp::State;

const MAX_DEPTH: usize = 64;
const SHAPE: &str = "expected LHS OP RHS";
const OR: u8 = 0;
const AND: u8 = 1;
const CMP: u8 = 2;
const UNIT: u8 = 3;

enum Operand {
    Word(&'static str, Vec<usize>),
    Int(i128),
    Bool(bool),
}

enum Expr {
    Cmp(Operand, Op, Operand),
    Not(Box<Expr>),
    All(Vec<Expr>),
    Any(Vec<Expr>),
}

pub(super) struct Condition {
    expr: Expr,
    pub text: String,
}

struct Node {
    expr: Expr,
    text: String,
    rank: u8,
}

struct Parser<'a> {
    text: &'a str,
    toks: Vec<Tok<'a>>,
    pos: usize,
    depth: usize,
    s: &'a Session,
    host: &'a Host,
}

fn malformed(text: &str, detail: &str) -> String {
    format!("malformed condition `{text}`: {detail}")
}

pub(super) fn parse(text: &str, s: &Session, host: &Host) -> Result<Condition, String> {
    let toks = cond_lex::tokens(text).map_err(|detail| malformed(text, &detail))?;
    let mut p = Parser {
        text,
        toks,
        pos: 0,
        depth: 0,
        s,
        host,
    };
    let node = p.chain(OR)?;
    match p.peek() {
        Some(tok) => Err(p.bad(&format!("unexpected `{}`", tok.text()))),
        None => Ok(Condition {
            expr: node.expr,
            text: node.text,
        }),
    }
}

fn wrap(node: &Node, rank: u8) -> String {
    match node.rank < rank {
        true => format!("({})", node.text),
        false => node.text.clone(),
    }
}

impl<'a> Parser<'a> {
    fn bad(&self, detail: &str) -> String {
        malformed(self.text, detail)
    }

    fn peek(&self) -> Option<Tok<'a>> {
        self.toks.get(self.pos).copied()
    }

    fn enter(&mut self) -> Result<(), String> {
        self.pos += 1;
        self.depth += 1;
        match self.depth > MAX_DEPTH {
            true => Err(self.bad(&format!("more than {MAX_DEPTH} nested `(` or `!`"))),
            false => Ok(()),
        }
    }

    fn chain(&mut self, rank: u8) -> Result<Node, String> {
        let mut nodes = vec![self.link(rank)?];
        while matches!(
            (rank, self.peek()),
            (OR, Some(Tok::Or)) | (AND, Some(Tok::And))
        ) {
            self.pos += 1;
            nodes.push(self.link(rank)?);
        }
        if nodes.len() == 1 {
            return nodes.pop().ok_or_else(|| self.bad(SHAPE));
        }
        let sep = if rank == OR { " || " } else { " && " };
        let text = nodes
            .iter()
            .map(|n| wrap(n, rank))
            .collect::<Vec<_>>()
            .join(sep);
        let parts = nodes.into_iter().map(|n| n.expr).collect();
        Ok(Node {
            expr: if rank == OR {
                Expr::Any(parts)
            } else {
                Expr::All(parts)
            },
            text,
            rank,
        })
    }

    fn link(&mut self, rank: u8) -> Result<Node, String> {
        match rank {
            OR => self.chain(AND),
            _ => self.unary(),
        }
    }

    fn unary(&mut self) -> Result<Node, String> {
        match self.peek() {
            Some(Tok::Not) => {
                self.enter()?;
                let inner = self.unary()?;
                self.depth -= 1;
                Ok(Node {
                    text: format!("!{}", wrap(&inner, UNIT)),
                    expr: Expr::Not(Box::new(inner.expr)),
                    rank: UNIT,
                })
            }
            Some(Tok::Open) => {
                self.enter()?;
                let inner = self.chain(OR)?;
                if !matches!(self.peek(), Some(Tok::Close)) {
                    return Err(self.bad("missing `)`"));
                }
                self.pos += 1;
                self.depth -= 1;
                Ok(inner)
            }
            Some(Tok::Atom(lhs)) => {
                self.pos += 1;
                let Some(Tok::Cmp(sym, op)) = self.peek() else {
                    return self.flag(lhs);
                };
                let Some(Tok::Atom(rhs)) = self.toks.get(self.pos + 1).copied() else {
                    return Err(self.bad(SHAPE));
                };
                self.pos += 2;
                Ok(Node {
                    expr: self.comparison(lhs, sym, op, rhs)?,
                    text: format!("{lhs} {sym} {rhs}"),
                    rank: CMP,
                })
            }
            _ => Err(self.bad(SHAPE)),
        }
    }

    fn flag(&self, atom: &str) -> Result<Node, String> {
        let place = match literal(atom) || atom.contains("::") {
            true => None,
            false => word(atom, self.s, self.host).ok(),
        };
        match place {
            Some(("bool", slots)) => Ok(Node {
                expr: Expr::Cmp(Operand::Word("bool", slots), Op::Ne, Operand::Int(0)),
                text: atom.into(),
                rank: UNIT,
            }),
            _ => Err(malformed(atom, SHAPE)),
        }
    }

    fn operand(&self, text: &str) -> Result<Operand, String> {
        Ok(match text {
            "true" => Operand::Bool(true),
            "false" => Operand::Bool(false),
            t if literal(t) => Operand::Int(
                named_store::integer(t)
                    .ok_or_else(|| format!("`{t}` is not a decimal or 0x hex integer"))?,
            ),
            t => {
                let (ty, slots) = word(t, self.s, self.host)?;
                Operand::Word(ty, slots)
            }
        })
    }

    fn comparison(&self, lhs: &str, sym: &str, op: Op, rhs: &str) -> Result<Expr, String> {
        if let Some(found) = cond_enum::parse(lhs, rhs, sym, self.s, self.host) {
            let (slots, other) = found?;
            let other = match other {
                Rhs::Slots(slots) => Operand::Word("u32", slots),
                Rhs::Tag(n) => Operand::Int(n.into()),
            };
            return Ok(Expr::Cmp(Operand::Word("u32", slots), op, other));
        }
        let (l, r) = (self.operand(lhs)?, self.operand(rhs)?);
        let ordered = !matches!(op, Op::Eq | Op::Ne);
        match (&l, &r) {
            (Operand::Word(lty, _), Operand::Word(rty, _)) => {
                if (*lty == "bool") != (*rty == "bool") {
                    return Err(format!(
                        "type mismatch: `{lhs}` is {lty} but `{rhs}` is {rty}"
                    ));
                }
                refuse_bool_order(lhs, lty, sym, ordered)?;
            }
            (Operand::Word(ty, _), lit) => fits(lhs, ty, rhs, lit, sym, ordered)?,
            (lit, Operand::Word(ty, _)) => fits(rhs, ty, lhs, lit, sym, ordered)?,
            _ => {
                return Err(format!(
                    "`{lhs}` and `{rhs}` are both literals: compare a variable or memory cell"
                ));
            }
        }
        Ok(Expr::Cmp(l, op, r))
    }
}

fn literal(atom: &str) -> bool {
    matches!(atom, "true" | "false") || atom.starts_with(|c: char| c.is_ascii_digit() || c == '-')
}

fn refuse_bool_order(place: &str, ty: &str, sym: &str, ordered: bool) -> Result<(), String> {
    match ty == "bool" && ordered {
        true => Err(format!("`{sym}` does not apply to bool `{place}`")),
        false => Ok(()),
    }
}

fn fits(
    place: &str,
    ty: &str,
    text: &str,
    lit: &Operand,
    sym: &str,
    ordered: bool,
) -> Result<(), String> {
    let is_bool = ty == "bool";
    match lit {
        Operand::Bool(_) if !is_bool => {}
        Operand::Int(_) if is_bool => {}
        Operand::Int(n) => {
            let (lo, hi) = named_store::range(ty);
            return match (lo..=hi).contains(n) {
                true => Ok(()),
                false => Err(format!("{text} is out of range for {ty} ({lo}..={hi})")),
            };
        }
        _ => return refuse_bool_order(place, ty, sym, ordered),
    }
    Err(format!(
        "type mismatch: `{place}` is {ty} but `{text}` is not"
    ))
}

fn word(text: &str, s: &Session, host: &Host) -> Result<(&'static str, Vec<usize>), String> {
    if let Some(addr) = text.strip_prefix("m[").and_then(|r| r.strip_suffix(']')) {
        let addr = index(addr)?;
        if addr >= s.state.mem.len() {
            return Err(format!("memory address `{text}` is out of range"));
        }
        return Ok(("u32", vec![s.names.len() + addr]));
    }
    let typed = path::layout(host).and_then(|l| path::resolve(l, &s.names, text));
    match typed {
        Ok(t) => {
            let ty = t.scalar().ok_or_else(|| {
                format!("`{text}` is not a scalar: a condition compares one scalar value")
            })?;
            Ok((ty, t.slots()?))
        }
        Err(e) => s
            .names
            .iter()
            .position(|n| n == text)
            .map(|i| ("u32", vec![i]))
            .ok_or(e),
    }
}

fn value(operand: &Operand, state: &State) -> i128 {
    match operand {
        Operand::Word(ty, slots) => {
            let words: Vec<u32> = slots
                .iter()
                .map(|&slot| match state.vars.get(slot) {
                    Some(cell) => cell.w,
                    None => state.mem.get(slot - state.vars.len()).copied().unwrap_or(0),
                })
                .collect();
            scalar_int(ty, &words)
        }
        Operand::Int(n) => *n,
        Operand::Bool(b) => (*b).into(),
    }
}

fn holds(expr: &Expr, state: &State) -> bool {
    match expr {
        Expr::Cmp(lhs, op, rhs) => {
            let (l, r) = (value(lhs, state), value(rhs, state));
            match op {
                Op::Eq => l == r,
                Op::Ne => l != r,
                Op::Lt => l < r,
                Op::Le => l <= r,
                Op::Gt => l > r,
                Op::Ge => l >= r,
            }
        }
        Expr::Not(inner) => !holds(inner, state),
        Expr::All(parts) => parts.iter().all(|p| holds(p, state)),
        Expr::Any(parts) => parts.iter().any(|p| holds(p, state)),
    }
}

impl Condition {
    pub fn holds(&self, state: &State) -> bool {
        holds(&self.expr, state)
    }
}
