//! The assembler for the README's assembly syntax.
//!
//! One statement per line; `;` starts a comment; `name:` labels the next
//! program word (several labels and a statement may share a line).
//! Mnemonics are case-insensitive. Operands are registers `rN`, memory
//! operands `[rN]` and expressions of numbers and labels (see
//! [`crate::asm_operand::eval`]).
//!
//! A branch or come-from offset written as a single label is relative: a
//! branch (`BNZ`, `BGTZ`, `BRA`) takes `label - here`, its target; a
//! come-from (`CBNZ`, `CBGTZ`, `CBRA`) takes `here - label`, where the label
//! names the branch it comes from. Both give the offset the pair shares.
//! Any other expression is the raw offset; a sign before a lone label
//! (`+label`, `-label`) is an error, as it would silently be absolute. Either way the offset must fit
//! its signed field (off16: -32768..=32767; off26: -2^25..=2^25-1).
//!
//! Directives set up the machine (applied after the whole file is read):
//!
//! | Directive | Effect |
//! |---|---|
//! | `.regs N` | register file and park flags of N words (default 32) |
//! | `.parks N` | park flags of N words, apart from the register file (default: as `.regs`) |
//! | `.mem N` | N data words (default 16) |
//! | `.data A, v, ...` | data words from address A |
//! | `.input v, ...` | append to the input stream |
//! | `.reg rN, v` | initial register value |
//! | `.park rN, v` | initial park flag (any word: 0 live, 1 peak, 2 NullZero, others fail every check) |
//! | `.pc e`, `.br e` | initial PC (a label is its index) and BR |
//! | `.dir fwd` / `.dir bwd` | initial direction (default forward) |
//! | `.word e` | a raw program word |
//! | `.expect ...` | a checked expectation, see [`crate::check`] |

use std::fmt;

use crate::asm_operand::{
    Labels, count, eval, field, is_ident, mem, reg, reg_named, shamt, signed_field,
};
use crate::check::{Expect, parse_expect};
use crate::code::{Code, Lazy};
use crate::encoding::encode;
use crate::isa::{Instr, MNEMONICS, OFF16_BITS, Off26, Reg};
use crate::machine::{Dir, Machine};

/// An assembly error at a 1-based source line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsmError {
    /// 1-based line number.
    pub line: usize,
    /// What is wrong.
    pub msg: String,
}

impl fmt::Display for AsmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}

impl std::error::Error for AsmError {}

/// An assembled program: the initial machine and the expectations.
#[derive(Clone, Debug)]
pub struct Program {
    /// The machine the directives set up, holding the program words.
    pub machine: Machine,
    /// The labels and the program index each names.
    pub labels: Labels,
    /// The source line of each program word.
    pub lines: Vec<usize>,
    /// The `.expect` directives, in source order.
    pub expects: Vec<Expect>,
    /// The program words decoded, for [`crate::step::run_code`]: built
    /// at the first run ([`Program::code`]).
    code: Lazy,
}

impl Program {
    /// The decoded table of the program words, built on the first call.
    pub fn code(&self) -> &Code {
        self.code.get_prog(&self.machine.prog)
    }
}

/// One statement after label stripping.
struct Stmt<'a> {
    line: usize,
    head: String,
    args: &'a str,
}

/// Split `a, b, c` into trimmed operands (none for an empty string).
fn operands(args: &str) -> Vec<&str> {
    if args.trim().is_empty() {
        vec![]
    } else {
        args.split(',').map(str::trim).collect()
    }
}

/// Exactly `n` operands.
fn arity(args: &str, n: usize) -> Result<Vec<&str>, String> {
    let ops = operands(args);
    if ops.len() == n {
        Ok(ops)
    } else {
        Err(format!("expected {n} operand(s), found {}", ops.len()))
    }
}

/// A branch or come-from offset: a lone label is relative (see module docs).
/// A sign before a lone label (`+label`, `-label`) is an error: it would
/// read as the absolute index, not the relative offset `label` gives.
fn offset(s: &str, here: u32, come: bool, bits: u32, labels: &Labels) -> Result<u32, String> {
    let bare = s
        .trim()
        .trim_start_matches(|c: char| c == '+' || c == '-' || c.is_whitespace());
    if bare.len() < s.trim().len() && labels.contains_key(bare) {
        return Err(format!(
            "offset `{}`: a sign before a lone label is not allowed (`{bare}` alone is the relative offset; write `0 - {bare}` or `0 + {bare}` for its index)",
            s.trim()
        ));
    }
    let v = match labels.get(s.trim()) {
        Some(&l) if come => i64::from(here) - i64::from(l),
        Some(&l) => i64::from(l) - i64::from(here),
        None => eval(s, labels)?,
    };
    signed_field(v, bits, "offset")
}

/// Assemble one instruction at program index `here`.
fn instr(op: &str, args: &str, here: u32, labels: &Labels) -> Result<Instr, String> {
    let r = |s: &str| reg(s);
    let imm = |s: &str| Ok::<u16, String>(field(eval(s, labels)?, 16, "immediate")? as u16);
    let off16 =
        |s: &str, come: bool| Ok::<u16, String>(offset(s, here, come, OFF16_BITS, labels)? as u16);
    let off26 = |s: &str, come: bool| offset(s, here, come, 26, labels).map(Off26::from_bits);
    let i = match op {
        "HALT" => {
            arity(args, 0)?;
            Instr::Halt
        }
        "ADD" | "SUB" | "XOR" | "SWAP" | "EXCH" | "MXOR" => {
            let o = arity(args, 2)?;
            let x = r(o[0])?;
            match op {
                "ADD" => Instr::Add { d: x, s: r(o[1])? },
                "SUB" => Instr::Sub { d: x, s: r(o[1])? },
                "XOR" => Instr::Xor { d: x, s: r(o[1])? },
                "SWAP" => Instr::Swap { a: x, b: r(o[1])? },
                "EXCH" => Instr::Exch {
                    d: x,
                    a: mem(o[1])?,
                },
                _ => Instr::Mxor {
                    d: x,
                    a: mem(o[1])?,
                },
            }
        }
        "NEG" | "SWAPBR" | "PARK" | "WAKE" | "PARKZ" | "WAKEZ" | "BURN" | "IN_EXCH"
        | "OUT_COMMIT" => {
            let d = r(arity(args, 1)?[0])?;
            match op {
                "NEG" => Instr::Neg { d },
                "SWAPBR" => Instr::Swapbr { d },
                "PARK" => Instr::Park { d },
                "WAKE" => Instr::Wake { d },
                "PARKZ" => Instr::Parkz { d },
                "WAKEZ" => Instr::Wakez { d },
                "BURN" => Instr::Burn { d },
                "IN_EXCH" => Instr::In { d },
                _ => Instr::Out { s: d },
            }
        }
        "ADDI" | "XORI" => {
            let o = arity(args, 2)?;
            let (d, imm) = (r(o[0])?, imm(o[1])?);
            if op == "ADDI" {
                Instr::Addi { d, imm }
            } else {
                Instr::Xori { d, imm }
            }
        }
        "ANDX" | "ORX" | "MAC" | "SLTUX" | "CSWAP" => {
            let o = arity(args, 3)?;
            let (x, a, b) = (r(o[0])?, r(o[1])?, r(o[2])?);
            match op {
                "ANDX" => Instr::Andx { d: x, a, b },
                "ORX" => Instr::Orx { d: x, a, b },
                "MAC" => Instr::Mac { d: x, a, b },
                "SLTUX" => Instr::Sltux { d: x, a, b },
                _ => Instr::Cswap { c: x, a, b },
            }
        }
        "SLLX" | "SRLX" => {
            let o = arity(args, 3)?;
            let (d, a, sh) = (r(o[0])?, r(o[1])?, shamt(eval(o[2], labels)?)?);
            if op == "SLLX" {
                Instr::Sllx { d, a, sh }
            } else {
                Instr::Srlx { d, a, sh }
            }
        }
        "ROTL" | "ROTR" => {
            let o = arity(args, 2)?;
            let (d, sh) = (r(o[0])?, shamt(eval(o[1], labels)?)?);
            if op == "ROTL" {
                Instr::Rotl { d, sh }
            } else {
                Instr::Rotr { d, sh }
            }
        }
        "BNZ" | "CBNZ" | "BGTZ" | "CBGTZ" => {
            let o = arity(args, 2)?;
            let s = r(o[0])?;
            let come = op.starts_with('C');
            let off = off16(o[1], come)?;
            match op {
                "BNZ" => Instr::Bnz { s, off },
                "CBNZ" => Instr::Cbnz { s, off },
                "BGTZ" => Instr::Bgtz { s, off },
                _ => Instr::Cbgtz { s, off },
            }
        }
        "BRA" => Instr::Bra {
            off: off26(arity(args, 1)?[0], false)?,
        },
        "CBRA" => Instr::Cbra {
            off: off26(arity(args, 1)?[0], true)?,
        },
        _ => return Err(format!("unknown mnemonic `{op}`")),
    };
    Ok(i)
}

/// Strip leading `name:` labels from a line, recording each at `here`.
fn strip_labels<'a>(mut s: &'a str, here: u32, labels: &mut Labels) -> Result<&'a str, String> {
    while let Some(k) = s.find(':') {
        let name = s[..k].trim();
        if !is_ident(name) {
            break;
        }
        // the mnemonics are upper case (`tests/asm_errors.rs`), so this is the
        // upper-cased name's lookup, with no copy of the name
        if MNEMONICS.iter().any(|m| m.eq_ignore_ascii_case(name)) || reg_named(name).is_some() {
            return Err(format!("`{name}` cannot be a label"));
        }
        if labels.insert(name.to_string(), here).is_some() {
            return Err(format!("label `{name}` defined twice"));
        }
        s = s[k + 1..].trim_start();
    }
    Ok(s)
}

/// Pass 1: labels and statements.
fn pass1(src: &str) -> Result<(Labels, Vec<Stmt<'_>>, u32), AsmError> {
    let mut stmts = Vec::new();
    let (labels, here) = scan(src, |line, head, args| {
        let head = head.to_ascii_uppercase();
        stmts.push(Stmt { line, head, args });
    })?;
    Ok((labels, stmts, here))
}

/// The lines of pass 1: the labels and the number of program words, each
/// statement given to `stmt` (its line, its head as written, its
/// operands).
fn scan<'a>(
    src: &'a str,
    mut stmt: impl FnMut(usize, &'a str, &'a str),
) -> Result<(Labels, u32), AsmError> {
    let mut labels = Labels::new();
    let mut here: u32 = 0;
    for (k, raw) in src.lines().enumerate() {
        let line = k + 1;
        let err = |msg| AsmError { line, msg };
        let text = raw.split(';').next().unwrap_or("").trim();
        let text = strip_labels(text, here, &mut labels).map_err(err)?;
        if text.is_empty() {
            continue;
        }
        let (head, args) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        if !head.starts_with('.') || head.eq_ignore_ascii_case(".WORD") {
            here = here
                .checked_add(1)
                .ok_or_else(|| err("program too long".into()))?;
        }
        stmt(line, head, args);
    }
    Ok((labels, here))
}

/// The machine settings the directives collect.
struct Setup {
    nregs: usize,
    nparks: Option<usize>,
    mem_words: usize,
    data: Vec<(usize, Vec<u32>)>,
    regs: Vec<(Reg, u32)>,
    park: Vec<(Reg, u32)>,
    input: Vec<u32>,
    pc: u32,
    br: u32,
    dir: Dir,
}

/// A 32-bit word value (signed or unsigned spelling).
fn word(s: &str, labels: &Labels) -> Result<u32, String> {
    field(eval(s, labels)?, 32, "word")
}

/// A register and a value: `rN, v`.
fn reg_value(args: &str, labels: &Labels) -> Result<(Reg, u32), String> {
    let o = arity(args, 2)?;
    Ok((reg(o[0])?, word(o[1], labels)?))
}

/// Apply one machine-setup directive.
fn directive(st: &mut Setup, head: &str, args: &str, labels: &Labels) -> Result<(), String> {
    let one = || arity(args, 1).map(|o| o[0]);
    match head {
        ".REGS" => st.nregs = count(eval(one()?, labels)?, "register count")?,
        ".PARKS" => st.nparks = Some(count(eval(one()?, labels)?, "park flag count")?),
        ".MEM" => st.mem_words = count(eval(one()?, labels)?, "memory size")?,
        ".DATA" => {
            let o = operands(args);
            let (a, vs) = o.split_first().ok_or("`.data` needs an address")?;
            let a = count(eval(a, labels)?, "address")?;
            let vs = vs
                .iter()
                .map(|v| word(v, labels))
                .collect::<Result<_, _>>()?;
            st.data.push((a, vs));
        }
        ".INPUT" => {
            for v in operands(args) {
                st.input.push(word(v, labels)?);
            }
        }
        ".REG" => st.regs.push(reg_value(args, labels)?),
        ".PARK" => st.park.push(reg_value(args, labels)?),
        ".PC" => st.pc = word(one()?, labels)?,
        ".BR" => st.br = word(one()?, labels)?,
        ".DIR" => {
            st.dir = match one()?.to_ascii_lowercase().as_str() {
                "fwd" => Dir::Forward,
                "bwd" => Dir::Backward,
                d => return Err(format!("direction must be fwd or bwd, found `{d}`")),
            }
        }
        _ => return Err(format!("unknown directive `{}`", head.to_ascii_lowercase())),
    }
    Ok(())
}

/// Build the initial machine from the settings and the program words.
fn build(st: Setup, prog: Vec<u32>) -> Result<Machine, String> {
    let mut m = Machine::new(prog, st.nregs, st.mem_words);
    if let Some(n) = st.nparks {
        m.park = vec![0; n];
    }
    for (a, vs) in st.data {
        let end = a.checked_add(vs.len()).filter(|&e| e <= m.mem.len());
        let end =
            end.ok_or_else(|| format!("`.data` at {a} runs past {} data words", m.mem.len()))?;
        m.mem[a..end].copy_from_slice(&vs);
    }
    for (r, v) in st.regs {
        if r.index() >= m.regs.len() || r == Reg::ZERO {
            return Err(format!(
                "`.reg` names {r}, which is r0 or not in the register file"
            ));
        }
        m.set_reg(r, v);
    }
    for (r, v) in st.park {
        let x = m.park.get_mut(r.index());
        *x.ok_or_else(|| format!("`.park` names {r}, which has no park flag"))? = v;
    }
    m.input.extend(st.input);
    m.pc = st.pc;
    m.br = st.br;
    m.dir = st.dir;
    Ok(m)
}

/// The labels of a source file and the program index each names, without
/// assembling it (so an offset that does not fit its field is no error).
pub fn labels(src: &str) -> Result<Labels, AsmError> {
    scan(src, |_, _, _| {}).map(|(labels, _)| labels)
}

/// The labels of a source file and its number of instructions (and
/// `.word`s), from the first pass alone: the operands are not read, so a
/// part of a program that names labels of other parts reads too.
pub fn extent(src: &str) -> Result<(Labels, u32), AsmError> {
    scan(src, |_, _, _| {})
}

/// Assemble a source file.
pub fn assemble(src: &str) -> Result<Program, AsmError> {
    let (labels, stmts, _) = pass1(src)?;
    let mut st = Setup {
        nregs: 32,
        nparks: None,
        mem_words: 16,
        data: vec![],
        regs: vec![],
        park: vec![],
        input: vec![],
        pc: 0,
        br: 0,
        dir: Dir::Forward,
    };
    let (mut prog, mut lines, mut expects) = (Vec::new(), Vec::new(), Vec::new());
    let mut last_line = 0;
    for s in &stmts {
        let err = |msg| AsmError { line: s.line, msg };
        last_line = s.line;
        let here = prog.len() as u32;
        match s.head.as_str() {
            ".WORD" => {
                let w = arity(s.args, 1).and_then(|o| word(o[0], &labels));
                prog.push(w.map_err(err)?);
                lines.push(s.line);
            }
            ".EXPECT" => expects.push(parse_expect(s.args, &labels).map_err(err)?),
            h if h.starts_with('.') => directive(&mut st, h, s.args, &labels).map_err(err)?,
            op => {
                let i = instr(op, s.args, here, &labels).map_err(err)?;
                prog.push(encode(i));
                lines.push(s.line);
            }
        }
    }
    let machine = build(st, prog).map_err(|msg| AsmError {
        line: last_line,
        msg,
    })?;
    Ok(Program {
        code: Lazy::default(),
        machine,
        labels,
        lines,
        expects,
    })
}
