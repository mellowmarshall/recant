#![doc = "Parse emitted component text independently and solve the resulting RC trees."]

use std::collections::{BTreeMap, BTreeSet};

use super::benchmarks::{adder, fft8_q15, hetero_pipeline};
use super::*;

#[derive(Default)]
struct Circuit<'a> {
    pins: Vec<&'a str>,
    elements: BTreeSet<String>,
    children: BTreeMap<&'a str, Vec<(&'a str, f64)>>,
    caps: BTreeMap<&'a str, Vec<f64>>,
    nodes: BTreeSet<&'a str>,
}

impl<'a> Circuit<'a> {
    fn add(&mut self, fields: &[&'a str]) {
        let [id, a, b, value] = *fields else {
            panic!("invalid element {fields:?}")
        };
        assert!(self.elements.insert(id.to_ascii_lowercase()));
        assert_ne!(a, b);
        assert_ne!(a, "vss");
        self.nodes.insert(a);
        let v: f64 = value.parse().unwrap();
        assert!(v.is_finite() && v > 0.);
        match &id[..1] {
            "R" => {
                assert_ne!(b, "vss");
                self.nodes.insert(b);
                self.children.entry(a).or_default().push((b, v));
            }
            "C" => {
                assert_eq!(b, "vss");
                self.caps.entry(a).or_default().push(v);
            }
            _ => panic!("unexpected component {id}"),
        }
    }

    /// Return total capacitance, latest arrival and leaf count. Each
    /// subtree is reached from exactly one input through resistors alone.
    fn walk(&self, node: &'a str, seen: &mut BTreeSet<&'a str>) -> (f64, f64, usize) {
        assert!(
            seen.insert(node),
            "cycle, short or multiple drivers at {node}"
        );
        let mut c = self.caps.get(node).map_or(0., |values| values.iter().sum());
        let mut latest = 0_f64;
        let mut leaves = 0;
        if let Some(edges) = self.children.get(node) {
            for &(child, r) in edges {
                let (downstream, tau, count) = self.walk(child, seen);
                c += downstream;
                latest = latest.max(tau + r * downstream);
                leaves += count;
            }
        } else {
            assert!(c > 0., "unloaded terminal {node}");
            leaves = 1;
        }
        (c, latest, leaves)
    }

    fn verify(&self, clock: &ClockIsland, schedule: Schedule) {
        assert_eq!(self.pins.len(), clock.phases.len());
        let mut seen = BTreeSet::new();
        let mut resistors = 0;
        let mut capacitors = 0;
        for (i, &pin) in self.pins.iter().enumerate() {
            let phase = &clock.phases[i];
            let metrics = clock.extraction(schedule).phases[i];
            assert_eq!(pin, phase.name);
            assert!(self.children.contains_key(pin), "floating input {pin}");
            let (c, delay, count) = self.walk(pin, &mut seen);
            assert_eq!(count, phase.taps.len());
            assert!((c * 1e15 - metrics.effective_ff).abs() < 1e-9);
            assert!((delay * 1e12 - metrics.elmore_ps).abs() < 1e-9);
            resistors += phase.segments.len();
            capacitors += count + 2 * phase.segments.iter().filter(|e| e.half_c_ff > 0.).count();
        }
        assert_eq!(self.nodes, seen, "component disconnected from every pin");
        assert_eq!(
            self.children.values().map(Vec::len).sum::<usize>(),
            resistors
        );
        assert_eq!(self.caps.values().map(Vec::len).sum::<usize>(), capacitors);
    }
}

fn parse(deck: &str, die: &FullDie, schedule: Schedule) {
    assert!(deck.starts_with("* [I] UNCALIBRATED"));
    assert!(
        deck.lines()
            .next()
            .unwrap()
            .contains("sheet resistance and fringe capacitance")
    );
    assert!(deck.contains(&format!("* {schedule:?} ")));
    let mut open = None;
    let mut names = BTreeSet::new();
    let mut count = 0;
    for line in deck.lines() {
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        let fields: Vec<_> = line.split_whitespace().collect();
        match fields.as_slice() {
            [".subckt", name, pins @ .., "vss"] => {
                assert!(open.is_none());
                assert!(names.insert(name.to_ascii_lowercase()));
                assert_eq!(*name, format!("die_{schedule:?}_i{count}"));
                open = Some((
                    name.to_string(),
                    Circuit {
                        pins: pins.to_vec(),
                        ..Default::default()
                    },
                ));
            }
            [".ends", name] => {
                let (start, c) = open.take().expect("orphan terminator");
                assert_eq!(start, *name);
                c.verify(&die.clocks()[count], schedule);
                count += 1;
            }
            _ => open.as_mut().expect("outside subcircuit").1.add(&fields),
        }
    }
    assert!(open.is_none(), "unclosed subcircuit");
    assert_eq!(count, die.clocks().len());
}

#[test]
fn parse_decks_and_recompute_elmore() {
    let mut varied = adder();
    varied.design.islands[0].clock_grid = (1, 1);
    varied.design.islands[1].clock_grid = (4, 2);
    for spec in [adder(), fft8_q15(), hetero_pipeline(), varied] {
        let die = assemble_full_die(&spec).unwrap();
        for schedule in Schedule::BOTH {
            let deck = die.spice(schedule);
            assert_eq!(deck, die.spice(schedule));
            parse(&deck, &die, schedule);
        }
        assert_ne!(
            die.spice(Schedule::Unbalanced),
            die.spice(Schedule::PhaseBalanced)
        );
    }
}
