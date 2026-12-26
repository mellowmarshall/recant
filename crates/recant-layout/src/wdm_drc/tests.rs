//! Target each physical rule independently of the searcher's chosen tracks.

use super::*;
use crate::island_floorplan::benchmarks::{Benchmark, mesh8, producer_consumer};
use crate::island_floorplan::place_islands;
use crate::wdm_router::route_wdm;

fn routed(b: Benchmark) -> (Floorplan, WdmRouting) {
    let die = place_islands(&b.islands, b.columns, Default::default()).unwrap();
    let bus = route_wdm(&die, &b.links).unwrap();
    (die, bus)
}

fn fails(die: &Floorplan, bus: &WdmRouting, rule: &str) {
    let error = check_wdm_drc(die, bus).unwrap_err();
    assert!(error.contains(rule), "expected {rule}, got {error}");
}

#[test]
fn island_overlap_guard_and_channel() {
    let (mut die, bus) = routed(producer_consumer());
    for x in [390, 420, 559] {
        die.islands[1].core = Rect::new(x, 160, x + 240, 360);
        fails(&die, &bus, "island overlap or channel");
    }
    die.islands[1].core = Rect::new(560, 160, 800, 360);
    die.width_um = 819;
    fails(&die, &bus, "guard outside");
}

#[test]
fn rejects_intrusions_and_wrong_attachments() {
    let (die, mut bus) = routed(mesh8());
    bus.links[10].points = vec![
        (340, 360),
        (340, 460),
        (760, 460),
        (760, 260),
        (920, 260),
        (920, 420),
        (1420, 420),
        (1420, 520),
    ];
    fails(&die, &bus, "intrusion into m1");
    let (die, mut bus) = routed(producer_consumer());
    bus.links[0].points[0].0 += 1;
    fails(&die, &bus, "wrong endpoint");
    bus.links[0].points = vec![
        (400, 220),
        (380, 220),
        (380, 180),
        (500, 180),
        (500, 220),
        (560, 220),
    ];
    fails(&die, &bus, "coupler direction");
    bus.links[0].points = vec![
        (400, 220),
        (420, 220),
        (420, 180),
        (500, 180),
        (500, 220),
        (560, 220),
    ];
    fails(&die, &bus, "intrusion into producer");
}

#[test]
fn bend_radius_and_manhattan_geometry() {
    let (die, mut bus) = routed(producer_consumer());
    for (bad, rule) in [
        ((440, 239), "two bend radii"),
        ((440, 220), "zero-length"),
        ((441, 240), "non-Manhattan"),
        ((440, -1), "outside die"),
    ] {
        bus.links[0].points = vec![
            (400, 220),
            (440, 220),
            bad,
            (500, bad.1),
            (500, 220),
            (560, 220),
        ];
        fails(&die, &bus, rule);
    }
    bus.links[0].points = vec![
        (400, 220),
        (440, 220),
        (440, 240),
        (500, 240),
        (500, 220),
        (560, 220),
    ];
    bus.links[0].metrics = OpticalMetrics::extract(&die.rules, 200, 4, 0).unwrap();
    check_wdm_drc(&die, &bus).unwrap();
}

#[test]
fn overlap_spacing_and_bend_contact() {
    let run = |link, x, y| Segment {
        link,
        index: 0,
        bounds: Rect::new(x, y, x + 100, y),
    };
    assert!(
        intersection(run(0, 100, 10), run(1, 150, 10), 5)
            .unwrap_err()
            .contains("collinear overlap")
    );
    assert_eq!(intersection(run(0, 100, 10), run(1, 150, 15), 5), Ok(None));
    let (die, mut bus) = routed(producer_consumer());
    for (y, rule) in [
        (224, "parallel waveguide spacing"),
        (220, "crossing on bend"),
        (210, "crossing clearance"),
    ] {
        bus.links[1].points = vec![
            (560, 300),
            (520, 300),
            (520, y),
            (440, y),
            (440, 300),
            (400, 300),
        ];
        fails(&die, &bus, rule);
    }
}

#[test]
fn crossing_clearance_and_counts() {
    let (mut die, mut bus) = routed(producer_consumer());
    die.rules.min_bend_radius_um = 5;
    bus.links[1].points = vec![
        (560, 300),
        (495, 300),
        (495, 180),
        (480, 180),
        (480, 300),
        (400, 300),
    ];
    bus.links[0].metrics = OpticalMetrics::extract(&die.rules, 160, 0, 2).unwrap();
    bus.links[1].metrics = OpticalMetrics::extract(&die.rules, 400, 4, 2).unwrap();
    bus.crossings = vec![(480, 220), (495, 220)];
    check_wdm_drc(&die, &bus).unwrap();
    die.rules.min_crossing_clearance_um = 16;
    fails(&die, &bus, "crossing clearance");
    die.rules.min_crossing_clearance_um = 15;
    bus.links[0].metrics.crossings -= 1;
    fails(&die, &bus, "incorrect crossing count");
    bus.crossings[0].0 += 1;
    fails(&die, &bus, "crossing locations");
    bus.crossings.clear();
    fails(&die, &bus, "crossing locations");
}
