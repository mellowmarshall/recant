//! The array's activity counters (spec/engine/README.md §2.2, §5): what
//! the energy ledger ([`crate::ledger`]) reads, and nothing else of a run.
//!
//! **Sites.** A move is counted by the site it touches ([`crossing`]):
//! `SEND` or `UNRECV` into a link latch is one link word, into an edge
//! port one word out (adiabatic → CMOS); `RECV` or `UNSEND` from an edge
//! port is one word in (CMOS → adiabatic). `RECV` and `UNSEND` from a
//! link latch take a word whose crossing was counted where it entered the
//! latch.
//!
//! **Backward.** A backward cycle undoes the operations of a forward one
//! and moves the same words over the same sites, so it counts each undone
//! operation as its forward operation into [`Counters::backward`]; a full
//! backward run then has the forward run's activity. `latch_word_cycles`
//! counts the full link latches at the end of each cycle in forward order
//! (for a backward cycle, the state it starts from).

use std::collections::BTreeMap;

use crate::config::{Config, Topology};
use crate::op::{Class, Op};

/// The activity of a run in one direction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// Operations by class (`NOP` excluded).
    pub classes: BTreeMap<Class, u64>,
    /// Non-`NOP` cycles per PE.
    pub busy: Vec<u64>,
    /// Words moved into PE-to-PE link latches.
    pub link_words: u64,
    /// Words received from edge ports (CMOS → adiabatic).
    pub port_in: u64,
    /// Words sent to edge ports (adiabatic → CMOS).
    pub port_out: u64,
    /// Full link latches summed over the cycles' ends.
    pub latch_word_cycles: u64,
}

/// The counters of the array: forward and backward activity, cycles and
/// the configuration's size.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// The forward cycles' activity.
    pub forward: Activity,
    /// The backward cycles' activity (module docs).
    pub backward: Activity,
    /// Forward cycles run.
    pub cycles: u64,
    /// Backward cycles run.
    pub backward_cycles: u64,
    /// Words of the configuration image (`image::to_image`).
    pub config_words: u64,
}

/// What a move crosses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crossing {
    /// Into a PE-to-PE link latch.
    Link,
    /// From an edge port into the array.
    PortIn,
    /// From the array into an edge port.
    PortOut,
}

/// The crossing `op` of `pe` makes on `topo` (module docs), `None` for a
/// non-move or a word taken from a link latch.
pub fn crossing(topo: &Topology, pe: usize, op: Op) -> Option<Crossing> {
    match op {
        Op::Send { dir, .. } => Some(match topo.port(pe, dir) {
            Some(_) => Crossing::PortOut,
            None => Crossing::Link,
        }),
        Op::Unrecv { dir, .. } => Some(match topo.neighbour(pe, dir) {
            Some(_) => Crossing::Link,
            None => Crossing::PortOut,
        }),
        Op::Recv { dir, .. } => topo
            .neighbour(pe, dir)
            .is_none()
            .then_some(Crossing::PortIn),
        Op::Unsend { dir, .. } => topo.port(pe, dir).map(|_| Crossing::PortIn),
        _ => None,
    }
}

impl Activity {
    /// No activity on `pes` PEs.
    pub fn new(pes: usize) -> Activity {
        Activity {
            busy: vec![0; pes],
            ..Activity::default()
        }
    }

    /// Count `op` of `pe` on `topo`.
    pub fn count(&mut self, topo: &Topology, pe: usize, op: Op) {
        if op == Op::Nop {
            return;
        }
        *self.classes.entry(op.class()).or_default() += 1;
        self.busy[pe] += 1;
        match crossing(topo, pe, op) {
            Some(Crossing::Link) => self.link_words += 1,
            Some(Crossing::PortIn) => self.port_in += 1,
            Some(Crossing::PortOut) => self.port_out += 1,
            None => {}
        }
    }

    /// The activity of one complete forward run of `cfg`'s static
    /// schedule, without `latch_word_cycles` (which needs the state).
    pub fn of_schedule(cfg: &Config) -> Activity {
        let mut a = Activity::new(cfg.topo.pes());
        if cfg.repeat == 0 {
            return a;
        }
        let outer = u64::from(cfg.repeat);
        for seg in &cfg.segments {
            if seg.repeat == 0 {
                continue;
            }
            let mut once = Activity::new(cfg.topo.pes());
            for slot in &seg.slots {
                for (pe, &op) in slot.iter().enumerate() {
                    once.count(&cfg.topo, pe, op);
                }
            }
            let r = outer * u64::from(seg.repeat);
            for (c, n) in once.classes {
                let entry = a.classes.entry(c).or_default();
                *entry = entry.saturating_add(n.saturating_mul(r));
            }
            for (b, n) in a.busy.iter_mut().zip(once.busy) {
                *b = b.saturating_add(n.saturating_mul(r));
            }
            a.link_words = a
                .link_words
                .saturating_add(once.link_words.saturating_mul(r));
            a.port_in = a.port_in.saturating_add(once.port_in.saturating_mul(r));
            a.port_out = a.port_out.saturating_add(once.port_out.saturating_mul(r));
        }
        a
    }

    /// The operations of `class` counted.
    pub fn of(&self, class: Class) -> u64 {
        self.classes.get(&class).copied().unwrap_or(0)
    }
}
