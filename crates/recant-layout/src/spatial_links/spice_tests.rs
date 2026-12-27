#![doc = "Independent SPICE structural validation and RC Elmore recomputation tests."]

use super::benchmarks::{edition_2028_3d_stack, four_link_minimal};
use super::*;

#[test]
fn spice_deck_parses_and_matches_extracted_rc_and_elmore() {
    for spec in [four_link_minimal(), edition_2028_3d_stack()] {
        let assembly = route_spatial_links(&spec).unwrap();
        let deck = assembly.spice();
        assert_eq!(deck, assembly.spice());
        assert!(!deck.contains("-0.0"));
        let parsed = validate_spice_deck(&deck, assembly.links().len()).unwrap();
        assert_eq!(parsed.len(), assembly.links().len());
        for (subckt, link) in parsed.iter().zip(assembly.links()) {
            assert!(
                (subckt.channel_r_ohm - link.parasitics.r_total_ohm).abs() < 1e-6,
                "{}: R mismatch {} vs {}",
                link.spec.name,
                subckt.channel_r_ohm,
                link.parasitics.r_total_ohm
            );
            assert!(
                (subckt.channel_c_ff - link.parasitics.c_total_ff).abs() < 1e-6,
                "{}: C mismatch {} vs {}",
                link.spec.name,
                subckt.channel_c_ff,
                link.parasitics.c_total_ff
            );
            assert!(
                (subckt.channel_elmore_ps - link.parasitics.elmore_ps).abs() < 1e-6,
                "{}: Elmore mismatch {} vs {}",
                link.spec.name,
                subckt.channel_elmore_ps,
                link.parasitics.elmore_ps
            );
            if link.spec.kind == SpatialLinkType::SerDes {
                assert_eq!(subckt.pins, vec!["in_p", "in_n", "out_p", "out_n"]);
            } else {
                assert_eq!(subckt.pins, vec!["in", "out"]);
            }
        }
    }
}

#[test]
fn sanitized_spice_subckt_names_prevent_collisions_and_injection() {
    let mut spec = four_link_minimal();
    spec.name = "bench/<script>\n.end".into();
    spec.links[0].name = "a-b".into();
    spec.links[1].name = "a_b".into();
    let assembly = route_spatial_links(&spec).unwrap();
    let deck = assembly.spice();
    assert!(!deck.contains("<script>"));
    let parsed = validate_spice_deck(&deck, 4).unwrap();
    assert_ne!(parsed[0].name, parsed[1].name);
}

#[test]
fn spice_validator_refuses_malformed_decks() {
    let assembly = route_spatial_links(&four_link_minimal()).unwrap();
    let good = assembly.spice();
    let missing_ends = good.replacen(".ends ", "* dropped_ends ", 1);
    assert!(validate_spice_deck(&missing_ends, 4).is_err());

    let floating_pin = good.replacen(" in out vss", " in out orphan_pin vss", 1);
    assert!(validate_spice_deck(&floating_pin, 4).is_err());

    let no_provenance = good.replacen("[I] UNCALIBRATED", "CALIBRATED", 1);
    assert!(validate_spice_deck(&no_provenance, 4).is_err());

    let neg_resistor = good.replacen("1.18e1", "-1.18e1", 1);
    assert!(validate_spice_deck(&neg_resistor, 4).is_err());
}

#[test]
fn unicode_identifiers_and_crossed_or_asymmetric_legs_are_refused() {
    let good = route_spatial_links(&four_link_minimal()).unwrap().spice();
    for (old, new) in [
        ("Rs_0", "Ω1"),
        ("Rs_0", "RΩ"),
        ("s_n1", "s_Ω"),
        ("in out vss", "in Ω vss"),
    ] {
        let bad = good.replace(old, new);
        assert_ne!(bad, good);
        assert!(validate_spice_deck(&bad, 4).is_err(), "{old}");
    }
    let crossed = good
        .lines()
        .map(|l| {
            if l.starts_with('R') {
                l.replace("out_p", "tmp")
                    .replace("out_n", "out_p")
                    .replace("tmp", "out_n")
            } else {
                l.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(validate_spice_deck(&crossed, 4).is_err());
    let negative_leg = good.lines().find(|l| l.starts_with("Rn_0 ")).unwrap();
    let unequal = good.replace(negative_leg, "Rn_0 in_n n_n1 1e3");
    assert!(validate_spice_deck(&unequal, 4).is_err());
}

#[test]
fn long_benchmark_and_link_names_stay_distinct_in_combined_decks() {
    let mut spec = four_link_minimal();
    spec.links.truncate(1);
    let mut deck = String::new();
    for (bench, link) in [(1, 1), (2, 1), (2, 2)] {
        spec.name = format!("edition_2028_3d_stack_rev{bench}");
        spec.links[0].name = format!("long_shared_prefix_for_sync_link_{link}");
        deck.push_str(&route_spatial_links(&spec).unwrap().spice());
    }
    assert_eq!(validate_spice_deck(&deck, 3).unwrap().len(), 3);
}

#[test]
fn pi_ladder_requires_sequential_connected_nodes() {
    let assembly = route_spatial_links(&four_link_minimal()).unwrap();
    let p = &assembly.links[0].parasitics;
    let delay = |chain: &[LinkPiSegment]| extract::pi_elmore_ps(chain, p.load_cap_ff);
    assert_eq!(delay(&p.pi_segments).unwrap(), p.elmore_ps);
    let mut broken = p.pi_segments.clone();
    broken.swap(0, 1);
    assert!(delay(&broken).is_err());
    broken.swap(0, 1);
    broken[1].from = 0;
    assert!(delay(&broken).is_err());
    broken[1].from = 1;
    broken[1].to = 9;
    assert!(delay(&broken).is_err());
}
