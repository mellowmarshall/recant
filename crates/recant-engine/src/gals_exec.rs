use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap};

pub use recant_mir::ir::Dir;

use crate::array::{Fault, State};
use crate::config::ConfigError;
use crate::gals_channel::{Channel, PendingWord, Transit};
use crate::gals_island::{ArrayCore, Binding, Island, Tick};
use crate::gals_wdm::{InterconnectSpec, LinkStats};
use crate::kernels::Plan;

/// A local clock with edges at phase + n × period, in integer picoseconds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IslandClock {
    /// Strictly positive period.
    pub period_ps: u64,
    /// Initial phase in the half-open interval [0, period).
    pub phase_ps: u64,
}

impl IslandClock {
    /// Check that the phase is canonical and the period advances time.
    pub fn validate(self) -> Result<(), GalsError> {
        if self.phase_ps >= self.period_ps {
            return Err(GalsError::Invalid("clock period or phase"));
        }
        Ok(())
    }
}

/// Exactly one writer and one reader. Opposite directions on the same
/// physical ports require two independent connections.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Connection {
    /// (Island index, output port).
    pub from: (usize, usize),
    /// (Island index, input port).
    pub to: (usize, usize),
    /// Physical assumptions for this link.
    pub spec: InterconnectSpec,
}

/// Failures leave the last committed prefix available for inversion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GalsError {
    /// Invalid topology, link or clock parameters.
    Invalid(&'static str),
    /// Rejected local array configuration.
    Config(ConfigError),
    /// A local cycle failed its operand or timing checks.
    Fault(Fault),
    /// Every live island is blocked and no word is traveling.
    Deadlock {
        /// Live island ids, sorted.
        islands: Vec<usize>,
    },
    /// Edge budget exhausted, including unsuccessful attempts.
    StepLimitExceeded,
}

/// Reversible state in construction order. Performance counters and
/// scheduling calendars are external to the simulated machine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GalsState {
    /// Registers, latches, port memories and local program counters.
    pub islands: Vec<State>,
    /// Oldest to newest in forward order, including in-flight words.
    pub channels: Vec<Vec<PendingWord>>,
}

/// Each scheduled edge counts exactly once, by its first blocking port
/// in PE order when several operations are stalled.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct IslandStats {
    /// Local cycles issued, including scheduled padding.
    pub active_ticks: u64,
    /// Edges blocked by a full FIFO or a busy wavelength bank.
    pub send_stalls: u64,
    /// Edges blocked by missing or traveling data.
    pub recv_stalls: u64,
}

/// Measurements since the start of the current direction.
#[derive(Clone, Debug, PartialEq)]
pub struct RunStats {
    /// Time through the end of the last scheduled cycle, ps.
    pub elapsed_ps: u128,
    /// Per-island ticks in construction order.
    pub islands: Vec<IslandStats>,
    /// Per-channel occupancy, flight and energy in connection order.
    pub links: Vec<LinkStats>,
}

/// Globally asynchronous, locally synchronous arrays. The next event
/// is always the least (edge time, island id). A blocked slot retains
/// its PC. No program can choose a channel based on readiness.
///
/// Reversal runs the inverse local slot streams with reversed FIFO
/// dependencies. Only the causal word order must reverse. The two
/// schedules can have different stall counts and independent wall times.
pub struct GalsExecutor {
    islands: Vec<Island>,
    links: Vec<Channel>,
    edges: BinaryHeap<Reverse<(u128, usize)>>,
    blocked: BTreeSet<usize>,
    dir: Dir,
    now: u128,
    elapsed_ps: u128,
    ticks: u64,
    pub(crate) export: Option<(usize, usize)>,
}

impl GalsExecutor {
    /// Connect two or more local array plans. Linked inputs are owned
    /// exclusively by the executor. Other ports retain their host FIFOs.
    pub fn new(
        plans: Vec<(IslandClock, Plan)>,
        connections: &[Connection],
    ) -> Result<Self, GalsError> {
        let routes = connections.iter().map(|c| (c.from, c.to, c.spec));
        Self::connect(plans, routes, |spec, sender, receiver| {
            spec.validate(sender, receiver)?;
            let transit = Transit {
                flight_ps: spec.flight_ps(sender),
                word_pj: spec.word_pj(),
            };
            Ok(Channel::new(spec.depth(), spec.lanes(), transit, transit))
        })
    }

    /// Both symmetric and directional transports use the same binding,
    /// credit, scheduling and reversal machinery.
    pub(crate) fn connect<T>(
        plans: Vec<(IslandClock, Plan)>,
        routes: impl IntoIterator<Item = ((usize, usize), (usize, usize), T)>,
        channel: impl Fn(T, IslandClock, IslandClock) -> Result<Channel, GalsError>,
    ) -> Result<Self, GalsError> {
        if plans.len() < 2 {
            return Err(GalsError::Invalid("need at least two islands"));
        }
        let mut islands = plans
            .into_iter()
            .map(|(clock, plan)| ArrayCore::new(clock, plan).map(|core| (clock, core)))
            .collect::<Result<Vec<_>, _>>()?;
        let mut links = Vec::new();
        for (link, ((a, tx), (b, rx), spec)) in routes.into_iter().enumerate() {
            if a == b || a >= islands.len() || b >= islands.len() {
                return Err(GalsError::Invalid("link endpoints"));
            }
            let (sender, receiver) = (islands[a].0, islands[b].0);
            links.push(channel(spec, sender, receiver)?);
            islands[a].1.bind(
                tx,
                true,
                Binding {
                    link,
                    peer_period: receiver.period_ps,
                },
            )?;
            islands[b].1.bind(
                rx,
                false,
                Binding {
                    link,
                    peer_period: sender.period_ps,
                },
            )?;
        }
        let islands = islands
            .into_iter()
            .map(|(clock, core)| Island::new(clock, core))
            .collect();
        Ok(Self::assemble(islands, links))
    }

    pub(crate) fn assemble(islands: Vec<Island>, links: Vec<Channel>) -> Self {
        let mut machine = Self {
            export: None,
            islands,
            links,
            edges: BinaryHeap::new(),
            blocked: BTreeSet::new(),
            dir: Dir::Forward,
            now: 0,
            elapsed_ps: 0,
            ticks: 0,
        };
        machine.start(Dir::Forward);
        machine
    }

    /// Inspect the whole machine without draining outputs.
    pub fn state(&self) -> GalsState {
        GalsState {
            islands: self
                .islands
                .iter()
                .map(|i| i.core.state().clone())
                .collect(),
            channels: self.links.iter().map(|l| l.snapshot(self.now)).collect(),
        }
    }

    /// Read measurements without resetting a paused run.
    pub fn stats(&self) -> RunStats {
        RunStats {
            elapsed_ps: self.elapsed_ps,
            islands: self.islands.iter().map(|i| i.stats).collect(),
            links: self.links.iter().map(|l| l.stats.clone()).collect(),
        }
    }

    pub(crate) fn direction(&self) -> Dir {
        self.dir
    }

    pub(crate) fn issued_ops(&self) -> impl Iterator<Item = u128> + '_ {
        self.islands
            .iter()
            .map(|i| i.core.total_ops(self.dir) - i.start_ops)
    }

    fn start(&mut self, dir: Dir) {
        self.edges.clear();
        self.blocked.clear();
        for (id, island) in self.islands.iter_mut().enumerate() {
            island.stats = IslandStats::default();
            island.start_ops = island.core.total_ops(dir);
            if !island.core.halted(dir) {
                self.edges.push(Reverse((island.clock.phase_ps.into(), id)));
            }
        }
        for link in &mut self.links {
            link.turn(self.now);
        }
        self.dir = dir;
        self.now = 0;
        self.elapsed_ps = 0;
        self.ticks = 0;
    }

    fn edge(&mut self) -> Result<(), GalsError> {
        let &Reverse((now, id)) = self.edges.peek().expect("live island");
        let island = &mut self.islands[id];
        let next = now + u128::from(island.clock.period_ps);
        let tick = island
            .core
            .tick(self.dir, now, &mut self.links, &mut island.stats)?;
        self.now = now;
        self.elapsed_ps = self.elapsed_ps.max(next);
        self.edges.pop();
        if !island.core.halted(self.dir) {
            self.edges.push(Reverse((next, id)));
        }
        match tick {
            Tick::Progress => self.blocked.clear(),
            Tick::Export(port) => {
                self.blocked.clear();
                self.export = Some((id, port));
            }
            Tick::Waiting => {}
            Tick::Blocked => {
                self.blocked.insert(id);
                if self.blocked.len() == self.edges.len()
                    && !self.links.iter().any(|l| l.in_flight(now))
                {
                    return Err(GalsError::Deadlock {
                        islands: self.blocked.iter().copied().collect(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Run at most `max_ticks` edges and return whether all islands halted.
    /// Resume the same calendar on another call, or change direction at
    /// any prefix. Charge one Core cycle per attempt, including faults.
    pub fn advance(&mut self, dir: Dir, max_ticks: u64) -> Result<bool, GalsError> {
        if self.dir != dir {
            self.start(dir);
        }
        self.export = None;
        let mut spent = 0;
        let result = (|| {
            while !self.edges.is_empty() && spent < max_ticks && self.export.is_none() {
                self.ticks = self
                    .ticks
                    .checked_add(1)
                    .ok_or(GalsError::StepLimitExceeded)?;
                spent += 1;
                self.edge()?;
            }
            Ok(self.edges.is_empty())
        })();
        recant_meter::charge(recant_meter::Unit::Core, spent);
        result
    }

    pub(crate) fn island_state(&self, id: usize) -> &State {
        self.islands[id].core.state()
    }

    pub(crate) fn elapsed_ps(&self) -> u128 {
        self.elapsed_ps
    }

    pub(crate) fn ticks(&self) -> u64 {
        self.ticks
    }

    pub(crate) fn launched(&self) -> u64 {
        self.links.iter().map(|link| link.stats.words).sum()
    }

    pub(crate) fn received(&self) -> impl Iterator<Item = &[u32]> {
        self.links.iter().map(Channel::received)
    }

    /// Retire outstanding flights on a halted trace with resident FIFO words.
    pub(crate) fn settle(&mut self) {
        for channel in &self.links {
            self.now = self.now.max(channel.last_arrival());
        }
        self.elapsed_ps = self.elapsed_ps.max(self.now);
    }

    /// Require completion within the given total edge budget.
    pub fn run(&mut self, dir: Dir, max_ticks: u64) -> Result<(), GalsError> {
        if !self.advance(dir, max_ticks)? {
            return Err(GalsError::StepLimitExceeded);
        }
        Ok(())
    }
}
