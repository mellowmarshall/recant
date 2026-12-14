//! The backend claims' state besides the words (#332): the program's data
//! memory, the park flags and the stop codes, for a program that uses them
//! (`Compiled::uses_memory`).
//!
//! - **Memory.** The start's program memory is a free array `m0` (its words
//!   0 .. `msize`, [`crate::pisa_state::Data`]) on both sides: the R-MIR
//!   run's memory (`crate::machine::Mem`, size `msize`) and the PISA-T
//!   machine's. The frame, the spill slots and the stack lie past `msize`
//!   (recant-backend README, The data memory), in the constant map, so a
//!   variable's home in the frame is never in the array (else the program
//!   is refused).
//! - **Flags.** A variable's flag is its home register's. The start has
//!   every flag live, as a run line's start has. A variable in the frame
//!   has no flag (the backend refuses to park one), so its flag must stay
//!   live.
//! - **Stops** ([`Traps::matches`]): a core stop is a PISA-T trap as
//!   `Compiled::core_stop` maps them, `SMem` by the trap stub's position
//!   (`Compiled::stubs`), and `SAssert` as `TCome` on a `CBNZ` on the
//!   condition register forward, on a `BNZ` on it backward, or on an
//!   `AssertZero`'s `CBRA` forward, its `BNZ` backward, by position
//!   (`Compiled::assert_traps`, #2110), as `Compiled::run` reads them.

use crate::backend_cert::BackendError;
use crate::machine::{self, Code};
use crate::pisa::{Stop, Why};
use crate::pisa_merge::Merged;
use crate::pisa_state::Data;
use crate::rmir_block::{Join, Snap};
use crate::smtlib::{Script, Sort, and, eq, or};
use recant_backend::regs::{Home, Layout};
use recant_backend::{Compiled, Target};
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::isa::Reg;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::Dir;

/// The start's program memory: a free array of `p`'s `msize` words, when
/// `p` uses the memory or park flags (else `None`: a run of words alone).
pub fn start(s: &mut Script, p: &Compiled) -> Option<Data> {
    p.uses_memory().then(|| Data {
        array: s.declare("mem_start", Sort::Mem),
        size: p.layout.msize(),
    })
}

/// The homes of `p`'s variables, refused when one lies in the program's
/// memory (below `msize`).
pub fn homes_outside(p: &Compiled) -> Result<(), String> {
    let msize = p.layout.msize();
    let inside =
        (0..p.layout.vars()).find(|i| matches!(p.layout.home(*i), Home::Word(a) if a < msize));
    match inside {
        Some(i) => Err(format!(
            "variable {i}'s home is in the program's memory (below msize {msize})"
        )),
        None => Ok(()),
    }
}

/// The claims on the flags: each register's flag in `m` is its variable's
/// flag in `parks` (a register that is no variable's home live), and a
/// variable in the frame is live.
pub fn flags(p: &Compiled, m: &Merged, parks: &[String]) -> Vec<String> {
    let mut want = vec![machine::live(); 32];
    let mut out = Vec::new();
    for (i, f) in parks.iter().enumerate() {
        match p.layout.home(i) {
            Home::Reg(r) => want[r.index()] = f.clone(),
            Home::Word(_) => out.push(eq(f, &machine::live())),
        }
    }
    out.extend(m.park.iter().zip(&want).map(|(a, b)| eq(a, b)));
    out
}

/// The claim on the program's memory: `m`'s array is `end`.
pub fn memory(m: &Merged, end: &Option<String>) -> Vec<String> {
    match (&m.data, end) {
        (Some(a), Some(b)) => vec![eq(a, b)],
        _ => Vec::new(),
    }
}

/// The indices of every `BURN` of a `burn` statement's code (its rule
/// instance's two words, by its step's label): the only `BURN`s a
/// backward step may meet as a horizon in a simulation claim.
pub fn burns(p: &Compiled) -> std::collections::BTreeSet<u32> {
    let mut out = std::collections::BTreeSet::new();
    for s in &p.steps {
        let Some(&start) = p.program.labels.get(&s.target.step(s.block, s.at)) else {
            continue;
        };
        let mut at = start;
        for i in &s.insts {
            let Some(r) = recant_backend::rules::rule(&i.rule) else {
                break;
            };
            let n = r.code.iter().flat_map(|c| c.lines()).count() as u32;
            if i.rule == "burn" {
                out.extend(at..at + n);
            }
            at += n;
        }
    }
    out
}

/// The traps that stand for core stops in a run of a program: its trap
/// stubs' `EXCH` indices (`Compiled::stubs`), its `AssertZero` traps of
/// each direction (`Compiled::assert_traps`) and its layout, whose
/// condition registers are the valid branch conditions
/// (`Layout::is_cond_reg`, #692, #784).
pub struct Traps {
    stubs: Vec<u32>,
    forward: Vec<u32>,
    backward: Vec<u32>,
    layout: Layout,
}

impl Traps {
    /// The traps of `p`.
    pub fn of(p: &Compiled) -> Traps {
        let sorted = |h: std::collections::HashSet<u32>| {
            let mut v: Vec<u32> = h.into_iter().collect();
            v.sort_unstable();
            v
        };
        Traps {
            stubs: sorted(p.stubs()),
            forward: sorted(p.assert_traps(EmuDir::Forward)),
            backward: sorted(p.assert_traps(EmuDir::Backward)),
            layout: p.layout,
        }
    }

    /// Is the PISA-T stop `t` of a run in direction `dir` the core stop
    /// `code`?
    pub fn matches(&self, t: &Stop, dir: Dir, code: Code) -> bool {
        let at = t.m.next(dir);
        match code {
            Code::Assert => {
                let (check, zero, zeros) = match dir {
                    Dir::Forward => ("ICbnz", "ICbra", &self.forward),
                    Dir::Backward => ("IBnz", "IBnz", &self.backward),
                };
                let cond = t.instr.name == check
                    && matches!(t.instr.field("s"), Ok(s) if self.layout.is_cond_reg(Reg::from_bits(s)));
                let assert_zero = t.instr.name == zero && zeros.binary_search(&at).is_ok();
                t.why == Why::TCome && (cond || assert_zero)
            }
            Code::Mem => t.why == Why::TMem && self.stubs.binary_search(&at).is_ok(),
            Code::Parked => t.why == Why::TPark,
            Code::Null => t.why == Why::TNull,
            Code::Horizon => t.why == Why::THorizon,
            Code::Fuel => false,
        }
    }
}

/// The sentence a claim on `p`'s stops adds when `p` has an `AssertZero`
/// (#2110): its trap is a `TCome` that stands for `SAssert` too.
pub fn assert_zero_text(p: &Compiled) -> &'static str {
    match p.assert_traps(EmuDir::Forward).is_empty() {
        true => "",
        false => {
            " An AssertZero's trap (the rule assert-zero's code, BNZ a, 2; BRA 1; CBRA 1, by position: a TCome on its CBRA forward, on its BNZ backward) also stands for SAssert."
        }
    }
}

/// The claim on a stopped R-MIR run (`stop` its code): for each code, the
/// PISA-T run stops at one of the traps that stand for it.
pub fn stopped(p: &Compiled, stops: &[Stop], dir: Dir, stop: &str) -> String {
    let traps = Traps::of(p);
    let each = Code::ALL.iter().map(|c| {
        let guards: Vec<String> = stops
            .iter()
            .filter(|t| traps.matches(t, dir, *c))
            .map(|t| t.guard.clone())
            .collect();
        crate::smtlib::app("=>", &[&eq(stop, &c.lit()), &or(&guards)])
    });
    and(&each.collect::<Vec<_>>())
}

/// A `Bool`: the machine of stop `t` holds the state `snap`, the state
/// before the statement where the R-MIR run stopped (module doc): each
/// variable's word and flag in its register; each variable in the frame its
/// word in its frame word, or that frame word 0 and its word in a distinct
/// pool register (in `r1..r28`, neither a variable's home nor `cond`, so
/// cached spilled variables remain sound across straight-line stretches,
/// #676; [`crate::backend_match::frame_vars`]); and the program's memory. A run of words alone has no memory and
/// every flag live, so only its words are compared (#358).
pub fn at_stop(
    s: &mut Script,
    homes: &[Home],
    cond: u32,
    t: &Stop,
    snap: &Snap,
) -> Result<String, BackendError> {
    let mut out = Vec::new();
    // a run of words alone (no memory on either side) has every flag live
    let words_alone = t.m.data.is_none() && snap.mem.is_none();
    let mut frame_vars: Vec<(String, &str)> = Vec::new();
    for (i, h) in homes.iter().enumerate() {
        let (word, park) = (&snap.words[i], &snap.parks[i]);
        match h {
            Home::Reg(r) => {
                out.push(eq(&t.m.reg(r.bits()).term(), word));
                if !words_alone {
                    out.push(eq(&t.m.park[r.index()], park));
                }
            }
            Home::Word(a) => frame_vars.push((t.m.word(*a).term(), word.as_str())),
        }
    }
    if !frame_vars.is_empty() {
        let pool: Vec<String> = (1..29u32)
            .filter(|&r| r != cond && !homes.contains(&Home::Reg(Reg::from_bits(r))))
            .map(|r| t.m.reg(r).term())
            .collect();
        crate::backend_match::frame_vars(s, &frame_vars, pool, &mut out);
    }
    match (&t.m.data, &snap.mem) {
        (Some(d), Some(a)) => out.push(eq(&d.array, a)),
        (None, None) => {}
        _ => {
            return Err(BackendError::Mismatch(format!(
                "the stop at index {}: one side holds the program's memory, the other none",
                t.m.pc
            )));
        }
    }
    Ok(and(&out))
}

/// The claim on a stop with code `code` (a literal, or a term) and the
/// state `snap` of a run in direction `how.1` (`how.0` the program's
/// traps): for each core stop, the PISA-T run stops at one of the traps
/// that stand for it ([`Traps::matches`]) with that state ([`at_stop`]).
///
/// `join`, for a join's assertion site: the indices of that join's own
/// come-froms ([`come_froms`]); an `SAssert` is then a `TCome` at one of
/// them only.
pub fn stops_as(
    s: &mut Script,
    homes: &[Home],
    (traps, dir): (&Traps, Dir),
    stops: &[&Stop],
    (code, snap): (&str, &Snap),
    join: Option<&[u32]>,
) -> Result<String, BackendError> {
    let cond = traps.layout.cond().bits();
    let mut each = Vec::new();
    for c in Code::ALL {
        let own = |t: &&&Stop| c != Code::Assert || join.is_none_or(|j| j.contains(&t.m.next(dir)));
        let holds = stops
            .iter()
            .filter(|t| traps.matches(t, dir, c))
            .filter(own)
            .map(|t| Ok(and(&[t.guard.clone(), at_stop(s, homes, cond, t, snap)?])))
            .collect::<Result<Vec<String>, BackendError>>()?;
        each.extend(match code.starts_with("(_ bv") {
            true if code != c.lit() => None,
            true => Some(or(&holds)),
            false => Some(crate::smtlib::app(
                "=>",
                &[&eq(code, &c.lit()), &or(&holds)],
            )),
        });
    }
    Ok(and(&each))
}

/// The indices of the come-froms that stand for the assertion of `join`
/// in a run of `p` in direction `dir`: forward, the `CBNZ` of one of its
/// labels; backward, the `BNZ` of one, in the code the forward run takes
/// (a procedure the R-MIR run takes backward is the code of its other
/// direction, run backward). A near label has it at its landing (`P_tL`)
/// or jump (`P_sL`); a far label at its near pair (`P_hL`, `P_nL`: there
/// `P_tL` and `P_sL` are the far `CBRA` and `BRA`, `recant_backend::far`).
/// Each index is checked to hold that instruction on the condition
/// register; a join with none is an error.
pub fn come_froms(p: &Compiled, join: &Join, dir: Dir) -> Result<Vec<u32>, BackendError> {
    let code = match join.proc {
        None => Target::Main,
        Some((i, d)) if dir == Dir::Forward => Target::Proc(i, d),
        Some((i, d)) => Target::Proc(i, d.flip()),
    };
    let kinds = match dir {
        Dir::Forward => ['h', 't'],
        Dir::Backward => ['n', 's'],
    };
    let checks = |at: u32| {
        let w = p.program.machine.prog.get(at as usize).copied();
        match (w.map(decode), dir) {
            (Some(Instr::Cbnz { s, .. }), Dir::Forward) => p.layout.is_cond_reg(s),
            (Some(Instr::Bnz { s, .. }), Dir::Backward) => p.layout.is_cond_reg(s),
            _ => false,
        }
    };
    let at: Vec<u32> = join
        .labels
        .iter()
        .flat_map(|l| kinds.map(|k| code.link(k, *l)))
        .filter_map(|n| p.program.labels.get(&n).copied())
        .filter(|at| checks(*at))
        .collect();
    match at.is_empty() {
        true => Err(BackendError::Mismatch(format!(
            "no {} on the condition register in {} for the join of labels {:?}",
            match dir {
                Dir::Forward => "CBNZ",
                Dir::Backward => "BNZ",
            },
            code.prefix(),
            join.labels
        ))),
        false => Ok(at),
    }
}

#[cfg(test)]
#[path = "backend_machine_tests.rs"]
mod tests;
