use recant_mir::ir::Dir;

use crate::array::{Array, State};
use crate::gals_channel::Channel;
use crate::gals_exec::{GalsError, IslandClock, IslandStats};
use crate::kernels::Plan;
use crate::op::Op;

#[derive(Default, Clone)]
struct Port {
    tx: Option<Binding>,
    rx: Option<Binding>,
}

#[derive(Clone, Copy)]
pub(crate) struct Binding {
    pub(crate) link: usize,
    pub(crate) peer_period: u64,
}

struct Transfer {
    port: usize,
    binding: Binding,
    incoming: Option<u32>,
}

/// The calendar owns clock and edge accounting for both array slots and
/// banked word traces. A core issues at most one local slot per edge.
pub(crate) trait Core: Send + Sync {
    fn state(&self) -> &State;
    fn total_ops(&self, dir: Dir) -> u128;
    fn halted(&self, dir: Dir) -> bool;
    fn tick(
        &mut self,
        dir: Dir,
        now: u128,
        links: &mut [Channel],
        stats: &mut IslandStats,
    ) -> Result<Tick, GalsError>;
}

pub(crate) struct Island {
    pub(crate) core: Box<dyn Core>,
    pub(crate) clock: IslandClock,
    pub(crate) stats: IslandStats,
    pub(crate) start_ops: u128,
}

impl Island {
    pub(crate) fn new(clock: IslandClock, core: impl Core + 'static) -> Self {
        Self {
            clock,
            core: Box::new(core),
            stats: IslandStats::default(),
            start_ops: 0,
        }
    }
}

pub(crate) struct ArrayCore {
    array: Array,
    ports: Vec<Port>,
    transfers: Vec<Transfer>,
}

pub(crate) enum Tick {
    Progress,
    Export(usize),
    Waiting,
    Blocked,
}

/// Check the common credit and arrival gates before issuing any local effects.
pub(crate) fn preflight(
    channel: &Channel,
    dir: Dir,
    now: u128,
    sending: bool,
    stats: &mut IslandStats,
) -> Result<Option<u32>, Tick> {
    if sending {
        if channel.can_send(now) {
            return Ok(None);
        }
        stats.send_stalls += 1;
    } else {
        if let Some(word) = channel.ready(dir, now) {
            return Ok(Some(word));
        }
        stats.recv_stalls += 1;
    }
    Err(if channel.in_flight(now) {
        Tick::Waiting
    } else {
        Tick::Blocked
    })
}

impl ArrayCore {
    pub(crate) fn new(clock: IslandClock, plan: Plan) -> Result<Self, GalsError> {
        clock.validate()?;
        let mut array = Array::new(plan.config).map_err(GalsError::Config)?;
        let n = array.config().topo.ports();
        for (port, input) in plan.inputs {
            if port >= n {
                return Err(GalsError::Invalid("input port"));
            }
            array.push(port, &input);
        }
        Ok(Self {
            array,
            ports: vec![Port::default(); n],
            transfers: Vec::new(),
        })
    }

    pub(crate) fn bind(
        &mut self,
        port: usize,
        tx: bool,
        binding: Binding,
    ) -> Result<(), GalsError> {
        let p = self
            .ports
            .get_mut(port)
            .ok_or(GalsError::Invalid("link port"))?;
        let side = if tx {
            &mut p.tx
        } else {
            if !self.array.state().inputs[port].is_empty() {
                return Err(GalsError::Invalid("link input owned by host"));
            }
            &mut p.rx
        };
        if side.replace(binding).is_some() {
            return Err(GalsError::Invalid("shared channel endpoint"));
        }
        Ok(())
    }

    fn pc(&self, dir: Dir) -> Option<u64> {
        let cycle = self.array.state().cycle;
        match dir {
            Dir::Forward => (!self.array.done()).then_some(cycle),
            Dir::Backward => cycle.checked_sub(1),
        }
    }

    /// Array checks the whole slot atomically. On a fault only the
    /// temporary inputs need withdrawing. No FIFO has committed yet.
    fn issue(&mut self, dir: Dir, now: u128, links: &mut [Channel]) -> Result<(), GalsError> {
        for t in &self.transfers {
            if let Some(word) = t.incoming {
                let (input, output) = self.array.port_fifos(t.port);
                match dir {
                    Dir::Forward => input.push_back(word),
                    Dir::Backward => output.push(word),
                }
            }
        }
        let result = match dir {
            Dir::Forward => self.array.step(),
            Dir::Backward => self.array.step_back(),
        };
        for t in self.transfers.drain(..) {
            let channel = &mut links[t.binding.link];
            let (input, output) = self.array.port_fifos(t.port);
            if result.is_err() {
                if t.incoming.is_some() {
                    match dir {
                        Dir::Forward => input.clear(),
                        Dir::Backward => output.clear(),
                    }
                }
            } else if t.incoming.is_some() {
                channel.recv(dir);
            } else {
                let word = match dir {
                    Dir::Forward => output.pop(),
                    Dir::Backward => input.pop_front(),
                }
                .expect("issued port move");
                channel.send(dir, now, word, t.binding.peer_period);
            }
        }
        result.map(|_| ()).map_err(GalsError::Fault)
    }
}

impl Core for ArrayCore {
    fn state(&self) -> &State {
        self.array.state()
    }

    /// Read the array's committed non-padding work without scanning its slots.
    fn total_ops(&self, dir: Dir) -> u128 {
        let counters = self.array.counters();
        let activity = match dir {
            Dir::Forward => &counters.forward,
            Dir::Backward => &counters.backward,
        };
        activity.busy.iter().map(|&n| u128::from(n)).sum()
    }

    fn halted(&self, dir: Dir) -> bool {
        self.pc(dir).is_none()
    }

    /// Each side of a physical port can occur just once per slot. Check
    /// all credits and arrival gates before touching any array or FIFO.
    fn tick(
        &mut self,
        dir: Dir,
        now: u128,
        links: &mut [Channel],
        stats: &mut IslandStats,
    ) -> Result<Tick, GalsError> {
        self.transfers.clear();
        let cfg = self.array.config();
        let ops = cfg
            .slot_at(self.pc(dir).expect("live island"))
            .expect("valid cycle");
        for (pe, &op) in ops.iter().enumerate() {
            let Some(port) = op.dir().and_then(|side| cfg.topo.port(pe, side)) else {
                continue;
            };
            let p = &self.ports[port];
            let binding = match op {
                Op::Send { .. } => p.tx,
                Op::Recv { .. } => p.rx,
                Op::Unsend { .. } if p.tx.is_some() => {
                    return Err(GalsError::Invalid("forward unsend on link"));
                }
                Op::Unrecv { .. } if p.rx.is_some() => {
                    return Err(GalsError::Invalid("forward unrecv on link"));
                }
                _ => None,
            };
            let Some(binding) = binding else { continue };
            let channel = &links[binding.link];
            let sending = matches!(op, Op::Send { .. }) == (dir == Dir::Forward);
            let incoming = match preflight(channel, dir, now, sending, stats) {
                Ok(word) => word,
                Err(stall) => return Ok(stall),
            };
            self.transfers.push(Transfer {
                port,
                binding,
                incoming,
            });
        }
        self.issue(dir, now, links)?;
        stats.active_ticks += 1;
        Ok(Tick::Progress)
    }
}
