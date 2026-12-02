//! Checked programs: the `.expect` directives and the round-trip check.
//!
//! A program's *run* goes from its initial machine in its initial direction
//! until a step stops. Its *back* run flips the direction at that stop and
//! runs until a step stops again. The check verifies that:
//!
//! - every stopping step leaves the machine exactly as it was;
//! - after `j` back steps the machine equals the run's machine `j` steps
//!   before its stop (all registers, BR, PC, park flags, memories, input and
//!   output), so a back run of as many steps as the run ends on the initial
//!   machine;
//! - each `.expect` holds:
//!
//! | Directive | Holds when |
//! |---|---|
//! | `.expect run TRAP N` | the run stops with `TRAP` after `N` steps |
//! | `.expect back TRAP N` | the back run stops with `TRAP` after `N` steps |
//! | `.expect reg rN V` | at the run's stop, register N is V |
//! | `.expect mem A V` | at the run's stop, data word A is V |
//! | `.expect park rN V` | at the run's stop, the park flag of N is V |
//! | `.expect pc E`, `.expect br V` | at the run's stop, PC is E (a label is its index), BR is V |
//! | `.expect out V ...` | at the run's stop, the output log is exactly V ... |

use std::collections::BTreeSet;

use crate::asm::Program;
use crate::asm_operand::{Labels, count, eval, field, reg};
use crate::encoding::decode;
use crate::isa::Reg;
use crate::machine::{Dir, Machine, Trap};
use crate::step::step;

/// One `.expect` directive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Expect {
    /// The run stops with this trap after this many steps.
    Run(Trap, u64),
    /// The back run stops with this trap after this many steps.
    Back(Trap, u64),
    /// A register value at the run's stop.
    Reg(Reg, u32),
    /// A data word (address, value) at the run's stop.
    Mem(usize, u32),
    /// A park flag at the run's stop.
    Park(Reg, u32),
    /// The PC at the run's stop.
    Pc(u32),
    /// BR at the run's stop.
    Br(u32),
    /// The output log at the run's stop.
    Out(Vec<u32>),
}

/// Parse the operands of `.expect`.
pub fn parse_expect(args: &str, labels: &Labels) -> Result<Expect, String> {
    let (kind, rest) = args
        .trim()
        .split_once(char::is_whitespace)
        .unwrap_or((args.trim(), ""));
    let toks: Vec<&str> = rest
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .collect();
    let w = |s: &str| field(eval(s, labels)?, 32, "value");
    let two = || match toks.as_slice() {
        [a, b] => Ok((*a, *b)),
        _ => Err(format!("`.expect {kind}` needs two operands")),
    };
    let stop = || -> Result<(Trap, u64), String> {
        let (t, n) = two()?;
        let trap = Trap::from_name(t).ok_or_else(|| format!("unknown trap `{t}`"))?;
        Ok((trap, count(eval(n, labels)?, "step count")? as u64))
    };
    Ok(match kind {
        "run" => stop().map(|(t, n)| Expect::Run(t, n))?,
        "back" => stop().map(|(t, n)| Expect::Back(t, n))?,
        "reg" => two().and_then(|(r, v)| Ok(Expect::Reg(reg(r)?, w(v)?)))?,
        "park" => two().and_then(|(r, v)| Ok(Expect::Park(reg(r)?, w(v)?)))?,
        "mem" => {
            two().and_then(|(a, v)| Ok(Expect::Mem(count(eval(a, labels)?, "address")?, w(v)?)))?
        }
        "pc" => Expect::Pc(w(rest)?),
        "br" => Expect::Br(w(rest)?),
        "out" => Expect::Out(toks.iter().map(|t| w(t)).collect::<Result<_, _>>()?),
        _ => return Err(format!("unknown expectation `{kind}`")),
    })
}

/// What a checked program did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The run's stop and its number of steps.
    pub run: (Trap, u64),
    /// The back run's stop and its number of steps.
    pub back: (Trap, u64),
    /// Opcodes of the instructions that completed a step, in either run.
    pub executed: BTreeSet<u32>,
    /// The machine where the back run stopped.
    pub end: Machine,
}

/// Step with `step` until a stop, at most `limit` steps; check that the
/// stopping step left the machine unchanged. Calls `each` with the step
/// number and the machine after every completed step. A step that claims
/// to have run an instruction past the end of program memory is a fault:
/// the spec stops such a step with `TPc`.
fn run_to_stop(
    m: &mut Machine,
    limit: u64,
    executed: &mut BTreeSet<u32>,
    step: impl Fn(&mut Machine) -> Result<(), Trap>,
    mut each: impl FnMut(u64, &Machine) -> Result<(), String>,
) -> Result<(Trap, u64), String> {
    for n in 0..=limit {
        let before = m.clone();
        match step(m) {
            Err(t) if *m == before => return Ok((t, n)),
            Err(t) => {
                return Err(format!(
                    "step {} stopped with {t} but changed the machine",
                    n + 1
                ));
            }
            Ok(()) => {
                let at = match m.dir {
                    Dir::Forward => before.pc,
                    Dir::Backward => m.pc,
                };
                let Some(&w) = m.prog.get(at as usize) else {
                    return Err(format!("step {} ran past the program end", n + 1));
                };
                executed.insert(decode(w).opcode());
                each(n + 1, m)?;
            }
        }
    }
    Err(format!("no stop within {limit} steps"))
}

/// Check one expectation against the machine at the run's stop.
fn holds(e: &Expect, m: &Machine) -> Result<(), String> {
    let (what, got, want) = match e {
        Expect::Run(..) | Expect::Back(..) => return Ok(()),
        Expect::Reg(r, v) => (format!("{r}"), m.reg(*r), *v),
        Expect::Park(r, v) => (format!("park {r}"), m.park_flag(*r), *v),
        Expect::Mem(a, v) => {
            let Some(&got) = m.mem.get(*a) else {
                return Err(format!("mem[{a}] is out of bounds (len {})", m.mem.len()));
            };
            (format!("mem[{a}]"), got, *v)
        }
        Expect::Pc(v) => ("pc".into(), m.pc, *v),
        Expect::Br(v) => ("br".into(), m.br, *v),
        Expect::Out(v) if m.output == *v => return Ok(()),
        Expect::Out(v) => return Err(format!("output {:?}, expected {v:?}", m.output)),
    };
    if got == want {
        Ok(())
    } else {
        Err(format!(
            "{what} = {got} ({:#x}), expected {want} ({want:#x})",
            got
        ))
    }
}

fn matches_with_dir(got: &Machine, want: &Machine, dir: Dir) -> bool {
    let Machine {
        pc,
        br,
        dir: _,
        regs,
        park,
        mem,
        prog,
        input,
        output,
    } = want;
    got.dir == dir
        && got.pc == *pc
        && got.br == *br
        && got.regs == *regs
        && got.park == *park
        && got.mem == *mem
        && got.prog == *prog
        && got.input == *input
        && got.output == *output
}

/// Run a program, back-run it, and check every expectation (see module
/// docs). `limit` bounds each run.
pub fn check(p: &Program, limit: u64) -> Result<Report, String> {
    let mut executed = BTreeSet::new();
    let mut traj = vec![p.machine.clone()];
    let mut m = p.machine.clone();
    let run = run_to_stop(&mut m, limit, &mut executed, step, |_, m| {
        traj.push(m.clone());
        Ok(())
    })
    .map_err(|e| format!("run: {e}"))?;
    for e in &p.expects {
        holds(e, &m).map_err(|e| format!("at the run's stop: {e}"))?;
    }
    let dir = m.dir.flip();
    let mut b = m.with_dir(dir);
    let n = run.1 as usize;
    let back = run_to_stop(&mut b, limit, &mut executed, step, |j, x| {
        match n.checked_sub(j as usize) {
            Some(k) if !matches_with_dir(x, &traj[k], dir) => Err(format!(
                "back step {j} gives {x:?}, but the run had {:?} there",
                traj[k]
            )),
            _ => Ok(()),
        }
    })
    .map_err(|e| format!("back: {e}"))?;
    for e in &p.expects {
        match *e {
            Expect::Run(t, k) if (t, k) != run => {
                return Err(format!(
                    "run stopped with {} after {} steps, expected {t} after {k}",
                    run.0, run.1
                ));
            }
            Expect::Back(t, k) if (t, k) != back => {
                return Err(format!(
                    "back run stopped with {} after {} steps, expected {t} after {k}",
                    back.0, back.1
                ));
            }
            _ => {}
        }
    }
    Ok(Report {
        run,
        back,
        executed,
        end: b,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step that reports success for an instruction past the end of
    /// program memory is reported as a fault, not a panic on the fetch.
    #[test]
    fn a_step_past_the_program_end_stops_with_tpc() {
        let mut m = Machine::new(vec![0], 4, 0);
        m.pc = 7;
        let start = m.clone();
        let mut executed = BTreeSet::new();
        let jump = |m: &mut Machine| {
            m.pc = m.pc.wrapping_add(1);
            Ok(())
        };
        let r = run_to_stop(&mut m, 10, &mut executed, jump, |_, _| Ok(()));
        assert_eq!(r, Err("step 1 ran past the program end".to_string()));
        assert_ne!(m, start);
        assert!(executed.is_empty());
    }

    #[test]
    fn expect_mem_out_of_bounds_is_rejected() {
        let p = crate::asm::assemble(".expect mem 99 0\n  HALT\n").expect("assembles");
        let err = check(&p, 10).expect_err("out-of-bounds .expect mem must fail");
        assert!(err.contains("out of bounds"), "{err}");
    }

    #[test]
    fn check_respects_backward_initial_direction() {
        let mut p = crate::asm::assemble("  ADDI r1, 1\n  HALT\n").expect("assembles");
        p.machine.dir = Dir::Backward;
        let r = check(&p, 10).expect("backward from pc 0 stops cleanly with TPc");
        assert_eq!(r.run, (Trap::TPc, 0));
    }
}
