use super::{FloorplanSpec, FloorplanWeights, IslandBox, MAX_ITERATIONS, Net};
use crate::spatial_links::SpatialLinkType::{self, HybridBond, OpticalWdm, SerDes, SyncWire};
use std::collections::BTreeMap;

fn design(columns: u32, rows: u32, powers: &[u32]) -> FloorplanSpec {
    let islands = powers
        .iter()
        .enumerate()
        .map(|(i, &power)| IslandBox {
            id: format!("island_{i}"),
            width_um: 100.,
            height_um: 100.,
            power_mw: f64::from(power),
            fixed_tier: None,
        })
        .collect();
    FloorplanSpec {
        die_width_um: f64::from(columns) * 100.,
        die_height_um: f64::from(rows) * 100.,
        tiers: 1,
        tiles_per_axis: 8,
        track_capacity: 32,
        islands,
        nets: Vec::new(),
        weights: FloorplanWeights::default(),
        iterations: MAX_ITERATIONS,
        seed: 2028,
    }
}

fn connect(spec: &mut FloorplanSpec, a: usize, b: usize, link: SpatialLinkType, bus_width: u16) {
    spec.nets.push(Net {
        id: format!("n{a}_{b}"),
        src: spec.islands[a].id.clone(),
        dst: spec.islands[b].id.clone(),
        link,
        weight: 1.,
        bus_width,
    });
}

fn linear() -> FloorplanSpec {
    let mut s = design(4, 1, &[20; 4]);
    for i in 0..3 {
        connect(&mut s, i, i + 1, SyncWire, 32);
    }
    s
}

fn diamond() -> FloorplanSpec {
    let mut s = design(3, 2, &[160, 150, 12, 15, 30, 10]);
    for (a, b) in [(0, 3), (0, 5), (3, 1), (5, 2), (1, 4), (2, 4)] {
        connect(&mut s, a, b, SyncWire, 32);
    }
    s
}

fn mesh() -> FloorplanSpec {
    let mut s = design(3, 3, &[180, 170, 160, 10, 12, 20, 12, 18, 10]);
    let nodes = [0, 4, 1, 5, 3, 6, 2, 7, 8];
    for i in 0..9 {
        if i % 3 < 2 {
            connect(&mut s, nodes[i], nodes[i + 1], SyncWire, 32);
        }
        if i < 6 {
            connect(&mut s, nodes[i], nodes[i + 3], SyncWire, 32);
        }
    }
    s
}

fn hybrid() -> FloorplanSpec {
    let mut s = design(2, 2, &[160, 20, 10, 12, 150, 15, 12, 10]);
    s.tiers = 2;
    s.islands[0].fixed_tier = Some(0);
    s.islands[4].fixed_tier = Some(1);
    for i in 0..4 {
        connect(&mut s, i, 7 - i, HybridBond, 64);
    }
    for (a, b) in [(0, 2), (2, 1), (1, 3), (7, 5), (5, 6), (6, 4)] {
        connect(&mut s, a, b, SyncWire, 16);
    }
    s
}

fn hotspot() -> FloorplanSpec {
    let mut s = design(4, 3, &[220, 210, 200, 190, 10, 10, 10, 10]);
    for i in 0..4 {
        connect(&mut s, i, 7 - i, SyncWire, 32);
    }
    for i in 4..8 {
        let fabric = if i % 2 == 0 { SerDes } else { OpticalWdm };
        connect(&mut s, i, 4 + (i + 1) % 4, fabric, 4);
    }
    s
}

#[doc = "A chain, split/join diamond, nearest-neighbour mesh, bonded pipelines and four hot compute/memory pairs."]
pub fn canonical_suite() -> BTreeMap<String, FloorplanSpec> {
    BTreeMap::from([
        ("linear_4".into(), linear()),
        ("diamond_6".into(), diamond()),
        ("mesh_3x3".into(), mesh()),
        ("hybrid_3d_8".into(), hybrid()),
        ("hotspot_cluster_8".into(), hotspot()),
    ])
}
