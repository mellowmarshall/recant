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
//! - **Stops** ([`matches`]): a core stop is a PISA-T trap as
//!   `Compiled::core_stop` maps them, `SMem` by the trap stub's position
//!   (`Compiled::stubs`), and `SAssert` as `TCome` on a `CBNZ` on the
//!   condition register forward, on a `BNZ` on it backward (as
//!   `Compiled::run` reads them).

use crate::backend_cert::BackendError;
use crate::machine::{self, Code};
use crate::pisa::{Stop, Why};
use crate::pisa_merge::Merged;
use crate::pisa_state::Data;
use crate::rmir_block::{Join, Snap};
use crate::smtlib::{Script, Sort, and, eq, lit, or};
use recant_backend::regs::Home;
use recant_backend::{Compiled, Target};
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::isa::Reg;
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

/// Is the PISA-T stop `t` of a run in direction `dir` the core stop
/// `code`? `layout` defines the valid branch condition registers
/// (`Layout::is_cond_reg`, #692).
pub fn matches(
    stubs: &[u32],
    layout: recant_backend::regs::Layout,
    t: &Stop,
    dir: Dir,
    code: Code,
) -> bool {
    let at = t.m.next(dir);
    match code {
        Code::Assert => {
            let check = match dir {
                Dir::Forward => "ICbnz",
                Dir::Backward => "IBnz",
            };
            t.why == Why::TCome
                && t.instr.name == check
                && matches!(
                    t.instr.field("s"),
                    Ok(s) if layout.is_cond_reg(recant_emu::isa::Reg::from_bits(s))
                )
        }
        Code::Mem => t.why == Why::TMem && stubs.contains(&at),
        Code::Parked => t.why == Why::TPark,
        Code::Null => t.why == Why::TNull,
        Code::Horizon => t.why == Why::THorizon,
        Code::Fuel => false,
    }
}

/// The claim on a stopped R-MIR run (`stop` its code): for each code, the
/// PISA-T run stops at one of the traps that stand for it.
pub fn stopped(p: &Compiled, stops: &[Stop], dir: Dir, stop: &str) -> String {
    let stubs: Vec<u32> = p.stubs().into_iter().collect();
    let each = Code::ALL.iter().map(|c| {
        let guards: Vec<String> = stops
            .iter()
            .filter(|t| matches(&stubs, p.layout, t, dir, *c))
            .map(|t| t.guard.clone())
            .collect();
        crate::smtlib::app("=>", &[&eq(stop, &c.lit()), &or(&guards)])
    });
    and(&each.collect::<Vec<_>>())
}

/// Maximum unmatched nonzero pool registers supported by the exact bitmask DP
/// in [`match_frame_vars`]: the backend's widest pool beside frame variables
/// (`recant_backend::regs::MAX_SPILL_POOL`, #731), so `m <= 10` (`2^10`
/// states). Past the cap the check refuses (it never weakens the matching).
const MAX_POOL_DP: usize = recant_backend::regs::MAX_SPILL_POOL as usize;

/// Encode injective frame-variable matching at a stop: each `(at, word)` pair
/// (where `at` is the frame word's SMT term and `word` is the R-MIR variable's
/// SMT term) holds either `at = word` or (`at = 0` and `reg = word`) for
/// pairwise-distinct pool registers `reg` from `pool`.
///
/// Only frame words already holding the constant zero term `(_ bv0 32)` (every
/// cached or swapped-out frame variable in both `pisa::run` and `sim_effect`
/// writes constant 0 to the frame word) may match a pool register; every other
/// frame variable matches its frame word directly (`eq(at, word)`). That keeps
/// the strengthening sound (it implies the general disjunction) and bounds the
/// DP variables to at most the currently swapped-out frame words.
///
/// Three passes keep the common case zero-overhead:
/// 1. Non-zero frame words (`at != (_ bv0 32)`) and syntactic home matches
///    (`at == word`) emit `eq(at, word)` directly, consuming no pool register.
/// 2. Remaining (`at == (_ bv0 32)`) syntactic pool matches (`reg == word`)
///    greedily claim `reg`; swapping any other variable off `reg` preserves
///    satisfiability and injectivity (`at_i = 0 ∧ reg = w_i` means `H(i)` gives
///    `w_i = 0` so `P(j, reg) ⇒ H(j)`, and `P(i, r')` gives `r' = reg` so
///    `P(j, reg) ⇒ P(j, r')`).
/// 3. Remaining `k` zero-frame variables against `m` unclaimed nonzero pool
///    registers (zero pool registers are pruned since `0 = w` is already `H`):
///    `m == 0` forces `0 = w`; `k == 1` emits one `or`; `k >= 2` builds the
///    exact bottom-up bitmask DP via `Script::define` (never `let`).
fn match_frame_vars(
    s: &mut Script,
    frame_vars: &[(String, &str)],
    mut pool: Vec<String>,
    out: &mut Vec<String>,
    pc: u32,
) -> Result<(), BackendError> {
    let zero = lit(32, 0);
    pool.retain(|r| *r != zero);

    // Pass 1: syntactic home match or non-zero frame word (not swapped out).
    let mut after_p1: Vec<&str> = Vec::new();
    for (at, word) in frame_vars {
        if at.as_str() == *word || *at != zero {
            out.push(eq(at, word));
        } else {
            after_p1.push(*word);
        }
    }

    // Pass 2: greedy syntactic pool match for zero frame words.
    let mut rem: Vec<&str> = Vec::new();
    for word in after_p1 {
        if let Some(pos) = pool.iter().position(|r| r == word) {
            let reg = pool.remove(pos);
            out.push(eq(&reg, word));
        } else {
            rem.push(word);
        }
    }

    // Pass 3: exact injective matching of remaining zero-frame vars against unclaimed pool regs.
    let (k, m) = (rem.len(), pool.len());
    if k == 0 {
        return Ok(());
    }
    if m == 0 {
        for word in rem {
            out.push(eq(&zero, word));
        }
        return Ok(());
    }
    if k == 1 {
        let word = rem[0];
        let mut alts = Vec::with_capacity(1 + m);
        alts.push(eq(&zero, word));
        alts.extend(pool.iter().map(|r| eq(r, word)));
        out.push(or(&alts));
        return Ok(());
    }
    if m > MAX_POOL_DP {
        return Err(BackendError::Mismatch(format!(
            "the stop at index {pc}: {m} nonzero pool registers exceeds injective matching cap {MAX_POOL_DP}"
        )));
    }

    // Bottom-up bitmask DP over reachable masks `mask` (`m - popcount(mask) <= j`).
    let states = 1usize << m;
    let full = states - 1;
    let mut next: Vec<Option<String>> = vec![None; states];
    for (j, &word) in rem.iter().enumerate().rev() {
        let last = j + 1 == k;
        let h_term = eq(&zero, word);
        let h = if j == 0 {
            h_term
        } else {
            s.define("sh", Sort::Bool, &h_term)
        };
        let pe: Vec<String> = pool
            .iter()
            .map(|r| {
                let t = eq(r, word);
                if j == 0 {
                    t
                } else {
                    s.define("sp", Sort::Bool, &t)
                }
            })
            .collect();

        let mut cur: Vec<Option<String>> = vec![None; states];
        for mask in 0..states {
            let used = m - mask.count_ones() as usize;
            if used > j {
                continue;
            }
            let home_opt = if last {
                h.clone()
            } else {
                and(&[h.clone(), next[mask].clone().expect("reachable next mask")])
            };
            let expr = if mask == 0 {
                home_opt
            } else {
                let mut alts = Vec::with_capacity(1 + mask.count_ones() as usize);
                alts.push(home_opt);
                for (p, ep) in pe.iter().enumerate() {
                    if (mask & (1 << p)) == 0 {
                        continue;
                    }
                    let branch = if last {
                        ep.clone()
                    } else {
                        and(&[
                            ep.clone(),
                            next[mask ^ (1 << p)].clone().expect("reachable child mask"),
                        ])
                    };
                    alts.push(branch);
                }
                or(&alts)
            };
            cur[mask] = Some(if j == 0 || (mask == 0 && last) {
                expr
            } else {
                s.define("sm", Sort::Bool, &expr)
            });
        }
        next = cur;
    }
    out.push(next[full].take().expect("full mask at layer 0"));
    Ok(())
}

/// A `Bool`: the machine of stop `t` holds the state `snap`, the state
/// before the statement where the R-MIR run stopped (module doc): each
/// variable's word and flag in its register; each variable in the frame its
/// word in its frame word, or that frame word 0 and its word in a distinct
/// pool register (in `r1..r28`, neither a variable's home nor `cond`, so
/// cached spilled variables remain sound across straight-line stretches,
/// #676); and the program's memory. A run of words alone has no memory and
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
        match_frame_vars(s, &frame_vars, pool, &mut out, t.m.pc)?;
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
/// state `snap` of a run in direction `how.2` (`how` the trap stubs and
/// the condition register): for each core stop, the PISA-T run stops at
/// one of the traps that stand for it ([`matches`]) with that state
/// ([`at_stop`]).
///
/// `join`, for a join's assertion site: the indices of that join's own
/// come-froms ([`come_froms`]); an `SAssert` is then a `TCome` at one of
/// them only.
pub fn stops_as(
    s: &mut Script,
    homes: &[Home],
    (stubs, layout, dir): (&[u32], recant_backend::regs::Layout, Dir),
    stops: &[&Stop],
    (code, snap): (&str, &Snap),
    join: Option<&[u32]>,
) -> Result<String, BackendError> {
    let cond = layout.cond().bits();
    let mut each = Vec::new();
    for c in Code::ALL {
        let own = |t: &&&Stop| c != Code::Assert || join.is_none_or(|j| j.contains(&t.m.next(dir)));
        let holds = stops
            .iter()
            .filter(|t| matches(stubs, layout, t, dir, c))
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
            (Some(Instr::Cbnz { s, .. }), Dir::Forward) => p.is_cond_reg(s),
            (Some(Instr::Bnz { s, .. }), Dir::Backward) => p.is_cond_reg(s),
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
