//! The lowering rules: one table, [`RULES`], of every piece of
//! straight-line PISA-T code that selection ([`crate::select`]) and spilling
//! ([`crate::spill`]) emit, each with its R-MIR meaning. It is the one
//! source of that code: an [`Op`](crate::op::Op) is a rule instance
//! ([`Inst`]), and its asm text is the rule's template with the instance's
//! operands put in ([`Inst::text`]). The backend records the instances of
//! every statement and condition it emits ([`crate::Step`]); recant-smt
//! proves each rule once, as a QF_BV identity, and checks a compiled
//! program structurally against the recorded instances (its README,
//! Structural backend check).
//!
//! A template names its operands by role: `d` the register the rule
//! changes, `a` and `b` registers it reads, and `w`, `m` and `c` temporaries
//! that must hold 0 before the code and hold 0 again after it. `k` is the
//! immediate. In a template, `{d}` is the operand's register, `{k}` the
//! immediate in decimal (an `ADDI` immediate as a signed number).
//!
//! The control-flow templates are the table's other part, [`flows`].

pub mod flows;

use recant_emu::isa::Reg;
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};

/// What a rule's code does, in R-MIR terms, to the registers of its roles.
#[derive(Clone, Copy)]
pub enum Meaning {
    /// `d op= e`: `e` reads `a` as `Value(0)` and `b` as `Value(1)`; the
    /// function gives `e` for the immediate `k` as an expression: its
    /// literal in an instance, a free word in the rule's lemma (recant-smt
    /// `backend_consts`).
    Update(UpdateOp, fn(Expr) -> Expr),
    /// `d ^= a` shifted by `k`. R-MIR shifts by a number: for the literal
    /// `k` of an instance, the shift by it; for any other `k` (a free word
    /// in the rule's lemma, recant-smt `backend_consts`), the 32 shifts by
    /// a number, each kept where `k` is that number ([`shifted_by`]).
    Shift(ShiftOp),
    /// `d := -d` (no R-MIR update: half of `x -= y * z`).
    Negate,
    /// `d, a := a, d`.
    Swap,
    /// `d, [a] := [a], d`: a spill move with the data word at the address
    /// in `a`.
    Exch,
}

impl Meaning {
    /// `d op= e` for the immediate `k`, an expression (the literal of an
    /// instance, or a free word in a lemma); `None` for a meaning that is
    /// no update.
    pub fn update(&self, k: Expr) -> Option<(UpdateOp, Expr)> {
        match (*self, k) {
            (Meaning::Update(op, e), k) => Some((op, e(k))),
            (Meaning::Shift(op), Expr::Lit(n)) => Some((UpdateOp::Xor, Expr::Shift(op, val(0), n))),
            (Meaning::Shift(op), k) => Some((UpdateOp::Xor, shifted_by(op, k))),
            _ => None,
        }
    }
}

/// `a` (`Value(0)`) shifted by the word `k`, in R-MIR, whose shift amount
/// is a number: the `|` of the 32 products `(k == n) * (a shifted by n)`,
/// n below 32. For every word `k` exactly one factor `k == n` is 1 when
/// `k` < 32, and none is when `k` ≥ 32, so its value is `a` shifted by `k`
/// (R-MIR's shift by 32 or more is 0).
pub fn shifted_by(op: ShiftOp, k: Expr) -> Expr {
    (0..32)
        .map(|n| {
            let is = Expr::Bin(BinOp::Eq, Box::new(k.clone()), Box::new(Expr::Lit(n)));
            Expr::Bin(
                BinOp::Mul,
                Box::new(is),
                Box::new(Expr::Shift(op, val(0), n)),
            )
        })
        .reduce(|x, y| Expr::Bin(BinOp::Or, Box::new(x), Box::new(y)))
        .expect("32 shifts")
}

/// One lowering rule.
#[derive(Clone, Copy)]
pub struct Rule {
    /// Its name, which an instance cites.
    pub name: &'static str,
    /// The roles of its register operands, in operand order.
    pub roles: &'static [&'static str],
    /// What its code does.
    pub meaning: Meaning,
    /// Its code: PISA-T asm lines over the roles and `k`.
    pub code: &'static [&'static str],
}

impl Rule {
    /// Is role `i` a temporary (0 before and after)?
    pub fn is_temp(&self, i: usize) -> bool {
        matches!(self.roles[i], "w" | "m" | "c")
    }

    /// Is its immediate written as a signed number (an `ADDI` immediate,
    /// which an instance's `k` holds sign-extended to 32 bits)?
    pub fn signed(&self) -> bool {
        self.name == "addi"
    }
}

fn val(i: u32) -> Box<Expr> {
    Box::new(Expr::Val(Value(i)))
}

fn bin(op: BinOp) -> Expr {
    Expr::Bin(op, val(0), val(1))
}

/// One mark, conditional rotation and unmark of the rotation by a register
/// (`x rotl= e`, spec/core/README.md): `c` is 0 exactly when bit i of `a`
/// is set, and then `d` turns by 2^i.
macro_rules! rot_bit {
    ($rot:literal, $bit:literal) => {
        concat!(
            "XORI {m}, ",
            $bit,
            "\nANDX {c}, {a}, {m}\nXOR {c}, {m}\nBNZ {c}, 2\n",
            $rot,
            " {d}, ",
            $bit,
            "\nCBNZ {c}, 2\nXOR {c}, {m}\nANDX {c}, {a}, {m}\nXORI {m}, ",
            $bit
        )
    };
}

/// The lowering rules.
pub const RULES: &[Rule] = &[
    Rule {
        name: "add",
        roles: &["d", "a"],
        meaning: Meaning::Update(UpdateOp::Add, |_| Expr::Val(Value(0))),
        code: &["ADD {d}, {a}"],
    },
    Rule {
        name: "sub",
        roles: &["d", "a"],
        meaning: Meaning::Update(UpdateOp::Sub, |_| Expr::Val(Value(0))),
        code: &["SUB {d}, {a}"],
    },
    Rule {
        name: "xor",
        roles: &["d", "a"],
        meaning: Meaning::Update(UpdateOp::Xor, |_| Expr::Val(Value(0))),
        code: &["XOR {d}, {a}"],
    },
    Rule {
        name: "neg",
        roles: &["d"],
        meaning: Meaning::Negate,
        code: &["NEG {d}"],
    },
    Rule {
        name: "addi",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Add, |k| k),
        code: &["ADDI {d}, {k}"],
    },
    Rule {
        name: "xori",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Xor, |k| k),
        code: &["XORI {d}, {k}"],
    },
    Rule {
        name: "xorhi",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Xor, |k| {
            Expr::Shift(ShiftOp::Left, Box::new(k), 16)
        }),
        code: &["ROTL {d}, 16", "XORI {d}, {k}", "ROTR {d}, 16"],
    },
    Rule {
        name: "andx",
        roles: &["d", "a", "b"],
        meaning: Meaning::Update(UpdateOp::Xor, |_| bin(BinOp::And)),
        code: &["ANDX {d}, {a}, {b}"],
    },
    Rule {
        name: "orx",
        roles: &["d", "a", "b"],
        meaning: Meaning::Update(UpdateOp::Xor, |_| bin(BinOp::Or)),
        code: &["ORX {d}, {a}, {b}"],
    },
    Rule {
        name: "sltux",
        roles: &["d", "a", "b"],
        meaning: Meaning::Update(UpdateOp::Xor, |_| bin(BinOp::Lt)),
        code: &["SLTUX {d}, {a}, {b}"],
    },
    Rule {
        name: "mac",
        roles: &["d", "a", "b"],
        meaning: Meaning::Update(UpdateOp::Add, |_| bin(BinOp::Mul)),
        code: &["MAC {d}, {a}, {b}"],
    },
    Rule {
        name: "sllx",
        roles: &["d", "a"],
        meaning: Meaning::Shift(ShiftOp::Left),
        code: &["SLLX {d}, {a}, {k}"],
    },
    Rule {
        name: "srlx",
        roles: &["d", "a"],
        meaning: Meaning::Shift(ShiftOp::Right),
        code: &["SRLX {d}, {a}, {k}"],
    },
    Rule {
        name: "rotl",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Rotl, |k| k),
        code: &["ROTL {d}, {k}"],
    },
    Rule {
        name: "rotr",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Rotr, |k| k),
        code: &["ROTR {d}, {k}"],
    },
    Rule {
        name: "not",
        roles: &["d", "a", "w"],
        meaning: Meaning::Update(UpdateOp::Xor, |_| Expr::Not(val(0))),
        code: &["XORI {w}, 1", "SLTUX {d}, {a}, {w}", "XORI {w}, 1"],
    },
    Rule {
        name: "rotlv",
        roles: &["d", "a", "m", "c"],
        meaning: Meaning::Update(UpdateOp::Rotl, |_| Expr::Val(Value(0))),
        code: &[
            rot_bit!("ROTL", "1"),
            rot_bit!("ROTL", "2"),
            rot_bit!("ROTL", "4"),
            rot_bit!("ROTL", "8"),
            rot_bit!("ROTL", "16"),
        ],
    },
    Rule {
        name: "rotrv",
        roles: &["d", "a", "m", "c"],
        meaning: Meaning::Update(UpdateOp::Rotr, |_| Expr::Val(Value(0))),
        code: &[
            rot_bit!("ROTR", "1"),
            rot_bit!("ROTR", "2"),
            rot_bit!("ROTR", "4"),
            rot_bit!("ROTR", "8"),
            rot_bit!("ROTR", "16"),
        ],
    },
    Rule {
        name: "swap",
        roles: &["d", "a"],
        meaning: Meaning::Swap,
        code: &["SWAP {d}, {a}"],
    },
    Rule {
        name: "exch",
        roles: &["d", "a"],
        meaning: Meaning::Exch,
        code: &["EXCH {d}, [{a}]"],
    },
];

/// The rule named `name`, if the table has it.
pub fn rule(name: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.name == name)
}

/// A rule instance: the rule it cites, its operand registers (in role
/// order) and its immediate.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Inst {
    /// The rule's name.
    pub rule: String,
    /// The operand registers.
    pub regs: Vec<Reg>,
    /// The immediate (an `ADDI` immediate sign-extended to 32 bits).
    pub k: u32,
}

impl Inst {
    /// An instance of the table's rule `name` (the backend's own
    /// instances, whose rules are in the table).
    pub fn of(name: &'static str, regs: Vec<Reg>, k: u32) -> Inst {
        Inst {
            rule: name.to_string(),
            regs,
            k,
        }
    }

    /// The asm lines of the instance: its rule's template with its
    /// operands put in; `None` when the rule is not in the table or the
    /// operands do not fit its roles.
    pub fn text(&self) -> Option<String> {
        self.text_of(rule(&self.rule)?)
    }

    /// The asm lines of the instance under rule `r` (its own, or another
    /// for a near miss).
    pub fn text_of(&self, r: &Rule) -> Option<String> {
        if r.roles.len() != self.regs.len() {
            return None;
        }
        let k = match r.signed() {
            true => (self.k as i32).to_string(),
            false => self.k.to_string(),
        };
        // each `{k}` and `{role}` put in, in one pass: what replacing
        // `{k}`, then each role in order, gives (no operand holds a brace)
        let put = |name: &str| match name {
            "k" => Some(k.clone()),
            _ => r
                .roles
                .iter()
                .zip(&self.regs)
                .find(|(role, _)| **role == name)
                .map(|(_, reg)| reg.to_string()),
        };
        let mut out = String::new();
        for line in r.code.iter().flat_map(|c| c.lines()) {
            out += "    ";
            let mut rest = line;
            while let Some(i) = rest.find('{') {
                out += &rest[..i];
                rest = &rest[i..];
                let filled = rest[1..]
                    .find(['{', '}'])
                    .filter(|j| rest[1 + j..].starts_with('}'))
                    .and_then(|j| Some((put(&rest[1..1 + j])?, j)));
                match filled {
                    Some((text, j)) => {
                        out += &text;
                        rest = &rest[j + 2..];
                    }
                    None => {
                        out += "{";
                        rest = &rest[1..];
                    }
                }
            }
            out += rest;
            out += "\n";
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::RULES;

    /// Every brace in the rule table opens a placeholder of its rule: one
    /// of its roles, or `k` (#248): `Inst::text_of` fills them in one pass,
    /// which gives what filling `{k}`, then each role in turn, gives only
    /// when no other brace is in a template.
    #[test]
    fn every_brace_in_the_rule_table_is_a_placeholder() {
        for r in RULES {
            for line in r.code {
                let mut rest = *line;
                while let Some(open) = rest.find('{') {
                    let after = &rest[open + 1..];
                    let close = after
                        .find('}')
                        .unwrap_or_else(|| panic!("{}: `{line}`: an open brace", r.name));
                    let name = &after[..close];
                    assert!(
                        name == "k" || r.roles.contains(&name),
                        "{}: `{line}`: `{{{name}}}` is no placeholder",
                        r.name
                    );
                    rest = &after[close + 1..];
                }
                assert!(!rest.contains('}'), "{}: `{line}`: a close brace", r.name);
            }
        }
    }
}
