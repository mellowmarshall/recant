#![doc = "Default round trips and fault injection on the complete Edition 2028 tapeout packages."]

use recant_layout::full_die_3d::{
    assemble_full_die_3d,
    benchmarks::{canonical, ed2028_hetero_3d_2island},
};
use recant_layout::rules::Layer;
use recant_layout::spatial_links::{
    RoutedGeometry, SpatialLinkError, SpatialLinkType, check_spatial_co_drc,
};
use recant_layout::spatial_tapeout::{assemble, assemble_routed, package};
use std::collections::BTreeMap;

fn read_text<'a>(files: &'a BTreeMap<String, Vec<u8>>, name: &str) -> &'a str {
    std::str::from_utf8(&files[name]).unwrap()
}

fn records(data: &[u8]) -> Vec<(usize, u8)> {
    let mut offset = 0;
    let mut records = Vec::new();
    while offset < data.len() {
        let len = usize::from(u16::from_be_bytes([data[offset], data[offset + 1]]));
        assert!(len >= 4 && len.is_multiple_of(2));
        records.push((offset, data[offset + 2]));
        offset += len;
    }
    assert_eq!(offset, data.len());
    records
}

#[test]
fn canonical_files_round_trip_every_fabric_and_match_extraction() {
    let stacks = canonical();
    let dies = stacks
        .iter()
        .map(|s| assemble(s).unwrap())
        .collect::<Vec<_>>();
    let files = package(&dies).unwrap();
    assert_eq!(files.len(), 11);
    let md = read_text(&files, "spatial_tapeout.md");
    assert!(md.starts_with("# [I] UNCALIBRATED"));
    let manifest = read_text(&files, "spatial_tapeout_manifest.json");
    assert_eq!(manifest.matches("\"sha256\"").count(), 3);
    assert!(manifest.contains("\"edition\":\"2028\""));
    for (idx, (spec, die)) in stacks.iter().zip(&dies).enumerate() {
        let (reference, work) = recant_meter::measure(|| assemble_full_die_3d(spec).unwrap());
        assert!(work.get(recant_meter::Unit::Route) > 0);
        check_spatial_co_drc(reference.spatial()).unwrap();
        let links = reference.spatial().links();
        let name = &spec.name;
        let bytes = &files[&format!("{name}.gds")];
        let def = read_text(&files, &format!("{name}.def"));
        let spef = read_text(&files, &format!("{name}.spef"));
        let gds = die.verify_gds(bytes).unwrap();
        die.verify_def(def).unwrap();
        let parsed = die.verify_spef(spef).unwrap();
        let record_list = records(bytes);
        assert_eq!(gds.records, record_list.len());
        assert_eq!(gds.records, [2721, 4821, 5293][idx]);
        let value = |at: usize| u16::from_be_bytes([bytes[at + 4], bytes[at + 5]]);
        let mut guides = Vec::new();
        for path in record_list.windows(6) {
            if let [
                (_, 9),
                (layer, 13),
                (tier, 14),
                (_, 15),
                (xy, 16),
                (end, 17),
            ] = *path
                && value(layer) == 126
            {
                guides.push((value(tier), (end - xy - 4) / 8));
            }
        }
        let vertices = [36, 19, 19][idx];
        assert_eq!(guides, [(0, vertices), (1, vertices)]);
        assert_eq!(gds.layers.len(), 27);
        assert_eq!(gds.cells.len(), reference.spatial().islands().len() + 1);
        assert!(gds.cells.contains(name));
        assert_eq!(gds.instances.len() + 1, gds.cells.len());
        assert_eq!(
            gds.instances.len(),
            record_list.iter().filter(|(_, kind)| *kind == 10).count()
        );
        for cell in gds.instances.keys() {
            assert!(gds.cells.contains(cell));
            assert!(def.contains(&format!("- {cell} {cell} + FIXED")));
        }
        for t in [0, 1] {
            let phases = reference.tiers()[t]
                .clocks()
                .iter()
                .map(|c| c.phases.len())
                .sum::<usize>();
            let tier = t as u16;
            for layer in [40, 45, 50, 55, 120, 121, 122, 123, 124, 125, 126, 127, 128] {
                assert!(gds.layers[&Layer(layer, tier)] > 0);
            }
            assert_eq!(gds.layers[&Layer(128, tier)], 5 * phases);
            assert_eq!(gds.layers[&Layer(123, tier)], links[2].spec.lanes * 2);
            assert_eq!(gds.layers[&Layer(124, tier)], links[2].spec.lanes * 2);
            assert_eq!(gds.layers[&Layer(125, tier)], links[1].spec.lanes * 2 + 1);
            assert_eq!(gds.layers[&Layer(127, tier)], 2);
        }
        assert_eq!(parsed.len(), links.len());
        assert_eq!(gds.net_records.len(), links.len());
        for (net, link) in parsed.iter().zip(links) {
            let rc = &link.parasitics;
            assert_eq!(net.name, link.spec.name);
            assert_eq!(net.resistors, rc.pi_segments.len());
            assert_eq!(net.capacitors, net.resistors + 1);
            assert!((net.r_ohm - rc.r_total_ohm).abs() / rc.r_total_ohm < 1e-9);
            assert!((net.c_ff - rc.c_total_ff).abs() / rc.c_total_ff < 1e-9);
            assert!(gds.net_records[&net.name] > 6);
            assert!(def.contains(&format!("TX_{} )", net.name)));
            assert!(def.contains(&format!("RX_{} )", net.name)));
        }
        assert!(md.contains(&format!("{} GDSII records", gds.records)));
        assert!(manifest.contains(&format!("\"gds_records\":{}", gds.records)));
        for kind in SpatialLinkType::ALL {
            let channels = links
                .iter()
                .filter(|l| l.spec.kind == kind)
                .collect::<Vec<_>>();
            assert_eq!(channels.len(), 2);
            let count = channels
                .iter()
                .map(|l| gds.net_records[&l.spec.name])
                .sum::<usize>();
            let r = channels
                .iter()
                .map(|l| l.parasitics.pi_segments.len())
                .sum::<usize>();
            let ohms: f64 = channels.iter().map(|l| l.parasitics.r_total_ohm).sum();
            let ff: f64 = channels.iter().map(|l| l.parasitics.c_total_ff).sum();
            assert!(md.contains(&format!(
                "| {count} | 2 | 2 | {r} | {} | {ohms:.2} | {ff:.2} |",
                r + 2
            )));
            assert_eq!(
                manifest
                    .matches(&format!("\"fabric\":\"{}\"", kind.as_str()))
                    .count(),
                3
            );
        }
    }
}

#[test]
fn repeat_builds_match_byte_for_byte_including_hashes() {
    let build = || {
        package(
            &canonical()
                .iter()
                .map(|s| assemble(s).unwrap())
                .collect::<Vec<_>>(),
        )
        .unwrap()
    };
    let first = build();
    let second = build();
    for (path, data) in &first {
        assert!(data == &second[path], "{path}");
    }
    let json = read_text(&first, "spatial_tapeout_manifest.json");
    for path in first.keys().filter(|p| !p.starts_with("spatial_tapeout")) {
        let hash = json
            .split_once(&format!("\"{path}\":\""))
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|c| c.is_ascii_hexdigit()));
    }
    for hash in [
        "5be4ed40cf4d37970ca26c06a60f66858375cdc208d1f868d368611ae19e70b5",
        "3f09cbe1a35f8be67177089c8ef641eb2bf1af0dc8ab6565ce55ba990c66a242",
        "2f905437275b25241212ba9d42a723c996ac4fcfdf01618064e816f89c0d43f4",
    ] {
        assert!(json.contains(hash));
    }
}

#[test]
fn report_escapes_names_and_rejects_duplicate_paths() {
    let mut s = ed2028_hetero_3d_2island();
    s.name = "die|\"\\\n\t\u{0001}Ω".into();
    let files = package(&[assemble(&s).unwrap()]).unwrap();
    let json = read_text(&files, "spatial_tapeout_manifest.json");
    assert!(json.contains(r#"die|\"\\\n\t\u0001Ω"#));
    assert!(!json.chars().any(char::is_control));
    assert!(read_text(&files, "spatial_tapeout.md").contains("die&#124;"));
    assert!(package(&[assemble(&s).unwrap(), assemble(&s).unwrap()]).is_err());
    assert!(package(&[]).is_err());
}

#[test]
fn co_drc_tier_macro_and_grid_faults_stop_assembly() {
    let base = ed2028_hetero_3d_2island();
    let mut s = base.clone();
    s.rules.wire_max_elmore_ps = 0.001;
    assert!(
        matches!(assemble(&s),Err(SpatialLinkError::Violations(v)) if v.iter().any(|e|e.rule_id=="WIRE.ELMORE"))
    );
    let mut s = base.clone();
    s.links[2].dst.dx_um = 163.;
    s.links[2].dst.dy_um = 162.;
    assert!(
        matches!(assemble(&s),Err(SpatialLinkError::Violations(v)) if v.iter().any(|e|e.rule_id=="CLOCK.TSV.KEEPOUT"))
    );
    for x in [-1000., f64::NAN, f64::INFINITY] {
        let mut s = base.clone();
        s.links[0].src.dx_um = x;
        assert!(assemble(&s).is_err());
    }
    let mut s = base.clone();
    s.links[0].src.tier = 2;
    assert!(assemble(&s).is_err());
    let mut s = base.clone();
    s.links[0].src.island = "missing".into();
    assert!(assemble(&s).is_err());
    let mut s = base.clone();
    s.rules.tier_count = 3;
    assert!(assemble(&s).is_err());
    let mut s = base.clone();
    s.rules.die_width_um = 536871.;
    assert!(assemble(&s).is_err());
    let mut s = base.clone();
    s.rules.wdm_mrr_keepout_um = f64::NAN;
    assert!(assemble(&s).is_err());
    let mut s = base.clone();
    s.links[0].name = "unexpected ; END DESIGN".into();
    assert!(assemble(&s).is_err());
    let mut s = base;
    s.links.remove(0);
    assert!(assemble(&s).is_err());
}

#[test]
fn short_detour_rejects_inverted_sync_wire_lanes() {
    let mut spec = ed2028_hetero_3d_2island();
    let stack = assemble_full_die_3d(&spec).unwrap();
    let wire = &stack.spatial().links()[0].spec;
    assert_eq!((wire.kind, wire.lanes), (SpatialLinkType::SyncWire, 8));
    spec.links[0].overrides.detour_y_um = Some(wire.src.y_um + 20.);
    assemble(&spec).unwrap();
    spec.links[0].overrides.detour_y_um = Some(wire.src.y_um + 3.);
    assert_eq!(
        assemble(&spec).err(),
        Some(SpatialLinkError::Invalid("wire lane inverted".into()))
    );
}

#[test]
fn import_rejects_missing_disconnected_stale_or_nonphysical_routes() {
    let spec = ed2028_hetero_3d_2island();
    let stack = assemble_full_die_3d(&spec).unwrap();
    let links = stack.spatial().links();
    assert_eq!(
        assemble_routed(&spec, links).unwrap().gds(),
        assemble(&spec).unwrap().gds()
    );
    assert!(assemble_routed(&spec, &links[1..]).is_err());
    let mut changed = links.to_vec();
    changed.swap(0, 1);
    assert!(assemble_routed(&spec, &changed).is_err());
    for (i, _) in links.iter().enumerate() {
        for value in [-1., f64::NAN, f64::INFINITY] {
            let mut changed = links.to_vec();
            changed[i].parasitics.r_total_ohm = value;
            assert!(assemble_routed(&spec, &changed).is_err());
            let mut changed = links.to_vec();
            changed[i].parasitics.pi_segments[0].half_c_ff = value;
            assert!(assemble_routed(&spec, &changed).is_err());
        }
        let mut changed = links.to_vec();
        match &mut changed[i].geometry {
            RoutedGeometry::SyncWire(g) => g.points_um.clear(),
            RoutedGeometry::HybridBond(g) => g.bump_centers_um.clear(),
            RoutedGeometry::SerDes(g) => g.lanes_geom[0].p_points_um[0].0 = f64::NAN,
            RoutedGeometry::OpticalWdm(g) => g.points_um[0].1 = -1.,
        }
        assert!(assemble_routed(&spec, &changed).is_err());
    }
}

#[test]
fn gds_rejects_broken_framing_units_shapes_and_dangling_references() {
    let die = assemble(&ed2028_hetero_3d_2island()).unwrap();
    let original = die.gds();
    let entries = records(&original);
    let position = |kind| entries.iter().find(|(_, k)| *k == kind).unwrap().0;
    for (kind, off) in [
        (0, 1),
        (1, 3),
        (3, 4),
        (3, 15),
        (5, 4),
        (6, 4),
        (13, 5),
        (14, 5),
        (15, 4),
        (16, 4),
        (17, 2),
        (18, 4),
        (25, 4),
        (7, 3),
        (4, 2),
    ] {
        let mut bytes = original.clone();
        bytes[position(kind) + off] ^= 1;
        assert!(die.verify_gds(&bytes).is_err(), "record {kind}");
    }
    let mut bytes = original.clone();
    let sref = position(18) + 4;
    bytes[sref] = b'Z';
    assert!(
        die.verify_gds(&bytes)
            .unwrap_err()
            .to_string()
            .contains("dangling")
    );
    let mut bytes = original.clone();
    let xy = position(16) + 4;
    bytes[xy..xy + 4].copy_from_slice(&i32::MIN.to_be_bytes());
    assert!(die.verify_gds(&bytes).is_err());
    bytes[xy..xy + 40].fill(0);
    assert!(die.verify_gds(&bytes).is_err());
    assert!(die.verify_gds(&original[..original.len() - 1]).is_err());
    let mut trailing = original;
    trailing.extend([0, 4, 4, 0]);
    assert!(die.verify_gds(&trailing).is_err());
}

#[test]
fn single_tap_and_tall_clock_grids_land_on_their_own_m4_metal() {
    fn coordinates<const N: usize>(s: &str) -> [i32; N] {
        s.split_whitespace()
            .filter_map(|v| v.parse::<i32>().ok())
            .collect::<Vec<_>>()
            .try_into()
            .unwrap()
    }

    let mut spec = ed2028_hetero_3d_2island();
    for tier in &mut spec.tiers {
        tier.design.islands[0].clock_grid = (1, 1);
        let tall = &mut tier.design.islands[1];
        tall.clock_grid = (4, 2);
        let profile = tier.profiles.get_mut(&tall.name).unwrap();
        for load in profile
            .unbalanced_ff
            .iter_mut()
            .chain(&mut profile.phase_balanced_ff)
        {
            *load /= 2.;
        }
    }
    let die = assemble(&spec).unwrap();
    let def = die.def();
    die.verify_def(&def).unwrap();
    let (pins, nets) = def.split_once("END PINS").unwrap();
    for tier in [0, 1] {
        let prefix = format!("- CLK_T{tier}_");
        let pins: Vec<_> = pins.lines().filter(|p| p.starts_with(&prefix)).collect();
        assert_eq!(pins.len(), 12);
        let rect = format!("  + RECT T{tier}_M4 ");
        for pin in pins {
            let (name, _) = pin.split_once(" + NET ").unwrap();
            assert!(pin.contains(&format!(" + LAYER T{tier}_M4 ")), "{pin}");
            let [x, y] = coordinates(pin.split_once(" + FIXED ").unwrap().1);
            let (_, net) = nets.split_once(&format!("{name} ( PIN ")).unwrap();
            let (metal, _) = net.split_once(';').unwrap();
            assert!(
                metal
                    .lines()
                    .filter_map(|l| l.strip_prefix(&rect))
                    .any(|r| {
                        let [x0, y0, x1, y1] = coordinates(r);
                        (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
                    }),
                "{pin}"
            );
        }
    }
}

#[test]
fn def_rejects_bad_counts_clocks_placements_and_missing_routes() {
    let die = assemble(&ed2028_hetero_3d_2island()).unwrap();
    let def = die.def();
    for (a, b) in [
        ("VERSION 5.8", "VERSION 5.7"),
        ("MICRONS 4000", "MICRONS 1000"),
        ("COMPONENTS 4", "COMPONENTS 3"),
        ("640000", "640001"),
        ("PINS 24", "PINS 23"),
        ("SPECIALNETS 24", "SPECIALNETS 0"),
        ("BLOCKAGES 12", "BLOCKAGES 11"),
        (" + RECT T0_M4", " + RECT T1_M4"),
        ("\nNETS 8", "\nNETS 7"),
        ("TX_t0_", "TX_t1_"),
        ("+ ROUTED", ""),
        ("HYBRID", "BROKEN"),
        ("END DESIGN", "END DESIGN extra"),
    ] {
        let bad = def.replacen(a, b, 1);
        assert_ne!(bad, def);
        assert!(die.verify_def(&bad).is_err(), "{a}");
    }
}

#[test]
fn spef_rejects_changed_totals_ladder_topology_and_units() {
    let die = assemble(&ed2028_hetero_3d_2island()).unwrap();
    let spef = die.spef();
    for (a, b) in [
        ("*C_UNIT 1 FF", "*C_UNIT 1 PF"),
        ("*R_UNIT 1 OHM", "*R_UNIT 1 KOHM"),
        ("*1 t0_SyncWire", "*1 t1_SyncWire"),
        ("*D_NET *1 25.84", "*D_NET *1 25.84000004"),
        ("TX_t0_SyncWire O", "TX_t0_SyncWire I"),
        ("*1:1 7.92", "*1:2 7.92"),
        ("*1:1 7.92", "*1:1 7.93"),
        ("*1:1 11.8", "*1:2 11.8"),
        ("*1:1 11.8", "*1:1 11.80000002"),
        ("259.2", "NaN"),
        ("259.2", "-1"),
        ("*END", ""),
        ("*D_NET *8", "*D_NET *7"),
    ] {
        let bad = spef.replacen(a, b, 1);
        assert_ne!(bad, spef);
        assert!(die.verify_spef(&bad).is_err(), "{a}");
    }
    assert!(die.verify_spef(&(spef.clone() + &spef)).is_err());
}

#[test]
fn vertical_metal_and_aligned_hybrid_bonds_round_trip() {
    let mut spec = ed2028_hetero_3d_2island();
    spec.links[0].dst.dy_um += 20.;
    spec.links[2].dst.dx_um = spec.links[2].src.dx_um;
    let die = assemble(&spec).unwrap();
    let stats = die.verify_gds(&die.gds()).unwrap();
    assert_eq!(stats.layers[&Layer(60, 0)], 8);
    let def = die.def();
    assert!(def.contains("NEW T0_M6"));
    assert!(def.contains("+ ROUTED T0_RDL ("));
    die.verify_def(&def).unwrap();
    die.verify_spef(&die.spef()).unwrap();
}
