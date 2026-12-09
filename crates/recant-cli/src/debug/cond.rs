use super::{
    cmd::index,
    cond_enum::{self, Rhs},
    engine::Session,
    path::{self, Host},
};
use crate::{named_store, named_store_render::scalar_int};
use recant_mir::interp::State;

#[derive(Clone, Copy)]
enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

const OPS: [(&str, Op); 6] = [
    ("==", Op::Eq),
    ("!=", Op::Ne),
    ("<=", Op::Le),
    (">=", Op::Ge),
    ("<", Op::Lt),
    (">", Op::Gt),
];

const OP_CHARS: [char; 4] = ['=', '!', '<', '>'];

enum Operand {
    Word(&'static str, Vec<usize>),
    Int(i128),
    Bool(bool),
}

pub(super) struct Condition {
    lhs: Operand,
    op: Op,
    rhs: Operand,
    pub text: String,
}

pub(super) fn parse(text: &str, s: &Session, host: &Host) -> Result<Condition, String> {
    let malformed = || format!("malformed condition `{text}`: expected LHS OP RHS");
    let pos = text.find(OP_CHARS).ok_or_else(malformed)?;
    let (sym, op) = OPS
        .iter()
        .find(|(sym, _)| text[pos..].starts_with(sym))
        .copied()
        .ok_or_else(malformed)?;
    let (lhs, rhs) = (text[..pos].trim(), text[pos + sym.len()..].trim());
    if [lhs, rhs]
        .iter()
        .any(|t| t.is_empty() || t.contains(char::is_whitespace) || t.contains(OP_CHARS))
    {
        return Err(malformed());
    }
    if let Some(found) = cond_enum::parse(lhs, rhs, sym, s, host) {
        let (slots, other) = found?;
        return Ok(Condition {
            lhs: Operand::Word("u32", slots),
            op,
            rhs: match other {
                Rhs::Slots(slots) => Operand::Word("u32", slots),
                Rhs::Tag(n) => Operand::Int(n.into()),
            },
            text: format!("{lhs} {sym} {rhs}"),
        });
    }
    let (lty, lslots) = word(lhs, s, host)?;
    let bool_lhs = lty == "bool";
    let rhs_operand = match rhs {
        "true" => Operand::Bool(true),
        "false" => Operand::Bool(false),
        t if t.starts_with(|c: char| c.is_ascii_digit() || c == '-') => Operand::Int(
            named_store::integer(t)
                .ok_or_else(|| format!("`{t}` is not a decimal or 0x hex integer"))?,
        ),
        t => {
            let (ty, slots) = word(t, s, host)?;
            Operand::Word(ty, slots)
        }
    };
    let mismatch = || format!("type mismatch: `{lhs}` is {lty} but `{rhs}` is not");
    match &rhs_operand {
        Operand::Bool(_) if !bool_lhs => return Err(mismatch()),
        Operand::Int(_) if bool_lhs => return Err(mismatch()),
        Operand::Int(n) => {
            let (lo, hi) = named_store::range(lty);
            if !(lo..=hi).contains(n) {
                return Err(format!("{rhs} is out of range for {lty} ({lo}..={hi})"));
            }
        }
        Operand::Word(ty, _) if (*ty == "bool") != bool_lhs => {
            return Err(format!(
                "type mismatch: `{lhs}` is {lty} but `{rhs}` is {ty}"
            ));
        }
        _ => {}
    }
    if bool_lhs && !matches!(op, Op::Eq | Op::Ne) {
        return Err(format!("`{sym}` does not apply to bool `{lhs}`"));
    }
    Ok(Condition {
        lhs: Operand::Word(lty, lslots),
        op,
        rhs: rhs_operand,
        text: format!("{lhs} {sym} {rhs}"),
    })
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

impl Condition {
    pub fn holds(&self, state: &State) -> bool {
        let (l, r) = (value(&self.lhs, state), value(&self.rhs, state));
        match self.op {
            Op::Eq => l == r,
            Op::Ne => l != r,
            Op::Lt => l < r,
            Op::Le => l <= r,
            Op::Gt => l > r,
            Op::Ge => l >= r,
        }
    }
}
