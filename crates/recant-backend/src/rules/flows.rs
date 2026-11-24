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
/// BR 0, when the condition register is as `when` says (and a second
/// condition register `d`, if the template has one, as `also` says), the
/// run ends as `to` says, with every register and data word unchanged.
#[derive(Clone, Copy, Debug)]
pub struct Path {
    /// Where it starts.
    pub from: (usize, usize),
    /// The condition register's value.
    pub when: When,
    /// The second condition register's value (`d`, `cond-pair`); `Any`
    /// for a template with none.
    pub also: When,
    /// Where it ends.
    pub to: To,
}

/// Where a [`Path`] ends (a place is (piece, line): the index just past a
/// piece's last line is its end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// It reaches this place with BR 0.
    Land(usize, usize),
    /// It stops with `TCome` (a false assertion) at the come-from on line
    /// `at`, before that step: the PC at `at`, and BR the offset of the
    /// branch on line `via` that jumped there (`at`'s index less `via`'s),
    /// or 0 when `via` is `None` (the run fell into it).
    Come {
        /// The come-from's line.
        at: (usize, usize),
        /// The branch whose jump is in flight there.
        via: Option<(usize, usize)>,
    },
}

/// One control-flow template: code in pieces, each a run of PISA-T asm
/// lines that starts at its first line's asm label. In a line, `{r}` is a
/// register role (`c` the condition register, `d` a second one, `lk`
/// the link r31, `sp` the stack pointer r30), `{x}` a label role, and
/// `{k}` the immediate; a line `{x}: ...` defines label `x` there. A
/// line `{k}* ins` is `ins` written `k / {chunk}` times, `{chunk}` being
/// [`CHUNK`] (`k` must be a multiple of it).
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
    /// whose stretches are in `links`.
    pub paths: &'static [Path],
    /// What the straight-line stretches of the call code do to the link
    /// register or the stack pointer, proved of each instance
    /// (`recant_smt::backend_link`): the calls, a procedure's entry and
    /// exit and `main`'s stack (#396); empty for the branch pairs.
    pub links: &'static [LinkAdd],
}

/// The chunk of a long call's `ADDI`s (`{chunk}` in a template): the largest
/// signed 16-bit immediate whose negation is one too.
pub const CHUNK: u32 = 32767;

/// A place in a piece of a flow template, for a [`LinkAdd`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The piece's first line.
    Start,
    /// The line that defines this label role.
    At(&'static str),
    /// The line after the one that defines this label role.
    After(&'static str),
    /// Just past the piece's last line.
    End,
    /// The piece's line with this index.
    Line(usize),
}

/// One straight-line stretch of a call code's single piece: from `from`,
/// BR 0, the run reaches `to` with BR 0, the register of role `reg` (`lk`
/// r31 or `sp` r30) plus `add` (a sum of label roles, each its program
/// index, and `{k}`), negated after with `neg`, and every other register
/// and data word unchanged. So a long call's stretch does what the near
/// call's `ADDI` with the same operand does.
#[derive(Clone, Copy, Debug)]
pub struct LinkAdd {
    /// Where it starts.
    pub from: Mark,
    /// Where it ends.
    pub to: Mark,
    /// The role of the register it changes.
    pub reg: &'static str,
    /// What it adds to that register.
    pub add: &'static str,
    /// Whether it negates the sum (a procedure's exit: `NEG {lk}`).
    pub neg: bool,
}

/// A stretch that adds `add` to the register of role `reg`.
const fn adds(from: Mark, to: Mark, reg: &'static str, add: &'static str) -> LinkAdd {
    LinkAdd {
        from,
        to,
        reg,
        add,
        neg: false,
    }
}

/// The exit's stretch: r31 becomes `-(r31 + exit - entry)`.
const EXIT: LinkAdd = LinkAdd {
    neg: true,
    ..adds(Mark::Start, Mark::At("exit"), "lk", "{exit} - {entry}")
};

/// The link stretches of both long calls ([`FLOWS`]): to the `SWAPBR`
/// the offset to the callee's entry, after it the offset to its exit.
const LONG_LINKS: &[LinkAdd] = &[
    adds(Mark::Start, Mark::At("site"), "lk", "{entry} - {site}"),
    adds(Mark::After("site"), Mark::End, "lk", "{exit} - {site}"),
];

const fn path(from: (usize, usize), when: When, to: To) -> Path {
    path2(from, (when, When::Any), to)
}

/// A path on both condition registers: `c` as `when.0`, `d` as `when.1`.
const fn path2(from: (usize, usize), when: (When, When), to: To) -> Path {
    Path {
        from,
        when: when.0,
        also: when.1,
        to,
    }
}

const fn land(piece: usize, line: usize) -> To {
    To::Land(piece, line)
}

const fn come(at: (usize, usize), via: Option<(usize, usize)>) -> To {
    To::Come { at, via }
}

/// The control-flow templates (crate README, Control flow and Long
/// branches): the branch pairs and their far forms ([`crate::flow`],
/// [`crate::far`]), the call sites (near and long, [`crate::long`]), a
/// procedure's entry and exit, and
/// `main`'s stack start and end.
pub const FLOWS: &[Flow] = &[
    Flow {
        name: "jump",
        roles: &[],
        labels: &["s", "t"],
        pieces: &[&["{s}: BRA {t}"], &["{t}: CBRA {s}"]],
        paths: &[path((0, 0), When::Any, land(1, 1))],
        links: &[],
    },
    Flow {
        name: "cond-jump",
        roles: &["c"],
        labels: &["s", "t"],
        pieces: &[&["{s}: BNZ {c}, {t}"], &["{t}: CBRA {s}"]],
        paths: &[
            path((0, 0), When::NonZero, land(1, 1)),
            path((0, 0), When::Zero, land(0, 1)),
        ],
        links: &[],
    },
    Flow {
        name: "cond-entry",
        roles: &["c"],
        labels: &["s", "t"],
        pieces: &[&["{s}: BRA {t}"], &["{t}: CBNZ {c}, {s}"]],
        paths: &[
            path((0, 0), When::NonZero, land(1, 1)),
            path((0, 0), When::Zero, come((1, 0), Some((0, 0)))),
            path((1, 0), When::Zero, land(1, 1)),
            path((1, 0), When::NonZero, come((1, 0), None)),
        ],
        links: &[],
    },
    // a conditional jump threaded through an empty block straight into a
    // conditional entry (#791): `c` the jump's register, `d` the entry's
    Flow {
        name: "cond-pair",
        roles: &["c", "d"],
        labels: &["s", "t"],
        pieces: &[&["{s}: BNZ {c}, {t}"], &["{t}: CBNZ {d}, {s}"]],
        paths: &[
            path2((0, 0), (When::NonZero, When::NonZero), land(1, 1)),
            path2(
                (0, 0),
                (When::NonZero, When::Zero),
                come((1, 0), Some((0, 0))),
            ),
            path((0, 0), When::Zero, land(0, 1)),
            path2((1, 0), (When::Any, When::Zero), land(1, 1)),
            path2((1, 0), (When::Any, When::NonZero), come((1, 0), None)),
        ],
        links: &[],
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
            path((0, 0), When::NonZero, land(1, 1)),
            path((0, 0), When::Zero, land(0, 5)),
        ],
        links: &[],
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
            path((0, 0), When::NonZero, land(1, 1)),
            path((0, 0), When::Zero, land(2, 1)),
        ],
        links: &[],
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
            path((0, 0), When::NonZero, land(1, 5)),
            path((0, 0), When::Zero, come((1, 4), Some((1, 2)))),
            path((1, 0), When::Zero, land(1, 5)),
            path((1, 0), When::NonZero, come((1, 4), None)),
        ],
        links: &[],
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
            path((0, 0), When::NonZero, land(1, 4)),
            path((0, 0), When::Zero, come((1, 3), Some((1, 1)))),
            path((2, 0), When::Zero, land(1, 4)),
            path((2, 0), When::NonZero, come((1, 3), None)),
        ],
        links: &[],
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
        links: LONG_LINKS,
    },
    Flow {
        name: "call-up",
        roles: &["lk"],
        labels: &["entry", "exit", "site"],
        pieces: &[&[
            "{k}* ADDI {lk}, {chunk}",
            "ADDI {lk}, {entry} - {site} - {k}",
            "{site}: SWAPBR {lk}",
            "ADDI {lk}, {exit} - {entry}",
            "ADDI {lk}, {entry} - {site} - {k}",
            "{k}* ADDI {lk}, {chunk}",
        ]],
        paths: &[],
        links: LONG_LINKS,
    },
    Flow {
        name: "call-down",
        roles: &["lk"],
        labels: &["entry", "exit", "site"],
        pieces: &[&[
            "{k}* ADDI {lk}, -{chunk}",
            "ADDI {lk}, {entry} - {site} + {k}",
            "{site}: SWAPBR {lk}",
            "ADDI {lk}, {exit} - {entry}",
            "ADDI {lk}, {entry} - {site} + {k}",
            "{k}* ADDI {lk}, -{chunk}",
        ]],
        paths: &[],
        links: LONG_LINKS,
    },
    Flow {
        name: "entry",
        roles: &["lk"],
        labels: &["entry"],
        pieces: &[&["{entry}: SWAPBR {lk}"]],
        paths: &[],
        links: &[],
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
        links: &[adds(Mark::After("entry"), Mark::Line(2), "sp", "{k}")],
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
        links: &[EXIT],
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
        links: &[
            adds(Mark::Line(1), Mark::Line(2), "sp", "-{k}"),
            LinkAdd {
                from: Mark::Line(2),
                ..EXIT
            },
        ],
    },
    Flow {
        name: "main-start",
        roles: &["sp"],
        labels: &[],
        pieces: &[&["ADDI {sp}, {k}"]],
        paths: &[],
        links: &[adds(Mark::Start, Mark::End, "sp", "{k}")],
    },
    Flow {
        name: "main-end",
        roles: &["sp"],
        labels: &["exit"],
        pieces: &[&["ADDI {sp}, -{k}", "{exit}: HALT"]],
        paths: &[],
        links: &[adds(Mark::Start, Mark::At("exit"), "sp", "-{k}")],
    },
    Flow {
        name: "main-halt",
        roles: &[],
        labels: &["exit"],
        pieces: &[&["{exit}: HALT"]],
        paths: &[],
        links: &[],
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
        self.piece_in(flow(&self.flow)?, i, put)
    }

    /// [`FlowInst::piece_with`] of template `f`, not the table's template
    /// of this name (a near miss can give a template of its own).
    pub fn piece_in(
        &self,
        f: &Flow,
        i: usize,
        put: &dyn Fn(&str, usize, &str) -> String,
    ) -> Option<Vec<(Option<String>, String)>> {
        if f.roles.len() != self.regs.len() || f.labels.len() != self.labels.len() {
            return None;
        }
        let mut lines = Vec::new();
        for line in f.pieces.get(i)?.iter() {
            match line.strip_prefix("{k}* ") {
                Some(ins) => {
                    if !self.k.is_multiple_of(CHUNK) {
                        return None;
                    }
                    lines.extend(std::iter::repeat_n(ins, (self.k / CHUNK) as usize));
                }
                None => lines.push(*line),
            }
        }
        let mut out = Vec::new();
        for (j, line) in lines.into_iter().enumerate() {
            let (def, ins) = match line.split_once(": ") {
                Some((d, ins)) => (Some(d), ins),
                None => (None, line),
            };
            let mut l = ins
                .replace("{k}", &self.k.to_string())
                .replace("{chunk}", &CHUNK.to_string());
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
