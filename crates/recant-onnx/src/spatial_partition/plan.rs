use super::{Edge, Graph};
use recant_mir::spatial::LinkKind;
use std::collections::BTreeSet;

/// Maximum number of compute stages in a partition.
pub const MAX_STAGES: usize = 256;
/// Maximum number of activation edges in a partition.
pub const MAX_EDGES: usize = 4_096;

/// Inclusive adjacent-link payload limits in logical bits per tensor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Policy {
    /// Largest direct wire transfer.
    pub wire_bits: u64,
    /// Largest transfer over a hybrid bond.
    pub bond_bits: u64,
    /// Largest serialized transfer before optical multiplexing.
    pub serial_bits: u64,
    /// Upper bound on the number of resident u32 words per stream.
    pub max_depth: usize,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            wire_bits: 64,
            bond_bits: 256,
            serial_bits: 768,
            max_depth: 32,
        }
    }
}

impl Policy {
    fn assign(self, edge: &Edge, src: usize, dst: usize) -> Link {
        let bits = edge.bits();
        let medium = if bits > self.serial_bits || dst - src > 2 {
            LinkKind::OpticalWdm
        } else if dst - src > 1 || bits > self.bond_bits {
            LinkKind::SerDes
        } else if bits > self.wire_bits {
            LinkKind::HybridBond
        } else {
            LinkKind::SyncWire
        };
        let mut capacity = edge.words;
        if capacity > self.max_depth {
            capacity = 1;
            while capacity <= self.max_depth / 2 && edge.words.is_multiple_of(capacity * 2) {
                capacity *= 2;
            }
        }
        Link {
            src,
            dst,
            medium,
            capacity,
        }
    }
}

/// One nonempty interval of the stable topological order.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Island {
    /// Original stage indices.
    pub stages: Vec<usize>,
    /// Aggregate compute load.
    pub ops: u64,
    /// Owned kernel state before adding FIFO transport.
    pub state_words: usize,
}

/// A bounded channel between two islands.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Link {
    /// Producer index.
    pub src: usize,
    /// Consumer index.
    pub dst: usize,
    /// Transport chosen from payload and hop count.
    pub medium: LinkKind,
    /// Physical FIFO depth, a divisor of the tensor length.
    pub capacity: usize,
}

/// Deterministic placement and the cut edges in graph order.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Plan {
    /// Islands in pipeline order.
    pub islands: Vec<Island>,
    /// Each edge index and its selected transport.
    pub links: Vec<(usize, Link)>,
    /// Total logical activation bits crossing island boundaries once.
    pub cut_bits: u64,
    /// Optimal peak compute load for the stable order.
    pub max_ops: u64,
}

impl Plan {
    /// Mean island work divided by the peak island work.
    pub fn balance(&self) -> f64 {
        let total = self.islands.iter().map(|i| i.ops).sum::<u64>();
        total as f64 / self.islands.len() as f64 / self.max_ops as f64
    }
}

impl Graph {
    fn order(&self) -> Result<Vec<usize>, String> {
        let n = self.stages.len();
        let mut neighbors = vec![Vec::new(); n];
        let mut degrees = vec![0; n];
        let mut total = 0u64;
        for e in &self.edges {
            if e.src >= n || e.dst >= n || e.words == 0 || !(1..=32).contains(&e.word_bits) {
                return Err("invalid activation tensor".into());
            }
            total = (e.words as u64)
                .checked_mul(e.word_bits.into())
                .and_then(|v| total.checked_add(v))
                .ok_or("activation bit count overflow")?;
            neighbors[e.src].push((e.dst, true));
            neighbors[e.dst].push((e.src, false));
            degrees[e.dst] += 1;
        }
        let mut seen = vec![false; n];
        let mut work = vec![0];
        while let Some(i) = work.pop() {
            if !std::mem::replace(&mut seen[i], true) {
                work.extend(neighbors[i].iter().map(|&(j, _)| j));
            }
        }
        if seen.contains(&false) {
            return Err("disconnected graph".into());
        }
        let mut ready: BTreeSet<_> = (0..n).filter(|&i| degrees[i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(i) = ready.pop_first() {
            order.push(i);
            for &(j, forward) in &neighbors[i] {
                if forward {
                    degrees[j] -= 1;
                    if degrees[j] == 0 {
                        ready.insert(j);
                    }
                }
            }
        }
        if order.len() != n {
            return Err("cyclic graph".into());
        }
        Ok(order)
    }

    /// Minimize peak load, then total cut bits, then the last split index
    /// recursively. Crossings of several boundaries cost only one link.
    pub fn partition(&self, k: usize, policy: Policy) -> Result<Plan, String> {
        let n = self.stages.len();
        if n > MAX_STAGES {
            return Err("graph exceeds stage limit".into());
        }
        if self.edges.len() > MAX_EDGES {
            return Err("graph exceeds edge limit".into());
        }
        if !(1..=n).contains(&k) {
            return Err("invalid island count".into());
        }
        if policy.max_depth == 0 || policy.max_depth > u32::MAX as usize {
            return Err("invalid FIFO depth".into());
        }
        if policy.wire_bits == 0
            || policy.wire_bits >= policy.bond_bits
            || policy.bond_bits >= policy.serial_bits
        {
            return Err("invalid bandwidth thresholds".into());
        }
        let order = self.order()?;
        let mut rank = vec![0; n];
        let mut loads = vec![0u64];
        let mut state = vec![0usize];
        for (i, &index) in order.iter().enumerate() {
            rank[index] = i;
            let s = &self.stages[index];
            if s.ops == 0 {
                return Err("empty compute stage".into());
            }
            loads.push(loads[i].checked_add(s.ops).ok_or("load overflow")?);
            state.push(
                state[i]
                    .checked_add(s.state_words)
                    .ok_or("state overflow")?,
            );
        }
        let mut incoming = vec![Vec::new(); n];
        for e in &self.edges {
            incoming[rank[e.dst]].push((rank[e.src], e.bits()));
        }
        let max_ops = minimax(&loads, k);
        let (cuts, cut_bits) = bandwidth(&loads, &incoming, k, max_ops);
        let mut owners = vec![0; n];
        let mut islands = Vec::new();
        for (id, pair) in cuts.windows(2).enumerate() {
            let (start, end) = (pair[0], pair[1]);
            let stages = order[start..end].to_vec();
            for &i in &stages {
                owners[i] = id;
            }
            islands.push(Island {
                stages,
                ops: loads[end] - loads[start],
                state_words: state[end] - state[start],
            });
        }
        let links = self
            .edges
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                let (src, dst) = (owners[e.src], owners[e.dst]);
                (src != dst).then(|| (i, policy.assign(e, src, dst)))
            })
            .collect();
        Ok(Plan {
            islands,
            links,
            cut_bits,
            max_ops,
        })
    }
}

fn minimax(loads: &[u64], k: usize) -> u64 {
    let n = loads.len() - 1;
    let mut prev = loads.to_vec();
    for count in 2..=k {
        for end in (count..=n - k + count).rev() {
            prev[end] = (count - 1..end)
                .map(|s| prev[s].max(loads[end] - loads[s]))
                .min()
                .unwrap();
        }
    }
    prev[n]
}

/// A higher-load prefix can still win on bandwidth when the final island
/// dominates. Re-optimize all feasible prefixes under the global optimum.
fn bandwidth(
    loads: &[u64],
    incoming: &[Vec<(usize, u64)>],
    k: usize,
    cap: u64,
) -> (Vec<usize>, u64) {
    let n = incoming.len();
    if k == 1 {
        return (vec![0, n], 0);
    }
    let received: Vec<u64> = incoming
        .iter()
        .map(|edges| edges.iter().map(|&(_, bits)| bits).sum())
        .collect();
    if k == n {
        return ((0..=n).collect(), received.iter().sum());
    }
    let mut prev = vec![None; n + 1];
    prev[0] = Some(0);
    let mut splits = vec![vec![0; n - k + 1]; k];
    for count in 1..=k {
        let mut by_source = vec![0; n];
        let mut next = vec![None; n + 1];
        for end in 1..=n - k + count {
            for &(src, bits) in &incoming[end - 1] {
                by_source[src] += bits;
            }
            let mut crossing = 0;
            for s in (count - 1..end).rev() {
                crossing -= by_source[s];
                crossing += received[s];
                if loads[end] - loads[s] > cap {
                    break;
                }
                if let Some(bits) = prev[s] {
                    let cost = bits + crossing;
                    if next[end].is_none_or(|old| cost <= old) {
                        next[end] = Some(cost);
                        splits[count - 1][end - count] = s;
                    }
                }
            }
        }
        prev = next;
    }
    let mut cuts = vec![n];
    let mut end = n;
    for count in (1..=k).rev() {
        end = splits[count - 1][end - count];
        cuts.push(end);
    }
    cuts.reverse();
    (cuts, prev[n].unwrap())
}
