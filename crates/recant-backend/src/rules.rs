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

pub(crate) mod asm;
pub mod flows;

use recant_emu::isa::Reg;
use recant_mir::ir::{BinOp, Expr, FlagOp, MemOp, ShiftOp, UpdateOp, Value};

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
    /// `a, b := b, a` when `c != 0` (`CSWAP c, a, b`).
    Cswap,
    /// `d, [a] := [a], d`: a spill move with the data word at the address
    /// in `a`, or the program's `d <=> m[a]` with `a` proven below
    /// `msize` (crate README, The data memory). Its lemma (recant-smt
    /// `backend_consts`) is a local claim, true of one `EXCH` at any
    /// frame address; the structural check takes a program-memory exchange
    /// only at an address proven below `msize`, which rests on its own
    /// lemma over the program's memory (recant-smt `backend_rules_mem`).
    Exch,
    /// `d ^= [a]`: the program's `d ^= m[a]` with `a` proven below `msize`.
    Mxor,
    /// The program's `d <=> m[a]` or `d ^= m[a]` behind the bounds guard
    /// against `k` = `msize`, with the temporaries `t` and `m`: the access
    /// when `a` < `k`, else a stop on the trap stub (`TPark` when `d` is
    /// parked, else `TMem`), in both directions.
    Guarded(MemOp),
    #[doc = "Guarded memory access on a positive power-of-two memory size."]
    GuardedPow2(MemOp),
    /// R-MIR's `Flag` instruction on `d`: `PARK`, `PARKZ`, `WAKE`, `WAKEZ`,
    /// or `BURN` (with the zero temporary `w`, whose `BURN` stops a
    /// backward run first: crate README, Burn).
    Flag(FlagOp),
    #[doc = "Stop with TCome unless the named word is zero."]
    AssertZero,
}

impl Meaning {
    /// Is it a meaning on the program's data memory or a park flag (a
    /// memory, park or burn statement)? Its lemma is over the program's
    /// memory and the park flags (recant-smt `backend_rules_mem`).
    pub fn is_memory(&self) -> bool {
        matches!(
            self,
            Meaning::Mxor | Meaning::Guarded(_) | Meaning::GuardedPow2(_) | Meaning::Flag(_)
        )
    }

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
        matches!(self.roles[i], "w" | "m" | "c" | "t")
    }

    /// The lines of its code (one instruction each) that are a trap
    /// stub's `EXCH` (`exch-guarded`, `mxor-guarded`; none for another
    /// rule).
    pub fn stub_lines(&self) -> Vec<usize> {
        let lines = self.code.iter().flat_map(|c| c.lines());
        match self.meaning {
            Meaning::GuardedPow2(op) => {
                let want = match op {
                    MemOp::Exch => "EXCH {d}, [{m}]",
                    MemOp::Xor => "MXOR {d}, [{m}]",
                };
                lines
                    .enumerate()
                    .filter(|(_, l)| *l == want)
                    .map(|(i, _)| i)
                    .collect()
            }
            _ => lines
                .enumerate()
                .filter(|(_, l)| *l == "EXCH {d}, [{t}]")
                .map(|(i, _)| i)
                .collect(),
        }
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

/// Conditional rotation of `d` by the low 5 bits of `a` using one zero
/// temporary `c`: `SLLX c, a, 27; XORI c, 1; ROTL c, 4` puts `a[0]` in the
/// sign bit `c[31]` and sets `c[4]` so `c` stays nonzero across all 5 steps
/// and `c > 0` (signed) iff its sign bit is 0; `BGTZ`/`CBGTZ` skip the
/// rotation when that bit is clear. Four `ROTR c, 1`s bring `a[1..=4]` to
/// the sign bit in LSB-first order (1, 2, 4, 8, 16) and restore `c` to
/// `(a << 27) ^ 1`, then `XORI c, 1; SLLX c, a, 27` uncomputes `c` to 0.
macro_rules! rot_var {
    ($rot:literal) => {
        &[
            "SLLX {c}, {a}, 27",
            "XORI {c}, 1",
            "ROTL {c}, 4",
            "BGTZ {c}, 2",
            concat!($rot, " {d}, 1"),
            "CBGTZ {c}, 2",
            "ROTR {c}, 1",
            "BGTZ {c}, 2",
            concat!($rot, " {d}, 2"),
            "CBGTZ {c}, 2",
            "ROTR {c}, 1",
            "BGTZ {c}, 2",
            concat!($rot, " {d}, 4"),
            "CBGTZ {c}, 2",
            "ROTR {c}, 1",
            "BGTZ {c}, 2",
            concat!($rot, " {d}, 8"),
            "CBGTZ {c}, 2",
            "ROTR {c}, 1",
            "BGTZ {c}, 2",
            concat!($rot, " {d}, 16"),
            "CBGTZ {c}, 2",
            "XORI {c}, 1",
            "SLLX {c}, {a}, 27",
        ]
    };
}

/// The trap stub of the bounds guard: `t` is 0 on entry from either
/// side, becomes 0xFFFFFFFF (past the end of every PISA-T data memory the
/// backend makes), and the `EXCH` on it stops: `TPark` when `d` is parked
/// (core: the park check before the bounds), else `TMem`. Each stub sits
/// between a `BNZ {t}, 4` and its `CBNZ {t}, 4`, which jump over it when
/// `t` is 1 (the address in bounds).
macro_rules! trap_stub {
    () => {
        "BNZ {t}, 4\nADDI {t}, -1\nEXCH {d}, [{t}]\nADDI {t}, 1\nCBNZ {t}, 4"
    };
}

/// The guarded access `ins` (crate README, The data memory): `m` := k
/// (`msize`), `t` := `a` <ᵤ `m` (`SLTUX`), a trap stub, the access, a
/// second trap stub, and `t` and `m` cleared. A forward run meets the
/// first stub before the access, a backward run the second.
macro_rules! guarded {
    ($ins:literal) => {
        concat!(
            "XORI {m}, {k}\nSLTUX {t}, {a}, {m}\n",
            trap_stub!(),
            "\n",
            $ins,
            " {d}, [{a}]\n",
            trap_stub!(),
            "\nSLTUX {t}, {a}, {m}\nXORI {m}, {k}"
        )
    };
}

macro_rules! guarded_pow2 {
    ($ins:literal) => {
        concat!(
            "SRLX {t}, {a}, {k}\nNEG {t}\nORX {m}, {a}, {t}\n",
            $ins,
            " {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, {k}"
        )
    };
}

#[doc = "Whether msize uses the power-of-two reversible guard."]
pub fn is_pow2_msize(msize: u32) -> bool {
    msize.is_power_of_two() && msize <= crate::regs::MAX_BASE
}

#[doc = "The guarded access rule name for op at msize."]
pub fn guarded_rule_name(op: MemOp, msize: u32) -> &'static str {
    match (op, is_pow2_msize(msize)) {
        (MemOp::Exch, true) => "exch-pow2-guarded",
        (MemOp::Xor, true) => "mxor-pow2-guarded",
        (MemOp::Exch, false) => "exch-guarded",
        (MemOp::Xor, false) => "mxor-guarded",
    }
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
        name: "assert-zero",
        roles: &["a"],
        meaning: Meaning::AssertZero,
        code: &["BNZ {a}, 2", "BRA 1", "CBRA 1"],
    },
    Rule {
        name: "not",
        roles: &["d", "a", "w"],
        meaning: Meaning::Update(UpdateOp::Xor, |_| Expr::Not(val(0))),
        code: &["XORI {w}, 1", "SLTUX {d}, {a}, {w}", "XORI {w}, 1"],
    },
    Rule {
        name: "rotlv",
        roles: &["d", "a", "c"],
        meaning: Meaning::Update(UpdateOp::Rotl, |_| Expr::Val(Value(0))),
        code: rot_var!("ROTL"),
    },
    Rule {
        name: "rotrv",
        roles: &["d", "a", "c"],
        meaning: Meaning::Update(UpdateOp::Rotr, |_| Expr::Val(Value(0))),
        code: rot_var!("ROTR"),
    },
    Rule {
        name: "swap",
        roles: &["d", "a"],
        meaning: Meaning::Swap,
        code: &["SWAP {d}, {a}"],
    },
    Rule {
        name: "cswap",
        roles: &["a", "b", "p"],
        meaning: Meaning::Cswap,
        code: &["CSWAP {p}, {a}, {b}"],
    },
    Rule {
        name: "exch",
        roles: &["d", "a"],
        meaning: Meaning::Exch,
        code: &["EXCH {d}, [{a}]"],
    },
    Rule {
        name: "mxor",
        roles: &["d", "a"],
        meaning: Meaning::Mxor,
        code: &["MXOR {d}, [{a}]"],
    },
    Rule {
        name: "exch-guarded",
        roles: &["d", "a", "t", "m"],
        meaning: Meaning::Guarded(MemOp::Exch),
        code: &[guarded!("EXCH")],
    },
    Rule {
        name: "mxor-guarded",
        roles: &["d", "a", "t", "m"],
        meaning: Meaning::Guarded(MemOp::Xor),
        code: &[guarded!("MXOR")],
    },
    Rule {
        name: "exch-pow2-guarded",
        roles: &["d", "a", "t", "m"],
        meaning: Meaning::GuardedPow2(MemOp::Exch),
        code: &[guarded_pow2!("EXCH")],
    },
    Rule {
        name: "mxor-pow2-guarded",
        roles: &["d", "a", "t", "m"],
        meaning: Meaning::GuardedPow2(MemOp::Xor),
        code: &[guarded_pow2!("MXOR")],
    },
    Rule {
        name: "park",
        roles: &["d"],
        meaning: Meaning::Flag(FlagOp::Park { z: false }),
        code: &["PARK {d}"],
    },
    Rule {
        name: "parkz",
        roles: &["d"],
        meaning: Meaning::Flag(FlagOp::Park { z: true }),
        code: &["PARKZ {d}"],
    },
    Rule {
        name: "wake",
        roles: &["d"],
        meaning: Meaning::Flag(FlagOp::Wake { z: false }),
        code: &["WAKE {d}"],
    },
    Rule {
        name: "wakez",
        roles: &["d"],
        meaning: Meaning::Flag(FlagOp::Wake { z: true }),
        code: &["WAKEZ {d}"],
    },
    Rule {
        name: "burn",
        roles: &["d", "w"],
        meaning: Meaning::Flag(FlagOp::Burn),
        code: &["BURN {d}", "BURN {w}"],
    },
    Rule {
        name: "in_exch",
        roles: &["d"],
        meaning: Meaning::Flag(FlagOp::InExch),
        code: &["IN_EXCH {d}"],
    },
    Rule {
        name: "out_commit",
        roles: &["d"],
        meaning: Meaning::Flag(FlagOp::OutCommit),
        code: &["OUT_COMMIT {d}"],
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
        let mut out = String::with_capacity(r.code.len() * 24);
        asm::write_rule_text(r, &self.regs, self.k, &mut out).then_some(out)
    }

    pub(crate) fn write_text(&self, out: &mut String) -> bool {
        rule(&self.rule).is_some_and(|r| asm::write_rule_text(r, &self.regs, self.k, out))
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
