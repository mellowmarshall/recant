//! Reproducible multi-island floorplans with dedicated WDM pads.

use super::{Edge, IslandSpec, PortKind, PortSpec};
use crate::wdm_router::{Endpoint, WdmLink};
use Edge::{East, North, South, West};

/// Placement and connectivity inputs for a canonical benchmark.
#[derive(Clone, Debug)]
pub struct Benchmark {
    /// Die identifier.
    pub name: &'static str,
    /// Core declarations, in placement order.
    pub islands: Vec<IslandSpec>,
    /// Maximum islands per row.
    pub columns: usize,
    /// Directed optical connections.
    pub links: Vec<WdmLink>,
}

type Pad = (usize, Edge, i64);

impl Benchmark {
    pub(crate) fn new(name: &'static str, columns: usize, names: &[&str]) -> Self {
        let islands = names
            .iter()
            .enumerate()
            .map(|(i, name)| IslandSpec {
                name: name.to_string(),
                width_um: 240,
                height_um: 200,
                phase_count: if i % 2 == 0 { 4 } else { 8 },
                clock_grid: (2, 2),
                guard_ring_um: 20,
                ports: Vec::new(),
            })
            .collect();
        Self {
            name,
            islands,
            columns,
            links: Vec::new(),
        }
    }

    pub(crate) fn connect(&mut self, name: &str, tx: Pad, rx: Pad) {
        let mut pad = |(i, edge, offset_um): Pad, kind| {
            let site = &mut self.islands[i];
            let port = format!("{name}_{kind:?}");
            site.ports.push(PortSpec {
                name: port.clone(),
                kind,
                edge,
                offset_um,
            });
            Endpoint {
                island: site.name.clone(),
                port,
            }
        };
        self.links.push(WdmLink {
            name: name.into(),
            tx: pad(tx, PortKind::Tx),
            rx: pad(rx, PortKind::Rx),
        });
    }
}

/// Two straight guides, one in each direction.
pub fn producer_consumer() -> Benchmark {
    let mut b = Benchmark::new("producer_consumer", 2, &["producer", "consumer"]);
    b.connect("data", (0, East, 60), (1, West, 60));
    b.connect("credit", (1, West, 140), (0, East, 140));
    b
}

/// Two lanes per FFT stage boundary, with feedback from the final stage.
/// The upper row runs west, avoiding a diagonal return across the pipeline.
pub fn fft8_q15() -> Benchmark {
    let mut b = Benchmark::new("fft8_q15", 2, &["input", "radix_2", "output", "radix_4"]);
    for (lane, offset) in [60, 140].into_iter().enumerate() {
        b.connect(
            &format!("input_{lane}"),
            (0, East, offset),
            (1, West, offset),
        );
        b.connect(
            &format!("butterfly_{lane}"),
            (1, North, offset),
            (3, South, offset + 40),
        );
        b.connect(
            &format!("result_{lane}"),
            (3, West, offset),
            (2, East, offset),
        );
    }
    b.connect("feedback", (2, South, 160), (0, North, 80));
    b
}

/// A 2 × 4 nearest-neighbour mesh with two long diagonal express buses.
pub fn mesh8() -> Benchmark {
    let mut b = Benchmark::new(
        "mesh8",
        4,
        &["m0", "m1", "m2", "m3", "m4", "m5", "m6", "m7"],
    );
    for i in [0, 1, 2, 4, 5, 6] {
        b.connect(&format!("east_{i}"), (i, East, 100), (i + 1, West, 100));
    }
    for i in 0..4 {
        b.connect(&format!("north_{i}"), (i, North, 120), (i + 4, South, 120));
    }
    b.connect("express_ne", (0, North, 180), (7, South, 60));
    b.connect("express_se", (4, South, 60), (3, North, 180));
    b
}
