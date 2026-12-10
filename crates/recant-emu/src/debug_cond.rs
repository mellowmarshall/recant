use std::fmt;

use crate::asm_operand::{Labels, eval, reg_named};
use crate::debug_cond_lex::{Token, lex};
use crate::debug_fmt::park_name;
use crate::isa::Reg;
use crate::machine::{LIVE, Machine, NULL_ZERO, PEAK};

const MAX_DEPTH: usize = 64;

#[doc = "A value a condition reads from the machine, or a literal."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operand {
    #[doc = "A register value."]
    Reg(u8),
    #[doc = "A data memory word."]
    Mem(u32),
    #[doc = "The park flag of a register."]
    Park(u8),
    #[doc = "The program counter."]
    Pc,
    #[doc = "The branch register."]
    Br,
    #[doc = "A 32-bit word literal, stored as two's complement."]
    Int(u32),
    #[doc = "A park flag literal: `Live`, `Peak` or `NullZero`."]
    Flag(u32),
}

#[doc = "A comparison operator."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    #[doc = "`==`"]
    Eq,
    #[doc = "`!=`"]
    Ne,
    #[doc = "`<`, signed"]
    Lt,
    #[doc = "`<=`, signed"]
    Le,
    #[doc = "`>`, signed"]
    Gt,
    #[doc = "`>=`, signed"]
    Ge,
}

#[doc = "A boolean condition over the machine state, for conditional breakpoints, watchpoints and `until`."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    #[doc = "A comparison of two operands."]
    Cmp(Operand, CmpOp, Operand),
    #[doc = "Logical negation."]
    Not(Box<Cond>),
    #[doc = "Logical and of a flat chain of two or more terms."]
    And(Vec<Cond>),
    #[doc = "Logical or of a flat chain of two or more terms."]
    Or(Vec<Cond>),
}

impl Operand {
    fn is_flag(self) -> bool {
        matches!(self, Self::Park(_) | Self::Flag(_))
    }

    #[doc = "Whether the operand is a literal rather than a machine value."]
    pub fn is_literal(self) -> bool {
        matches!(self, Self::Int(_) | Self::Flag(_))
    }

    #[doc = "Parse one machine value: `rN`, `mem[ADDR]`, `park[rN]`, `pc` or `br`. Reject literals."]
    pub fn parse_target(text: &str, machine: &Machine) -> Result<Self, String> {
        let operand = Self::parse(text, machine)?;
        if operand.is_literal() {
            return Err(format!(
                "'{text}' is a literal: expected rN, mem[ADDR], park[rN], pc, br or a condition"
            ));
        }
        Ok(operand)
    }

    #[doc = "The operand's current word. Out-of-range machine values read 0."]
    pub fn value(self, machine: &Machine) -> u32 {
        match self {
            Self::Reg(r) => Reg::new(r.into()).map_or(0, |r| machine.reg(r)),
            Self::Mem(addr) => machine.mem.get(addr as usize).copied().unwrap_or(0),
            Self::Park(r) => machine.park.get(r as usize).copied().unwrap_or(0),
            Self::Pc => machine.pc,
            Self::Br => machine.br,
            Self::Int(word) | Self::Flag(word) => word,
        }
    }

    pub(crate) fn parse(text: &str, machine: &Machine) -> Result<Self, String> {
        let bracket = |prefix| text.strip_prefix(prefix).and_then(|t| t.strip_suffix(']'));
        let register = |name: &str, limit: usize| {
            let r = reg_named(name.trim())
                .ok_or_else(|| format!("invalid register '{}' (expected r0..r31)", name.trim()))?;
            if r.index() >= limit {
                return Err(format!("register {r} is outside the machine's state"));
            }
            Ok(r.bits() as u8)
        };
        if let Some(addr) = bracket("mem[") {
            let addr = eval(addr, &Labels::new())?;
            return match u32::try_from(addr) {
                Ok(a) if (a as usize) < machine.mem.len() => Ok(Self::Mem(a)),
                _ => Err(format!("mem[{addr}] is outside data memory")),
            };
        }
        if let Some(name) = bracket("park[") {
            return register(name, machine.park.len()).map(Self::Park);
        }
        match text {
            "pc" => return Ok(Self::Pc),
            "br" => return Ok(Self::Br),
            "Live" => return Ok(Self::Flag(LIVE)),
            "Peak" => return Ok(Self::Flag(PEAK)),
            "NullZero" => return Ok(Self::Flag(NULL_ZERO)),
            _ => {}
        }
        if text.starts_with(['r', 'R']) {
            return register(text, machine.regs.len()).map(Self::Reg);
        }
        int(text).map(Self::Int).ok_or_else(|| {
            if text.starts_with(|c: char| c == '-' || c.is_ascii_digit()) {
                return format!(
                    "invalid integer '{text}': expected decimal or 0x hex in -2147483648..=4294967295"
                );
            }
            format!(
                "invalid operand '{text}': expected rN, mem[ADDR], park[rN], pc, br, a 32-bit integer, Live, Peak or NullZero"
            )
        })
    }
}

fn int(text: &str) -> Option<u32> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let magnitude = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
            i64::from_str_radix(hex, 16).ok()?
        }
        Some(_) => return None,
        None if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
            digits.parse::<i64>().ok()?
        }
        None => return None,
    };
    let value = if negative { -magnitude } else { magnitude };
    (i64::from(i32::MIN)..=i64::from(u32::MAX))
        .contains(&value)
        .then_some(value as u32)
}

impl CmpOp {
    fn test(self, a: u32, b: u32) -> bool {
        let (x, y) = (a as i32, b as i32);
        match self {
            Self::Eq => a == b,
            Self::Ne => a != b,
            Self::Lt => x < y,
            Self::Le => x <= y,
            Self::Gt => x > y,
            Self::Ge => x >= y,
        }
    }
}

impl Cond {
    #[doc = "Parse a condition and check its operands against the machine's state."]
    pub fn parse(text: &str, machine: &Machine) -> Result<Self, String> {
        let tokens = lex(text)?;
        if tokens.is_empty() {
            return Err("empty condition: expected e.g. r1 == 0".into());
        }
        let mut parser = Parser {
            tokens: &tokens,
            at: 0,
            depth: 0,
            machine,
        };
        let cond = parser.or()?;
        match parser.peek() {
            None => Ok(cond),
            Some(Token::Close) => Err("unmatched ')'".into()),
            Some(token) => Err(format!("unexpected '{token}' after condition")),
        }
    }

    #[doc = "Evaluate the condition on the machine."]
    pub fn holds(&self, machine: &Machine) -> bool {
        match self {
            Self::Cmp(a, op, b) => op.test(a.value(machine), b.value(machine)),
            Self::Not(c) => !c.holds(machine),
            Self::And(terms) => terms.iter().all(|c| c.holds(machine)),
            Self::Or(terms) => terms.iter().any(|c| c.holds(machine)),
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Self::Or(..) => 0,
            Self::And(..) => 1,
            Self::Not(_) | Self::Cmp(..) => 2,
        }
    }
}

fn chain(mut terms: Vec<Cond>, join: fn(Vec<Cond>) -> Cond) -> Cond {
    if terms.len() == 1 {
        return terms.swap_remove(0);
    }
    join(terms)
}

struct Parser<'a> {
    tokens: &'a [Token],
    at: usize,
    depth: usize,
    machine: &'a Machine,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn eat(&mut self, token: &Token) -> bool {
        let found = self.peek() == Some(token);
        self.at += usize::from(found);
        found
    }

    fn or(&mut self) -> Result<Cond, String> {
        let mut terms = vec![self.and()?];
        while self.eat(&Token::Or) {
            terms.push(self.and()?);
        }
        Ok(chain(terms, Cond::Or))
    }

    fn and(&mut self) -> Result<Cond, String> {
        let mut terms = vec![self.unary()?];
        while self.eat(&Token::And) {
            terms.push(self.unary()?);
        }
        Ok(chain(terms, Cond::And))
    }

    fn unary(&mut self) -> Result<Cond, String> {
        let nested = matches!(self.peek(), Some(Token::Not | Token::Open));
        if !nested {
            return self.compare();
        }
        if self.depth >= MAX_DEPTH {
            return Err("condition is nested too deeply".into());
        }
        self.depth += 1;
        let cond = self.nested();
        self.depth -= 1;
        cond
    }

    fn nested(&mut self) -> Result<Cond, String> {
        if self.eat(&Token::Not) {
            return Ok(Cond::Not(Box::new(self.unary()?)));
        }
        self.at += 1;
        let cond = self.or()?;
        if !self.eat(&Token::Close) {
            return Err("missing ')'".into());
        }
        Ok(cond)
    }

    fn operand(&mut self) -> Result<(Operand, String), String> {
        match self.peek() {
            Some(Token::Atom(text)) => {
                let text = text.clone();
                self.at += 1;
                Ok((Operand::parse(&text, self.machine)?, text))
            }
            Some(token) => Err(format!("expected an operand, found '{token}'")),
            None => Err("expected an operand at end of condition".into()),
        }
    }

    fn compare(&mut self) -> Result<Cond, String> {
        let (left, text) = self.operand()?;
        let op = match self.peek() {
            Some(&Token::Cmp(op)) => op,
            _ => {
                return Err(format!(
                    "expected a comparison after '{text}' (e.g. {text} == 0)"
                ));
            }
        };
        self.at += 1;
        let (right, _) = self.operand()?;
        if left.is_literal() && right.is_literal() {
            return Err(format!(
                "cannot compare two literals: '{left} {op} {right}' needs a machine value"
            ));
        }
        if left.is_flag() != right.is_flag() {
            return Err(format!(
                "cannot compare a park flag with a word in '{left} {op} {right}'"
            ));
        }
        if left.is_flag() && !matches!(op, CmpOp::Eq | CmpOp::Ne) {
            return Err(format!(
                "park flags only support == and != in '{left} {op} {right}'"
            ));
        }
        Ok(Cond::Cmp(left, op, right))
    }
}

impl fmt::Display for Operand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Reg(r) => write!(f, "r{r}"),
            Self::Mem(addr) => write!(f, "mem[{addr}]"),
            Self::Park(r) => write!(f, "park[r{r}]"),
            Self::Pc => write!(f, "pc"),
            Self::Br => write!(f, "br"),
            Self::Int(word) => write!(f, "{}", word as i32),
            Self::Flag(word) => write!(f, "{}", park_name(word)),
        }
    }
}

impl fmt::Display for CmpOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        })
    }
}

impl fmt::Display for Cond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let chain = |f: &mut fmt::Formatter<'_>, terms: &[Cond], join: &str, min: u8| {
            for (index, c) in terms.iter().enumerate() {
                if index > 0 {
                    f.write_str(join)?;
                }
                if c.rank() < min {
                    write!(f, "({c})")?;
                } else {
                    write!(f, "{c}")?;
                }
            }
            Ok(())
        };
        match self {
            Self::Cmp(a, op, b) => write!(f, "{a} {op} {b}"),
            Self::Not(c) if matches!(**c, Self::Not(_)) => write!(f, "!{c}"),
            Self::Not(c) => write!(f, "!({c})"),
            Self::And(terms) => chain(f, terms, " && ", 2),
            Self::Or(terms) => chain(f, terms, " || ", 1),
        }
    }
}
