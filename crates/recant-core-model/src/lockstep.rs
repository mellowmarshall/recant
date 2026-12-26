//! The model against the emulator: each thread's machine runs on the core
//! and on `recant_emu` side by side, and the two architectural states
//! (registers, park flags, PC, BR, DIR, data memory, input and output) are
//! compared after every instruction the core retires, and the whole
//! machine, program memory too, at every stop (trap and machine); no
//! instruction writes program memory. A run goes from each machine's start
//! until a step stops; the back run flips DIR on the drained thread and
//! runs until a step stops again (as `recant_emu::check` does).

use std::cell::Cell;

use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_emu::machine::{Machine, Res, Trap};
use recant_emu::step::run;
use recant_emu::trace::step_pc;

use crate::events::Events;
use crate::invariants::{Invariant, Violation};
use crate::pipeline::{Core, UnFetch};
use crate::tank::{Recovery, TankBalance};
use crate::timing::Timing;
use crate::uop::Class;

/// One leg (the run or the back run) of one thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leg {
    /// Instructions retired, each compared.
    pub retired: u64,
    /// The trap it stopped with.
    pub trap: Option<Trap>,
}

/// The lockstep result of a group of machines run as barrel threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lockstep {
    /// Each thread's run and back run.
    pub legs: Vec<[Leg; 2]>,
    /// The core's events over both legs.
    pub events: Events,
    /// The emulator's steps by [`Class`], counted from the emulator's own
    /// machine (the instruction at its step PC), both legs.
    pub emu_classes: [u64; 6],
    /// The emulator's EXCH and MXOR steps, both legs.
    pub emu_mem: u64,
    #[doc = "Cumulative tank balances at the first and second stops, continuous across DIR."]
    pub tank: [TankBalance; 2],
}

/// The emulator's next step from `m`: its machine after one step, or its
/// stop.
fn emu_step(m: Machine) -> Res {
    run(1, Res::Run(m))
}

/// Run `machines` as barrel threads of a core of shape `timing`, each for
/// at most `limit` instructions per leg, against the emulator. An error
/// names the first difference or the invariant that failed.
pub fn there_and_back(
    timing: Timing,
    unfetch: UnFetch,
    machines: Vec<Machine>,
    limit: u64,
) -> Result<Lockstep, String> {
    there_and_back_on(Core::new(timing, unfetch, machines), limit)
}

/// [`there_and_back`] on `core` as built (its read-only region, if any,
/// included), against the emulator from its threads' machines.
pub fn there_and_back_on(mut core: Core, limit: u64) -> Result<Lockstep, String> {
    let mut recovery = Recovery::new(&core)?;
    let mut emus: Vec<Option<Machine>> = core.threads.iter().map(|t| Some(t.m.clone())).collect();
    let mut out = Lockstep {
        legs: vec![
            [Leg {
                retired: 0,
                trap: None
            }; 2];
            emus.len()
        ],
        events: Events::default(),
        emu_classes: [0; 6],
        emu_mem: 0,
        tank: [TankBalance::default(); 2],
    };
    for leg in 0..2 {
        if leg == 1 {
            for (t, slot) in emus.iter_mut().enumerate() {
                let e = slot.as_mut().expect("emulator machine present");
                let dir = e.dir.flip();
                core.set_dir(t, dir).map_err(|v| v.to_string())?;
                e.dir = dir;
            }
        }
        let mut first: Option<String> = None;
        let mut counts = ([0u64; 6], 0u64);
        let mut retired = vec![0u64; emus.len()];
        let burns = Cell::new(0u8);
        let threads = core.timing.threads;
        core.run_checked(limit, |t, m| {
            let e = emus[t].take().expect("emulator machine present");
            if let Some(&w) = e.prog.get(step_pc(&e) as usize) {
                let i = decode(w);
                counts.0[Class::of(i).index()] += 1;
                counts.1 += u64::from(!crate::mem::sequence(i).is_empty());
                if matches!(i, Instr::Burn { .. }) {
                    burns.set(burns.get() + 1);
                }
            }
            retired[t] += 1;
            emus[t] = Some(match emu_step(e) {
                Res::Run(e) => {
                    if first.is_none() && !same_state(&e, m) {
                        first = Some(format!("thread {t}, leg {leg}, after {} steps: {}", retired[t], diff(&e, m)));
                    }
                    e
                }
                Res::Stop(trap, e) => {
                    if first.is_none() {
                        first = Some(format!("thread {t}, leg {leg}: the emulator stops with {trap} where the core retires"));
                    }
                    e
                }
            });
        }, |snap| {
            let expected = burns.replace(0);
            if snap.wb_burns != expected {
                return Err(Violation {
                    invariant: Invariant::BurnDissipation,
                    cycle: snap.cycle,
                    thread: (snap.cycle % threads as u64) as usize,
                    detail: format!("WB retired {} burns, emulator retired {expected}", snap.wb_burns),
                });
            }
            recovery.push(snap)
        })
        .map_err(|v| v.to_string())?;
        out.tank[leg] = recovery.balance();
        if let Some(f) = first {
            return Err(f);
        }
        for (t, slot) in emus.iter().enumerate() {
            let model = core.outcome(t);
            let trap = model.trap();
            if trap.is_none() {
                return Err(format!(
                    "thread {t}, leg {leg}: no stop within {limit} steps"
                ));
            }
            out.legs[t][leg] = Leg {
                retired: retired[t],
                trap,
            };
            let e = slot.as_ref().expect("emulator machine present");
            let want = emu_step(e.clone());
            if want != model {
                return Err(format!(
                    "thread {t}, leg {leg}: the core ends {:?}, the emulator {:?}: {}",
                    trap,
                    want.trap(),
                    diff(want.machine(), model.machine())
                ));
            }
        }
        for (k, n) in counts.0.iter().enumerate() {
            out.emu_classes[k] += n;
        }
        out.emu_mem += counts.1;
    }
    out.events = core.events;
    Ok(out)
}

/// `a` and `b` equal in every field but program memory.
fn same_state(a: &Machine, b: &Machine) -> bool {
    a.pc == b.pc
        && a.br == b.br
        && a.dir == b.dir
        && a.regs == b.regs
        && a.park == b.park
        && a.mem == b.mem
        && a.input == b.input
        && a.output == b.output
}

/// The first field where `a` (emulator) and `b` (core) differ.
fn diff(a: &Machine, b: &Machine) -> String {
    let fields: [(&str, bool); 9] = [
        ("pc", a.pc == b.pc),
        ("br", a.br == b.br),
        ("dir", a.dir == b.dir),
        ("regs", a.regs == b.regs),
        ("park", a.park == b.park),
        ("mem", a.mem == b.mem),
        ("prog", a.prog == b.prog),
        ("input", a.input == b.input),
        ("output", a.output == b.output),
    ];
    match fields.iter().find(|(_, same)| !same) {
        Some((name, _)) => format!(
            "{name} differs (emulator pc {:#x} br {:#x} regs {:x?}; core pc {:#x} br {:#x} regs {:x?})",
            a.pc, a.br, a.regs, b.pc, b.br, b.regs
        ),
        None => "equal".into(),
    }
}
