use super::{BridgeError as Error, BridgeFabric, BridgeFault, BridgeSpec, MAX_SIM_CYCLES, Result};

#[doc = "Stimulus and time bound for one round trip or committed delivery."]
#[derive(Clone, Copy, Debug)]
pub struct Simulation<'a> {
    #[doc = "Periodic backpressure sampled on receiving edges. Empty means always ready."]
    pub ready: &'a [bool],
    #[doc = "Commit the final delivery and attempt reversal."]
    pub commit: bool,
    #[doc = "Corrupt the first complete frame on a ready edge."]
    pub inject: Option<BridgeFault>,
    #[doc = "Limit on distinct edge times, counting simultaneous edges once."]
    pub max_cycles: usize,
}

impl Default for Simulation<'_> {
    fn default() -> Self {
        Self {
            ready: &[],
            commit: false,
            inject: None,
            max_cycles: MAX_SIM_CYCLES,
        }
    }
}

#[doc = "Observed data and final state, including rejected transactions."]
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BridgeRun {
    #[doc = "Forward deliveries in FIFO order."]
    pub forward: Vec<u64>,
    #[doc = "Return deliveries in chronological order."]
    pub backward: Vec<u64>,
    #[doc = "Edge times including synchronization and drain."]
    pub cycles: usize,
    #[doc = "Peak physical occupancy."]
    pub max_occupancy: usize,
    #[doc = "Last receive attempt passed the ready/valid handshake."]
    pub accepted: bool,
    #[doc = "Commit request on the last attempted frame."]
    pub commit_requested: bool,
    #[doc = "Last frame or credit check failed."]
    pub bad: bool,
    #[doc = "Sticky receiver fault."]
    pub fault: bool,
    #[doc = "Sticky commit horizon."]
    pub locked: bool,
    #[doc = "Pointers, synchronizers, rails and original word order restored."]
    pub restored: bool,
}

impl BridgeRun {
    #[doc = "Recover the original source order from reverse deliveries."]
    pub fn restored_words(&self) -> Result<Vec<u64>> {
        if self.locked {
            return Err(Error::Locked);
        }
        if !self.restored || self.fault {
            return Err(Error::Invariant("incomplete reversal"));
        }
        Ok(self.backward.iter().rev().copied().collect())
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Frame {
    t: u64,
    f: u64,
    parity: bool,
}

impl Frame {
    fn encode(word: u64, mask: u64) -> Self {
        Self {
            t: word,
            f: word ^ mask,
            parity: word.count_ones().is_multiple_of(2),
        }
    }

    fn check(
        mut self,
        spec: BridgeSpec,
        mut available: usize,
        inject: Option<BridgeFault>,
    ) -> bool {
        match inject {
            Some(BridgeFault::SpacerStuck | BridgeFault::CommitWithFault) => {
                self.t &= !1;
                self.f &= !1;
            }
            Some(BridgeFault::ShortFault) => {
                self.t |= 1;
                self.f |= 1;
            }
            Some(BridgeFault::ParityBitFlip) => self.parity = !self.parity,
            Some(BridgeFault::CreditOverflow) => available = spec.depth + 1,
            None => {}
        }
        available > spec.depth
            || self.t ^ self.f != spec.mask()
            || (self.t.count_ones() + u32::from(self.parity)).is_multiple_of(2)
    }
}

#[derive(Default)]
struct Receiver {
    lane: usize,
    partial: Frame,
    edge: usize,
}

impl Receiver {
    fn sample(&mut self, s: BridgeSpec, raw: Frame) -> Option<Frame> {
        match s.fabric {
            BridgeFabric::Wire | BridgeFabric::HybridBond => Some(raw),
            BridgeFabric::SerDes if self.lane < s.word_bits => {
                let bit = 1 << self.lane;
                self.partial.t |= raw.t & bit;
                self.partial.f |= raw.f & bit;
                self.lane += 1;
                None
            }
            BridgeFabric::SerDes => Some(Frame {
                parity: raw.parity,
                ..self.partial
            }),
            BridgeFabric::Wdm => {
                let mut wavelengths = 0u128;
                for i in 0..s.word_bits {
                    wavelengths |= (((raw.t >> i) & 1) as u128) << (2 * i + 1);
                    wavelengths |= (((raw.f >> i) & 1) as u128) << (2 * i);
                }
                let mut frame = Frame {
                    parity: raw.parity,
                    ..Frame::default()
                };
                for i in 0..s.word_bits {
                    frame.t |= ((wavelengths >> (2 * i + 1)) as u64 & 1) << i;
                    frame.f |= ((wavelengths >> (2 * i)) as u64 & 1) << i;
                }
                Some(frame)
            }
        }
    }
}

fn gray(n: usize) -> usize {
    n ^ (n >> 1)
}

#[derive(Default, PartialEq, Eq)]
struct Pointer {
    bin: usize,
    meta: usize,
    sync: usize,
}

impl Pointer {
    fn seen(&self) -> usize {
        let mut bin = 0;
        let mut code = self.sync;
        while code != 0 {
            bin ^= code;
            code >>= 1;
        }
        bin
    }

    fn clock(&mut self, remote: usize, step: bool, reverse: bool, mask: usize) -> Result<()> {
        self.sync = self.meta;
        self.meta = gray(remote);
        if step {
            let old = self.bin;
            self.bin = (if reverse {
                old.wrapping_sub(1)
            } else {
                old + 1
            }) & mask;
            if (gray(old) ^ gray(self.bin)).count_ones() != 1 {
                return Err(Error::Invariant("Gray transition"));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Machine {
    src: Pointer,
    dst: Pointer,
    src_time: u64,
    dst_time: u64,
    run: BridgeRun,
}

impl Machine {
    fn edges(&mut self, s: BridgeSpec, limit: usize) -> Result<(bool, bool)> {
        if self.run.cycles >= limit {
            return Err(Error::Cycles);
        }
        self.run.cycles += 1;
        let src = self.src_time <= self.dst_time;
        let dst = self.dst_time <= self.src_time;
        if src {
            self.src_time += u64::from(s.ratio.dst_ticks);
        }
        if dst {
            self.dst_time += u64::from(s.ratio.src_ticks);
        }
        Ok((src, dst))
    }

    fn transfer(
        &mut self,
        s: BridgeSpec,
        words: &[u64],
        cfg: Simulation<'_>,
        reverse: bool,
    ) -> Result<()> {
        if reverse && self.run.locked {
            return Err(Error::Locked);
        }
        let mask = 2 * s.depth - 1;
        let mut slots = vec![Frame::default(); s.depth];
        let mut sent = 0;
        let mut received = 0;
        let mut rx = Receiver::default();
        loop {
            let (src, dst) = self.edges(s, cfg.max_cycles)?;
            let (writer, reader, tx_edge, rx_edge, output) = if reverse {
                (
                    &mut self.dst,
                    &mut self.src,
                    dst,
                    src,
                    &mut self.run.backward,
                )
            } else {
                (
                    &mut self.src,
                    &mut self.dst,
                    src,
                    dst,
                    &mut self.run.forward,
                )
            };
            let (w, r) = (writer.bin, reader.bin);
            let distance = |a: usize, b: usize| {
                (if reverse {
                    b.wrapping_sub(a)
                } else {
                    a.wrapping_sub(b)
                }) & mask
            };
            let used = distance(w, writer.seen());
            let available = distance(reader.seen(), r);
            let count = sent - received;
            if distance(w, r) != count || available > count || count > used || used > s.depth {
                return Err(Error::Invariant("pointer coherence"));
            }
            let slot = |ptr: usize| ptr.wrapping_sub(usize::from(reverse)) & (s.depth - 1);
            let push = tx_edge && sent < words.len() && used < s.depth;
            let ready = cfg.ready.is_empty() || cfg.ready[rx.edge % cfg.ready.len()];
            rx.edge += usize::from(rx_edge);
            let mut retire = false;
            if rx_edge
                && available != 0
                && let Some(frame) = rx.sample(s, slots[slot(r)])
            {
                let inject = if ready { cfg.inject } else { None };
                let commit_req = !reverse
                    && ((cfg.commit && received + 1 == words.len())
                        || inject == Some(BridgeFault::CommitWithFault));
                self.run.commit_requested = commit_req;
                self.run.accepted = ready && !self.run.fault;
                self.run.bad = frame.check(s, available, inject);
                self.run.fault |= self.run.bad;
                self.run.locked |= commit_req && self.run.accepted && !self.run.bad;
                if self.run.accepted && !self.run.bad {
                    if frame.t != words[received] {
                        return Err(Error::Invariant("FIFO order"));
                    }
                    output.push(frame.t);
                    received += 1;
                    rx.lane = 0;
                    rx.partial = Frame::default();
                    retire = true;
                }
            }
            if tx_edge {
                if used == 0 {
                    slots.fill(Frame::default());
                }
                if push {
                    slots[slot(w)] = Frame::encode(words[sent], s.mask());
                    sent += 1;
                }
                writer.clock(r, push, reverse, mask)?;
            }
            if rx_edge {
                reader.clock(w, retire, reverse, mask)?;
            }
            self.run.max_occupancy = self.run.max_occupancy.max(sent - received);
            if self.run.fault {
                return Ok(());
            }
            if received == words.len() && tx_edge && used == 0 {
                if slots.iter().any(|f| *f != Frame::default())
                    || rx.lane != 0
                    || writer.meta != gray(r)
                    || reader.meta != gray(w)
                    || reader.seen() != w
                {
                    return Err(Error::Invariant("incomplete drain"));
                }
                return Ok(());
            }
        }
    }
}

#[doc = "Run one bounded dual-clock transaction sequence. On a fault no bad word retires.
Otherwise replay the retained deliveries in reverse, or check strict commit refusal."]
pub fn simulate_bridge(spec: &BridgeSpec, words: &[u64], cfg: Simulation<'_>) -> Result<BridgeRun> {
    spec.validate()?;
    if !(1..=MAX_SIM_CYCLES).contains(&cfg.max_cycles) {
        return Err(Error::Cycles);
    }
    if words.is_empty()
        || words.len() > MAX_SIM_CYCLES
        || cfg.ready.len() > MAX_SIM_CYCLES
        || words.iter().any(|&x| x > spec.mask())
    {
        return Err(Error::Stimulus);
    }
    let mut machine = Machine::default();
    machine.transfer(*spec, words, cfg, false)?;
    if machine.run.fault {
        return Ok(machine.run);
    }
    let replay: Vec<_> = machine.run.forward.iter().rev().copied().collect();
    match machine.transfer(*spec, &replay, cfg, true) {
        Err(Error::Locked) if cfg.commit && machine.run.backward.is_empty() => {
            return Ok(machine.run);
        }
        result => result?,
    }
    machine.run.restored = machine.src == Pointer::default()
        && machine.dst == Pointer::default()
        && machine
            .run
            .backward
            .iter()
            .rev()
            .copied()
            .eq(words.iter().copied());
    if !machine.run.restored || cfg.commit {
        return Err(Error::Invariant("horizon or restoration"));
    }
    Ok(machine.run)
}
