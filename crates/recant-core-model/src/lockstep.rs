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
use crate::pipeline::{Core, CycleView, UnFetch};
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
    let mut reference = Reference::new(&core)?;
    let forward = reference.run_leg(&mut core, limit, 0, |_, _| {})?;
    let first = reference.balance();
    reference.reverse(&mut core)?;
    let back = reference.run_leg(&mut core, limit, 1, |_, _| {})?;
    Ok(Lockstep {
        legs: forward
            .threads
            .into_iter()
            .zip(back.threads)
            .map(|(a, b)| [a, b])
            .collect(),
        events: core.events,
        emu_classes: std::array::from_fn(|k| forward.classes[k] + back.classes[k]),
        emu_mem: forward.mem + back.mem,
        tank: [first, reference.balance()],
    })
}

pub(crate) struct LegStats {
    pub threads: Vec<Leg>,
    pub classes: [u64; 6],
    pub mem: u64,
}

/// The emulator machines and tank remain continuous across the direction change.
#[derive(Clone, Debug)]
pub(crate) struct Reference {
    emus: Vec<Option<Machine>>,
    recovery: Recovery,
}

impl Reference {
    pub(crate) fn new(core: &Core) -> Result<Self, String> {
        Ok(Self {
            emus: core.threads.iter().map(|t| Some(t.m.clone())).collect(),
            recovery: Recovery::new(core)?,
        })
    }

    pub(crate) fn balance(&self) -> TankBalance {
        self.recovery.balance()
    }

    pub(crate) fn reverse(&mut self, core: &mut Core) -> Result<(), String> {
        for (t, slot) in self.emus.iter_mut().enumerate() {
            let e = slot.as_mut().expect("emulator machine present");
            e.dir = e.dir.flip();
            core.set_dir(t, e.dir).map_err(|v| v.to_string())?;
        }
        Ok(())
    }

    pub(crate) fn run_leg(
        &mut self,
        core: &mut Core,
        limit: u64,
        leg: usize,
        mut on_cycle: impl FnMut(CycleView<'_>, TankBalance),
    ) -> Result<LegStats, String> {
        let Self { emus, recovery } = self;
        let mut legs = Vec::with_capacity(emus.len());
        let mut first: Option<String> = None;
        let mut counts = ([0u64; 6], 0u64);
        let mut retired = vec![0u64; emus.len()];
        let burns = Cell::new(0u8);
        let threads = core.timing.threads;
        let retire = |t: usize, m: &Machine| {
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
                        first = Some(format!(
                            "thread {t}, leg {leg}, after {} steps: {}",
                            retired[t],
                            diff(&e, m)
                        ));
                    }
                    e
                }
                Res::Stop(trap, e) => {
                    first.get_or_insert_with(|| format!(
                        "thread {t}, leg {leg}: the emulator stops with {trap} where the core retires"
                    ));
                    e
                }
            });
        };
        core.run_checked(limit, retire, |view| {
            let snap = view.snap;
            let expected = burns.replace(0);
            if snap.wb_burns != expected {
                return Err(Violation {
                    invariant: Invariant::BurnDissipation,
                    cycle: snap.cycle,
                    thread: (snap.cycle % threads as u64) as usize,
                    detail: format!(
                        "WB retired {} burns, emulator retired {expected}",
                        snap.wb_burns
                    ),
                });
            }
            recovery.push(snap)?;
            on_cycle(view, recovery.balance());
            Ok(())
        })
        .map_err(|v| v.to_string())?;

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
            legs.push(Leg {
                retired: retired[t],
                trap,
            });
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
        Ok(LegStats {
            threads: legs,
            classes: counts.0,
            mem: counts.1,
        })
    }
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

impl Reference {
    /// Mutable emulator state for a host action on a drained thread.
    pub(crate) fn host_machine(&mut self, t: usize) -> &mut Machine {
        self.emus[t].as_mut().expect("emulator machine present")
    }

    /// Clock an idle barrel between segments. All loaded contexts retain their state.
    pub(crate) fn idle(
        &mut self,
        core: &mut Core,
        cycles: u64,
        mut observe: impl FnMut(&crate::pipeline::CycleSnap),
    ) -> Result<(), String> {
        crate::trace::drained(core)?;
        for thread in &mut core.threads {
            thread.limit = 0;
            thread.issued = 0;
            thread.ready_cycle = 0;
        }
        for _ in 0..cycles {
            core.step(
                &mut |_, _| unreachable!("idle retirement"),
                true,
                &mut |view| {
                    self.recovery.push(view.snap)?;
                    observe(view.snap);
                    Ok(())
                },
            )
            .map_err(|v| v.to_string())?;
            for (thread, slot) in core.threads.iter().zip(&self.emus) {
                if Some(&thread.m) != slot.as_ref() {
                    return Err(format!("idle state differs at cycle {}", core.cycle));
                }
            }
        }
        recant_meter::charge(recant_meter::Unit::Core, cycles);
        Ok(())
    }
}
