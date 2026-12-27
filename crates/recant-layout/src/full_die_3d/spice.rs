#![doc = "Combined post-layout library and independent RC forest verification."]

use std::collections::{BTreeMap, BTreeSet};

use super::{FullDie3d, PROVENANCE, Schedule};
use crate::full_die::{ClockIsland, PhaseExtraction, PhaseNetwork};
use crate::spatial_links::spice::{OpenCircuit, parse_deck, sanitize_comment, subckt_suffix};
use crate::spatial_links::{RoutedSpatialLink, SpatialLinkType};

/// Electrical totals for one parsed island or link. Includes all phases or
/// both differential legs. Delay is the latest arrival at any terminal.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedSubckt {
    /// Globally scoped library identifier.
    pub name: String,
    /// Sum of all series resistances in Ω.
    pub r_ohm: f64,
    /// Sum of all shunt and load capacitances in fF.
    pub c_ff: f64,
    /// Worst Elmore delay in ps.
    pub elmore_ps: f64,
}

impl FullDie3d {
    fn circuit_name(&self, schedule: Schedule, scope: &str, index: usize, local: &str) -> String {
        let hash = subckt_suffix(self.name(), local);
        format!("fd_{schedule:?}_{scope}_{index}_{hash:016x}")
    }

    /// One includable library per stack and schedule, with explicit VSS pins.
    pub fn spice(&self, schedule: Schedule) -> String {
        let mut out = format!(
            "* {PROVENANCE} two-tier {schedule:?} RC signoff · {}\n",
            sanitize_comment(self.name())
        );
        for (t, plane) in self.tiers.iter().enumerate() {
            out.push_str(&plane.clock_spice(schedule, |i| {
                let name = &plane.floorplan().islands[i].spec.name;
                self.circuit_name(schedule, &format!("t{t}"), i, name)
            }));
        }
        out.push_str(
            &self
                .spatial
                .link_spice(|i, name| self.circuit_name(schedule, "link", i, name)),
        );
        out
    }
}

#[derive(Default)]
struct Network {
    edges: BTreeMap<String, Vec<(String, f64)>>,
    caps: BTreeMap<String, Vec<f64>>,
}

impl Network {
    fn segment(&mut self, a: String, b: String, r: f64, half_c_ff: f64) {
        if half_c_ff > 0.0 {
            self.load(a.clone(), half_c_ff);
            self.load(b.clone(), half_c_ff);
        }
        self.edges.entry(a).or_default().push((b, r));
    }

    fn load(&mut self, node: String, cap_ff: f64) {
        self.caps.entry(node).or_default().push(cap_ff * 1e-15);
    }

    fn phase(&mut self, phase: &PhaseNetwork, metrics: &PhaseExtraction) {
        let node = |id| {
            if id == 0 {
                phase.name.clone()
            } else {
                format!("{}_n{id}", phase.name)
            }
        };
        for e in &phase.segments {
            self.segment(node(e.from), node(e.to), e.r_ohm, e.half_c_ff);
        }
        for &tap in &phase.taps {
            self.load(node(tap), metrics.tap_ff);
        }
    }

    fn ladder(&mut self, link: &RoutedSpatialLink, prefix: &str, input: &str, output: &str) {
        let p = &link.parasitics;
        let node = |id| match id {
            0 => input.to_owned(),
            last if last == p.pi_segments.len() => output.to_owned(),
            n => format!("{prefix}_n{n}"),
        };
        for e in &p.pi_segments {
            self.segment(node(e.from), node(e.to), e.r_ohm, e.half_c_ff);
        }
        self.load(output.into(), p.load_cap_ff);
    }

    /// Compare every endpoint and primitive value, ignoring line order.
    /// This also bounds tree depth before the independent Elmore walk.
    fn verify(mut self, c: &mut OpenCircuit) -> Result<(), String> {
        for edges in self.edges.values_mut().chain(c.edges.values_mut()) {
            edges.sort_by(|a, b| a.0.cmp(&b.0));
        }
        for caps in self.caps.values_mut().chain(c.caps.values_mut()) {
            caps.sort_by(f64::total_cmp);
        }
        if self.edges != c.edges || self.caps != c.caps {
            return Err(format!("incorrect RC value or connection in {}", c.name));
        }
        Ok(())
    }
}

#[derive(Default)]
struct Totals {
    ohm: f64,
    farad: f64,
    seconds: f64,
}

fn walk<'a>(
    c: &'a OpenCircuit,
    node: &'a str,
    seen: &mut BTreeSet<&'a str>,
) -> Result<Totals, String> {
    if !seen.insert(node) {
        return Err(format!("short or cycle at {node}"));
    }
    let mut sum = Totals::default();
    if let Some(shunts) = c.caps.get(node) {
        sum.farad = shunts.iter().sum();
    }
    if let Some(edges) = c.edges.get(node) {
        for (child, r) in edges {
            let branch = walk(c, child, seen)?;
            sum.ohm += r + branch.ohm;
            sum.farad += branch.farad;
            sum.seconds = sum.seconds.max(branch.seconds + r * branch.farad);
        }
    } else if sum.farad <= 0. {
        return Err(format!("unloaded terminal {node}"));
    }
    Ok(sum)
}

enum Source<'a> {
    Clock(&'a ClockIsland),
    Link(&'a RoutedSpatialLink),
}

impl Source<'_> {
    fn verify(&self, mut c: OpenCircuit, schedule: Schedule) -> Result<ParsedSubckt, String> {
        let mut network = Network::default();
        let mut roots = Vec::new();
        match self {
            Self::Clock(clock) => {
                for (phase, m) in clock.phases.iter().zip(&clock.extraction(schedule).phases) {
                    network.phase(phase, m);
                    roots.push((phase.name.as_str(), m.r_ohm, m.effective_ff, m.elmore_ps));
                }
                if c.pins
                    .iter()
                    .map(String::as_str)
                    .ne(roots.iter().map(|r| r.0))
                {
                    return Err("incorrect clock inputs".into());
                }
            }
            Self::Link(link) => {
                let p = &link.parasitics;
                let mut leg = |prefix, input, output| {
                    network.ladder(link, prefix, input, output);
                    roots.push((input, p.r_total_ohm, p.c_total_ff, p.elmore_ps));
                };
                if link.spec.kind == SpatialLinkType::SerDes {
                    if c.pins != ["in_p", "in_n", "out_p", "out_n"] {
                        return Err("incorrect differential pins".into());
                    }
                    leg("p", "in_p", "out_p");
                    leg("n", "in_n", "out_n");
                } else {
                    if c.pins != ["in", "out"] {
                        return Err("incorrect channel pins".into());
                    }
                    leg("s", "in", "out");
                }
            }
        }
        network.verify(&mut c)?;
        let mut parsed = ParsedSubckt {
            name: c.name.clone(),
            r_ohm: 0.,
            c_ff: 0.,
            elmore_ps: 0.,
        };
        let mut seen = BTreeSet::new();
        for (pin, r, cap, delay) in roots {
            let sum = walk(&c, pin, &mut seen)?;
            let ff = sum.farad * 1e15;
            let ps = sum.seconds * 1e12;
            for (actual, expected) in [(sum.ohm, r), (ff, cap), (ps, delay)] {
                if !actual.is_finite() || (actual - expected).abs() > 1e-12 * expected {
                    return Err(format!("RC or Elmore mismatch in {} at {pin}", c.name));
                }
            }
            parsed.r_ohm += sum.ohm;
            parsed.c_ff += ff;
            parsed.elmore_ps = parsed.elmore_ps.max(ps);
        }
        if seen.len() != c.nodes.len() {
            return Err(format!("disconnected nodes in {}", c.name));
        }
        Ok(parsed)
    }
}

/// Parse and match every circuit by identity. Check exact device values and
/// connectivity, then recompute R, C and the latest arrival per input from
/// the parsed graph. Allow only summation roundoff in aggregate metrics.
pub fn validate_spice_deck(
    die: &FullDie3d,
    schedule: Schedule,
    deck: &str,
) -> Result<Vec<ParsedSubckt>, String> {
    let mut expected = BTreeMap::new();
    for (t, tier) in die.tiers.iter().enumerate() {
        for (i, clock) in tier.clocks().iter().enumerate() {
            let island = &tier.floorplan().islands[i].spec.name;
            let key = die.circuit_name(schedule, &format!("t{t}"), i, island);
            expected.insert(key, Source::Clock(clock));
        }
    }
    for (i, link) in die.spatial.links().iter().enumerate() {
        let key = die.circuit_name(schedule, "link", i, &link.spec.name);
        expected.insert(key, Source::Link(link));
    }
    parse_deck(deck, expected.len(), |c| {
        expected
            .remove(&c.name)
            .ok_or_else(|| format!("unexpected circuit {}", c.name))?
            .verify(c, schedule)
    })
}
