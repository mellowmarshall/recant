//! The control-flow templates of the rule table ([`crate::rules`]):
//! [`FLOWS`], every piece of control-flow code that [`crate::flow`] and
//! [`crate::far`] emit, each with the paths it takes. An emitted piece is
//! a template instance ([`FlowInst`]) with its operands put in
//! ([`FlowInst::piece`]); the backend records every instance
//! ([`crate::FlowStep`]), and recant-smt matches and composes them
//! (its README, Structural backend check).

use recant_emu::isa::Reg;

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
