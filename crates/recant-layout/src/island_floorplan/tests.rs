//! Placement, routing, loss and independent mutation tests.

use super::benchmarks::{Benchmark, fft8_q15, mesh8, producer_consumer};
use super::*;
use crate::wdm_drc::{check_placement, check_wdm_drc};
use crate::wdm_router::{WdmRouting, route_wdm};

fn placed(b: &Benchmark) -> Floorplan {
    place_islands(&b.islands, b.columns, PhotonicDesignRules::default()).unwrap()
}

fn run(b: &Benchmark) -> (Floorplan, WdmRouting) {
    let die = placed(b);
    let bus = route_wdm(&die, &b.links).unwrap();
    check_wdm_drc(&die, &bus).unwrap();
    (die, bus)
}

#[test]
fn placement_and_clock_binding() {
    let mut b = fft8_q15();
    b.islands[0].height_um = 213;
    b.islands[1].width_um = 251;
    b.islands[2].clock_grid = (4, 2);
    let die = placed(&b);
    assert_eq!(die, placed(&b));
    assert_eq!((die.width_um, die.height_um), (971, 893));
    assert_eq!(die.islands[0].core, Rect::new(160, 160, 400, 373));
    assert_eq!(die.islands[1].keepout(), Rect::new(540, 140, 831, 380));
    assert_eq!(die.islands[2].core, Rect::new(160, 533, 400, 733));
    let s = &die.islands[0];
    assert_eq!(s.spec.ports[0].position(s.core), (400, 220));
    let s = &die.islands[3];
    assert_eq!(s.spec.ports[0].position(s.core), (660, 533));
    check_placement(&die).unwrap();

    let spec = ClockTreeSpec::asap7_grid(
        "reference",
        ClockFamily::Lal2,
        4,
        2,
        120000.,
        50000.,
        10e-9,
        &Rules::asap7(),
    );
    let r = Rules::asap7();
    let signoff = verify_clock_tree(&route_clock_tree(&spec, &r).unwrap(), &spec, &r).unwrap();
    let clock = die.islands[2].clock;
    assert_eq!(clock.status, signoff.status);
    assert_eq!(clock.skew_s, signoff.delta_tau_max_s);
    assert_eq!(clock.drc_violations, signoff.drc_violations.len());
}

#[test]
fn rejects_bad_placement_and_rules() {
    let b = producer_consumer();
    let r = PhotonicDesignRules::default();
    let bad = |s: &[IslandSpec], n, rules| assert!(place_islands(s, n, rules).is_err());
    bad(&[], 1, r);
    bad(&b.islands, 0, r);
    bad(&b.islands, 3, r);
    let mut many = Vec::new();
    for i in 0..17 {
        let mut s = b.islands[0].clone();
        s.name = format!("core{i}");
        many.push(s);
    }
    for n in [1, 16] {
        check_placement(&place_islands(&many[..n], n.min(4), r).unwrap()).unwrap();
    }
    bad(&many, 4, r);
    let invalid = |change: fn(&mut IslandSpec)| {
        let mut specs = b.islands.clone();
        change(&mut specs[1]);
        bad(&specs, 2, r);
    };
    invalid(|s| s.name = "producer".into());
    invalid(|s| s.name.clear());
    invalid(|s| s.width_um = 0);
    invalid(|s| s.height_um = -1);
    invalid(|s| s.guard_ring_um = 21);
    invalid(|s| s.guard_ring_um = 0);
    invalid(|s| s.width_um = i64::MAX);
    invalid(|s| s.phase_count = 6);
    invalid(|s| s.clock_grid = (0, 1));
    invalid(|s| s.clock_grid = (2, 3));
    invalid(|s| s.ports[0].offset_um = 200);
    invalid(|s| s.ports[0].offset_um = 0);
    invalid(|s| s.ports[0].name = s.ports[1].name.clone());
    invalid(|s| s.ports[0].offset_um = s.ports[1].offset_um);
    let invalid_rule = |change: fn(&mut PhotonicDesignRules)| {
        let mut rules = r;
        change(&mut rules);
        bad(&b.islands, 2, rules);
    };
    invalid_rule(|r| r.routing_tracks = i64::MAX);
    invalid_rule(|r| r.channel_spacing_um = 159);
    invalid_rule(|r| r.min_crossing_clearance_um = 0);
    invalid_rule(|r| r.track_pitch_um = 4);
    invalid_rule(|r| r.min_bend_radius_um = -1);
    invalid_rule(|r| r.bend_loss_db = 0.);
    invalid_rule(|r| r.coupler_loss_db = f64::NAN);
    invalid_rule(|r| r.waveguide_loss_db_per_cm = f64::INFINITY);
}

#[test]
fn rejects_bad_connections() {
    let b = producer_consumer();
    let die = placed(&b);
    let mut link = b.links[0].clone();
    link.tx.island = "absent".into();
    assert!(route_wdm(&die, &[link]).is_err());
    let mut link = b.links[0].clone();
    link.rx.port = "absent".into();
    assert!(route_wdm(&die, &[link]).is_err());
    let mut link = b.links[0].clone();
    link.rx = link.tx.clone();
    assert!(route_wdm(&die, &[link]).is_err());
    let mut link = b.links[0].clone();
    std::mem::swap(&mut link.tx, &mut link.rx);
    assert!(route_wdm(&die, &[link]).is_err());
    let mut links = b.links;
    links[1].tx = links[0].tx.clone();
    assert!(route_wdm(&die, &links).is_err());
}

#[test]
fn canonical_buses() {
    for (b, dims, length, bends, crossings) in [
        (producer_consumer(), (960, 520), 320, 0, 0),
        (fft8_q15(), (960, 880), 1280, 6, 0),
        (mesh8(), (1760, 880), 5280, 8, 2),
    ] {
        let ((die, bus), work) = recant_meter::measure(|| run(&b));
        assert!(work.get(recant_meter::Unit::Route) > 0);
        assert_eq!((die.width_um, die.height_um), dims);
        assert_eq!(route_wdm(&die, &b.links).unwrap(), bus);
        assert_eq!(bus.links.len(), b.links.len());
        assert_eq!(bus.crossings.len(), crossings);
        assert_eq!(
            bus.links.iter().map(|g| g.metrics.length_um).sum::<i64>(),
            length
        );
        assert_eq!(
            bus.links.iter().map(|g| g.metrics.bends).sum::<usize>(),
            bends
        );
        assert_eq!(
            bus.links.iter().map(|g| g.metrics.crossings).sum::<usize>(),
            2 * crossings
        );
        for site in die.islands {
            assert_eq!(site.clock.drc_violations, 0);
            assert_eq!(site.clock.skew_s, 0.);
            assert!(site.clock.status.is_pass());
        }
    }
}

#[test]
fn crossing_cost_changes_the_route() {
    let b = mesh8();
    let mut die = placed(&b);
    let mut results = Vec::new();
    for penalty in [0.0001, 0.05] {
        die.rules.crossing_loss_db = penalty;
        let bus = route_wdm(&die, &b.links).unwrap();
        let length = bus.links.iter().map(|g| g.metrics.length_um).sum::<i64>();
        results.push((bus.crossings.len(), length));
    }
    assert_eq!(results, [(7, 4320), (2, 5280)]);
    let mut b = producer_consumer();
    b.islands[1].ports[0].offset_um = 140;
    b.islands[1].ports[1].offset_um = 60;
    let mut die = placed(&b);
    let straight = route_wdm(&die, &b.links).unwrap();
    assert_eq!(straight.crossings.len(), 1);
    die.rules.crossing_loss_db = 1.0;
    let detour = route_wdm(&die, &b.links).unwrap();
    assert!(detour.crossings.is_empty());
}

#[test]
fn optical_extraction() {
    let (die, bus) = run(&mesh8());
    let r = die.rules;
    assert_eq!(bus.crossings, [(680, 400), (1080, 400)]);
    for g in bus.links {
        let m = g.metrics;
        let path = &g.points;
        let length = path
            .windows(2)
            .map(|w| w[0].0.abs_diff(w[1].0) + w[0].1.abs_diff(w[1].1))
            .sum::<u64>();
        assert_eq!(m.length_um as u64, length);
        assert_eq!(m.length_mm, length as f64 / 1000.);
        assert_eq!(m.bends, path.len() - 2);
        let expected = r.waveguide_loss_db_per_cm * (m.length_mm / 10.0)
            + m.bends as f64 * r.bend_loss_db
            + m.crossings as f64 * r.crossing_loss_db
            + 2.0 * r.coupler_loss_db;
        assert_eq!(m.loss_db, expected);
        if g.link.name == "express_ne" {
            assert_eq!((m.bends, m.crossings, m.length_um), (2, 2, 1240));
            assert!((m.loss_db - 1.326).abs() < 1e-12);
        }
    }
}

#[test]
fn off_grid_pads_and_blocked_channels() {
    let mut b = producer_consumer();
    b.islands[0].ports[0].offset_um = 51;
    b.islands[1].ports[0].offset_um = 83;
    let (mut die, bus) = run(&b);
    let g = &bus.links[0];
    assert_eq!(g.points.first(), Some(&(400, 211)));
    assert_eq!(g.points.last(), Some(&(560, 243)));
    assert_eq!(g.metrics.length_um, 192);
    assert_eq!(g.metrics.bends, 2);
    die.rules.min_bend_radius_um = 100;
    assert!(route_wdm(&die, &b.links).is_err());
    let mut close = producer_consumer();
    for s in &mut close.islands {
        s.ports[1].offset_um = 64;
    }
    assert!(route_wdm(&placed(&close), &close.links).is_err());
}
