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

use recant_emu::isa::Reg;
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};

/// What a rule's code does, in R-MIR terms, to the registers of its roles.
#[derive(Clone, Copy)]
pub enum Meaning {
    /// `d op= e`: `e` reads `a` as `Value(0)` and `b` as `Value(1)`; the
    /// function gives `e` for the immediate `k`.
    Update(UpdateOp, fn(u32) -> Expr),
    /// `d := -d` (no R-MIR update: half of `x -= y * z`).
    Negate,
    /// `d, a := a, d`.
    Swap,
    /// `d, [a] := [a], d`: a spill move with the data word at the address
    /// in `a`.
    Exch,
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
        meaning: Meaning::Update(UpdateOp::Add, Expr::Lit),
        code: &["ADDI {d}, {k}"],
    },
    Rule {
        name: "xori",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Xor, Expr::Lit),
        code: &["XORI {d}, {k}"],
    },
    Rule {
        name: "xorhi",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Xor, |k| Expr::Lit(k << 16)),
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
        meaning: Meaning::Update(UpdateOp::Xor, |k| Expr::Shift(ShiftOp::Left, val(0), k)),
        code: &["SLLX {d}, {a}, {k}"],
    },
    Rule {
        name: "srlx",
        roles: &["d", "a"],
        meaning: Meaning::Update(UpdateOp::Xor, |k| Expr::Shift(ShiftOp::Right, val(0), k)),
        code: &["SRLX {d}, {a}, {k}"],
    },
    Rule {
        name: "rotl",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Rotl, Expr::Lit),
        code: &["ROTL {d}, {k}"],
    },
    Rule {
        name: "rotr",
        roles: &["d"],
        meaning: Meaning::Update(UpdateOp::Rotr, Expr::Lit),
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
        let k = match r.name {
            "addi" => (self.k as i32).to_string(),
            _ => self.k.to_string(),
        };
        let mut out = String::new();
        for line in r.code.iter().flat_map(|c| c.lines()) {
            let mut l = line.replace("{k}", &k);
            for (role, reg) in r.roles.iter().zip(&self.regs) {
                l = l.replace(&format!("{{{role}}}"), &reg.to_string());
            }
            out += &format!("    {l}\n");
        }
        Some(out)
    }
}

/// What a flow template's code does with the condition register on one
/// path ([`Path`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// On any value.
    Any,
    /// When it is not 0.
    NonZero,
    /// When it is 0.
    Zero,
}

/// One path of a flow template: from the start of a line (piece, line),
/// BR 0, when the condition register is as `when` says, the run reaches
/// `to` (piece, line: the index just past a piece's last line is its end)
/// with BR 0 and every register and data word unchanged, or, for `None`,
/// stops with `TCome` (a false assertion).
#[derive(Clone, Copy, Debug)]
pub struct Path {
    /// Where it starts.
    pub from: (usize, usize),
    /// The condition register's value.
    pub when: When,
    /// Where it ends, or `None`: it stops with `TCome`.
    pub to: Option<(usize, usize)>,
}

/// One control-flow template: code in pieces, each a run of PISA-T asm
/// lines that starts at its first line's asm label. In a line, `{r}` is a
/// register role (`c` the condition register, `lk` the link r31, `sp` the
/// stack pointer r30), `{x}` a label role, and `{k}` the immediate; a
/// line `{x}: ...` defines label `x` there.
#[derive(Clone, Copy)]
pub struct Flow {
    /// Its name, which an instance cites.
    pub name: &'static str,
    /// The roles of its register operands.
    pub roles: &'static [&'static str],
    /// The roles of its asm labels.
    pub labels: &'static [&'static str],
    /// Its pieces.
    pub pieces: &'static [&'static [&'static str]],
    /// What it does, proved of each instance (`recant_smt::backend_flows`);
    /// empty for the calls, the entry and exit code and `main`'s stack,
    /// which the simulation certificate covers.
    pub paths: &'static [Path],
}

const fn path(from: (usize, usize), when: When, to: Option<(usize, usize)>) -> Path {
    Path { from, when, to }
}

/// The control-flow templates (crate README, Control flow and Long
/// branches): the branch pairs and their far forms ([`crate::flow`],
/// [`crate::far`]), the call sites, a procedure's entry and exit, and
/// `main`'s stack start and end.
pub const FLOWS: &[Flow] = &[
    Flow {
        name: "jump",
        roles: &[],
        labels: &["s", "t"],
        pieces: &[&["{s}: BRA {t}"], &["{t}: CBRA {s}"]],
        paths: &[path((0, 0), When::Any, Some((1, 1)))],
    },
    Flow {
        name: "cond-jump",
        roles: &["c"],
        labels: &["s", "t"],
        pieces: &[&["{s}: BNZ {c}, {t}"], &["{t}: CBRA {s}"]],
        paths: &[
            path((0, 0), When::NonZero, Some((1, 1))),
            path((0, 0), When::Zero, Some((0, 1))),
        ],
    },
    Flow {
        name: "cond-entry",
        roles: &["c"],
        labels: &["s", "t"],
        pieces: &[&["{s}: BRA {t}"], &["{t}: CBNZ {c}, {s}"]],
        paths: &[
            path((0, 0), When::NonZero, Some((1, 1))),
            path((0, 0), When::Zero, None),
            path((1, 0), When::Zero, Some((1, 1))),
            path((1, 0), When::NonZero, None),
        ],
    },
    Flow {
        name: "far-jump",
        roles: &["c"],
        labels: &["s", "t", "n", "h", "sk", "sf"],
        pieces: &[
            &[
                "{n}: BNZ {c}, {h}",
                "{sk}: BRA {sf}",
                "{h}: CBRA {n}",
                "{s}: BRA {t}",
                "{sf}: CBRA {sk}",
            ],
            &["{t}: CBRA {s}"],
        ],
        paths: &[
            path((0, 0), When::NonZero, Some((1, 1))),
            path((0, 0), When::Zero, Some((0, 5))),
        ],
    },
    Flow {
        name: "far-jump-or",
        roles: &["c"],
        labels: &["s", "t", "n", "h", "s2", "t2"],
        pieces: &[
            &[
                "{n}: BNZ {c}, {h}",
                "{s2}: BRA {t2}",
                "{h}: CBRA {n}",
                "{s}: BRA {t}",
            ],
            &["{t}: CBRA {s}"],
            &["{t2}: CBRA {s2}"],
        ],
        paths: &[
            path((0, 0), When::NonZero, Some((1, 1))),
            path((0, 0), When::Zero, Some((2, 1))),
        ],
    },
    Flow {
        name: "far-entry",
        roles: &["c"],
        labels: &["s", "t", "n", "h", "sk", "sf"],
        pieces: &[
            &["{s}: BRA {t}"],
            &[
                "{sk}: BRA {sf}",
                "{t}: CBRA {s}",
                "{n}: BRA {h}",
                "{sf}: CBRA {sk}",
                "{h}: CBNZ {c}, {n}",
            ],
        ],
        paths: &[
            path((0, 0), When::NonZero, Some((1, 5))),
            path((0, 0), When::Zero, None),
            path((1, 0), When::Zero, Some((1, 5))),
            path((1, 0), When::NonZero, None),
        ],
    },
    Flow {
        name: "far-entry-or",
        roles: &["c"],
        labels: &["s", "t", "n", "h", "s2", "t2"],
        pieces: &[
            &["{s}: BRA {t}"],
            &[
                "{t}: CBRA {s}",
                "{n}: BRA {h}",
                "{t2}: CBRA {s2}",
                "{h}: CBNZ {c}, {n}",
            ],
            &["{s2}: BRA {t2}"],
        ],
        paths: &[
            path((0, 0), When::NonZero, Some((1, 4))),
            path((0, 0), When::Zero, None),
            path((2, 0), When::Zero, Some((1, 4))),
            path((2, 0), When::NonZero, None),
        ],
    },
    Flow {
        name: "call",
        roles: &["lk"],
        labels: &["entry", "exit", "site"],
        pieces: &[&[
            "ADDI {lk}, {entry} - {site}",
            "{site}: SWAPBR {lk}",
            "ADDI {lk}, {exit} - {site}",
        ]],
        paths: &[],
    },
    Flow {
        name: "entry",
        roles: &["lk"],
        labels: &["entry"],
        pieces: &[&["{entry}: SWAPBR {lk}"]],
        paths: &[],
    },
    Flow {
        name: "entry-save",
        roles: &["lk", "sp"],
        labels: &["entry"],
        pieces: &[&[
            "{entry}: SWAPBR {lk}",
            "ADDI {sp}, {k}",
            "EXCH {lk}, [{sp}]",
        ]],
        paths: &[],
    },
    Flow {
        name: "exit",
        roles: &["lk"],
        labels: &["exit", "entry"],
        pieces: &[&[
            "ADDI {lk}, {exit} - {entry}",
            "NEG {lk}",
            "{exit}: SWAPBR {lk}",
        ]],
        paths: &[],
    },
    Flow {
        name: "exit-save",
        roles: &["lk", "sp"],
        labels: &["exit", "entry"],
        pieces: &[&[
            "EXCH {lk}, [{sp}]",
            "ADDI {sp}, -{k}",
            "ADDI {lk}, {exit} - {entry}",
            "NEG {lk}",
            "{exit}: SWAPBR {lk}",
        ]],
        paths: &[],
    },
    Flow {
        name: "main-start",
        roles: &["sp"],
        labels: &[],
        pieces: &[&["ADDI {sp}, {k}"]],
        paths: &[],
    },
    Flow {
        name: "main-end",
        roles: &["sp"],
        labels: &["exit"],
        pieces: &[&["ADDI {sp}, -{k}", "{exit}: HALT"]],
        paths: &[],
    },
    Flow {
        name: "main-halt",
        roles: &[],
        labels: &["exit"],
        pieces: &[&["{exit}: HALT"]],
        paths: &[],
    },
];

/// The flow template named `name`, if the table has it.
pub fn flow(name: &str) -> Option<&'static Flow> {
    FLOWS.iter().find(|f| f.name == name)
}

/// A flow template instance: the template it cites, its registers and
/// asm labels (in role order) and its immediate.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FlowInst {
    /// The template's name.
    pub flow: String,
    /// The register operands.
    pub regs: Vec<Reg>,
    /// The asm labels.
    pub labels: Vec<String>,
    /// The immediate.
    pub k: u32,
}

impl FlowInst {
    /// An instance of the table's template `name`.
    pub fn of(name: &'static str, regs: Vec<Reg>, labels: Vec<String>, k: u32) -> FlowInst {
        FlowInst {
            flow: name.to_string(),
            regs,
            labels,
            k,
        }
    }

    /// The asm lines of piece `i` of the instance, its operands put in by
    /// `put` (a label role's operand: the label, or for the checker a
    /// number); `None` when the template is not in the table, the
    /// operands do not fit its roles, or it has no piece `i`.
    pub fn piece_with(
        &self,
        i: usize,
        put: &dyn Fn(&str, usize, &str) -> String,
    ) -> Option<Vec<(Option<String>, String)>> {
        let f = flow(&self.flow)?;
        if f.roles.len() != self.regs.len() || f.labels.len() != self.labels.len() {
            return None;
        }
        let mut out = Vec::new();
        for (j, line) in f.pieces.get(i)?.iter().enumerate() {
            let (def, ins) = match line.split_once(": ") {
                Some((d, ins)) => (Some(d), ins),
                None => (None, *line),
            };
            let mut l = ins.replace("{k}", &self.k.to_string());
            for (role, reg) in f.roles.iter().zip(&self.regs) {
                l = l.replace(&format!("{{{role}}}"), &reg.to_string());
            }
            for (role, name) in f.labels.iter().zip(&self.labels) {
                let hole = format!("{{{role}}}");
                if l.contains(&hole) {
                    l = l.replace(&hole, &put(&l, j, name));
                }
            }
            let def = match def {
                Some(d) => {
                    let at = f.labels.iter().position(|r| format!("{{{r}}}") == d)?;
                    Some(self.labels[at].clone())
                }
                None => None,
            };
            out.push((def, l));
        }
        Some(out)
    }

    /// The asm text of piece `i`, its labels by name.
    pub fn piece(&self, i: usize) -> Option<String> {
        let lines = self.piece_with(i, &|_, _, name| name.to_string())?;
        let mut out = String::new();
        for (def, ins) in lines {
            match def {
                Some(d) => out += &format!("{d}: {ins}\n"),
                None => out += &format!("    {ins}\n"),
            }
        }
        Some(out)
    }
}
