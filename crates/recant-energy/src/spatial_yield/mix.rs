use super::fabric::{ComputeCost, Fabric, LinkCost};

/// Traversal cost for a complete assignment of fabrics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// Common active compute cost.
    pub compute: ComputeCost,
    /// Link energy including endpoint charges and heaters.
    pub link_pj: f64,
    /// Link service delay including endpoint charges.
    pub link_ps: f64,
}

impl Point {
    /// Total batch energy.
    pub fn energy_pj(self) -> f64 {
        self.compute.energy_pj() + self.link_pj
    }

    /// Fraction of energy spent on interconnect.
    pub fn link_share(self) -> f64 {
        self.link_pj / self.energy_pj()
    }

    /// Batch energy-delay product in joule-seconds.
    pub fn edp_js(self) -> f64 {
        self.energy_pj() * 1e-12 * ((self.compute.delay_ps + self.link_ps) * 1e-12)
    }
}

/// Cost and channel choices at a single physical corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Evaluation {
    /// Homogeneous assignments in [Fabric::ALL] order.
    pub uniform: [Point; 4],
    /// Minimum energy, with delay as secondary criterion.
    pub energy_optimal: Point,
    /// Minimum energy-delay product.
    pub edp_optimal: Point,
    /// Energy-optimal assignment in channel order.
    pub energy_mix: Vec<Fabric>,
    /// EDP-optimal assignment in channel order.
    pub edp_mix: Vec<Fabric>,
}

struct Switch {
    slope: f64,
    channel: usize,
    next: usize,
    saved_ps: f64,
}

/// Sweep the lower envelope of E + slope * D for each link. At most
/// three switches per channel, since each switch strictly reduces delay.
fn envelope(channel: usize, costs: &[LinkCost; 4], events: &mut Vec<Switch>) -> usize {
    let first = (0..4)
        .min_by(|&i, &j| {
            costs[i]
                .energy_pj()
                .total_cmp(&costs[j].energy_pj())
                .then_with(|| costs[i].delay_ps().total_cmp(&costs[j].delay_ps()))
        })
        .unwrap();
    let mut current = costs[first];
    let mut prev_slope = 0.0;
    loop {
        let switch = costs
            .iter()
            .enumerate()
            .filter_map(|(next, c)| {
                let saved = current.delay_ps() - c.delay_ps();
                (saved > 0.0).then(|| Switch {
                    slope: (c.energy_pj() - current.energy_pj()) / saved,
                    channel,
                    next,
                    saved_ps: saved,
                })
            })
            .min_by(|a, b| {
                a.slope.total_cmp(&b.slope).then_with(|| {
                    costs[a.next]
                        .delay_ps()
                        .total_cmp(&costs[b.next].delay_ps())
                })
            });
        let Some(mut event) = switch else {
            return first;
        };
        event.slope = event.slope.max(prev_slope);
        prev_slope = event.slope;
        current = costs[event.next];
        events.push(event);
    }
}

/// At a positive product minimum (E*, D*), any point with lower
/// E + (E*/D*)D would have lower product by AM-GM. So one supporting
/// slope suffices for all links. Sweep their combined switches in
/// O(channels log channels) time. Accumulate energy forward from the
/// cheapest assignment and delay backward from the fastest so both
/// passes add nonnegative increments. Replay in channel order.
pub(super) fn optimize(
    compute: ComputeCost,
    links: &[[LinkCost; 4]],
) -> Result<Evaluation, String> {
    let price = |choices: &[usize]| {
        let mut point = Point {
            compute,
            link_pj: 0.0,
            link_ps: 0.0,
        };
        for (row, &index) in links.iter().zip(choices) {
            point.link_pj += row[index].energy_pj();
            point.link_ps += row[index].delay_ps();
        }
        point
    };
    let mut choices = vec![0; links.len()];
    let uniform = std::array::from_fn(|i| {
        choices.fill(i);
        price(&choices)
    });
    let mut events = Vec::new();
    for (i, row) in links.iter().enumerate() {
        choices[i] = envelope(i, row, &mut events);
    }
    events.sort_by(|a, b| a.slope.total_cmp(&b.slope));
    let fabrics = |choices: &[usize]| choices.iter().map(|&i| Fabric::ALL[i]).collect();
    let energy_optimal = price(&choices);
    let initial = choices.clone();
    let mut energies = Vec::with_capacity(events.len());
    let mut energy = energy_optimal.link_pj;
    for event in &events {
        let k = event.channel;
        let prev = links[k][choices[k]];
        let next = links[k][event.next];
        energies.push(energy);
        energy += next.energy_pj() - prev.energy_pj();
        choices[k] = event.next;
    }
    let mut point = price(&choices);
    let mut best = point.edp_js();
    let mut count = events.len();
    for (i, event) in events.iter().enumerate().rev() {
        point.link_pj = energies[i];
        point.link_ps += event.saved_ps;
        if point.edp_js() <= best {
            best = point.edp_js();
            count = i;
        }
    }
    choices.copy_from_slice(&initial);
    for event in &events[..count] {
        choices[event.channel] = event.next;
    }
    let mut edp_optimal = price(&choices);
    if energy_optimal.edp_js() < edp_optimal.edp_js() {
        choices.copy_from_slice(&initial);
        edp_optimal = energy_optimal;
    }
    for (i, &p) in uniform.iter().enumerate() {
        if p.edp_js() < edp_optimal.edp_js() {
            choices.fill(i);
            edp_optimal = p;
        }
    }
    for p in uniform.into_iter().chain([energy_optimal, edp_optimal]) {
        if !(p.energy_pj() > 0.0
            && p.energy_pj().is_finite()
            && p.edp_js() > 0.0
            && p.edp_js().is_finite())
        {
            return Err("nonpositive or non-finite energy or EDP".into());
        }
    }
    Ok(Evaluation {
        uniform,
        energy_optimal,
        edp_optimal,
        energy_mix: fabrics(&initial),
        edp_mix: fabrics(&choices),
    })
}
