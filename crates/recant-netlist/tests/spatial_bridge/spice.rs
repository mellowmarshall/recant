use super::*;
use std::collections::{HashMap, HashSet};

#[derive(Debug)]
struct Part<'a> {
    a: &'a str,
    b: &'a str,
    value: f64,
}

type Parts<'a> = HashMap<&'a str, Part<'a>>;

fn parse<'a>(text: &'a str, spec: &BridgeSpec) -> Option<Parts<'a>> {
    let mut lines = text.lines().filter(|l| !l.starts_with('*')).peekable();
    let name = format!("recant_bridge_{}", spec.name);
    if lines.next()? != format!(".subckt {name} vss") {
        return None;
    }
    let mut pins = HashSet::new();
    while let Some(line) = lines.next_if(|l| l.starts_with("+ ")) {
        for pin in line[2..].split_whitespace() {
            if !pins.insert(pin) {
                return None;
            }
        }
    }
    let mut parts = HashMap::new();
    let mut nodes = HashSet::new();
    let mut dc = HashMap::<&str, Vec<&str>>::new();
    loop {
        let line = lines.next()?;
        if line == format!(".ends {name}") {
            break;
        }
        let mut tokens = line.split_whitespace();
        let id = tokens.next()?;
        let a = tokens.next()?;
        let b = tokens.next()?;
        let value = tokens.next()?.parse::<f64>().ok()?;
        if a == b || !value.is_finite() || value <= 0.0 || tokens.next().is_some() {
            return None;
        }
        if id.starts_with("R_") {
            dc.entry(a).or_default().push(b);
            dc.entry(b).or_default().push(a);
        } else if !id.starts_with("C_") || b != "vss" {
            return None;
        }
        if parts.insert(id, Part { a, b, value }).is_some() {
            return None;
        }
        nodes.extend([a, b]);
    }
    if lines.next().is_some() || pins.len() != 4 * spec.word_bits {
        return None;
    }
    let mut reachable = HashSet::new();
    let mut pending = vec!["vss"];
    while let Some(node) = pending.pop() {
        if reachable.insert(node) {
            pending.extend(dc.get(node)?);
        }
    }
    if nodes != reachable || !pins.is_subset(&nodes) {
        return None;
    }
    for bit in 0..spec.word_bits {
        for rail in ["t", "c"] {
            let src = format!("in_{bit}_{rail}");
            let dst = format!("out_{bit}_{rail}");
            if !pins.contains(src.as_str()) || !pins.contains(dst.as_str()) {
                return None;
            }
            let mut path = HashSet::new();
            let mut frontier = vec![src.as_str()];
            while let Some(node) = frontier.pop() {
                if node != "vss" && path.insert(node) {
                    frontier.extend(dc.get(node)?);
                }
            }
            if !path.contains(dst.as_str()) || path.intersection(&pins).count() != 2 {
                return None;
            }
        }
    }
    Some(parts)
}

fn check_deck(spec: &BridgeSpec) {
    let cfg = BridgePhysical::new(spec.link);
    let deck = emit_bridge_spice(spec, cfg).unwrap();
    assert_eq!(deck, emit_bridge_spice(spec, cfg).unwrap());
    assert!(deck.contains("[I] UNCALIBRATED"));
    let mut parts = parse(&deck, spec).expect("connected dual-rail subcircuit");
    let stages: &[&str] = match (spec.link, spec.src_domain, spec.dst_domain) {
        (SyncWire, _, _) => &["wire"],
        (HybridBond, _, _) => &["hybrid_bond"],
        (SerDes, _, _) => &["tx", "serdes", "rx"],
        (OpticalWdm, Optical, Optical) => &["wdm"],
        (OpticalWdm, Optical, _) => &["wdm", "oe"],
        (OpticalWdm, _, Optical) => &["eo", "wdm"],
        (OpticalWdm, _, _) => &["eo", "wdm", "oe"],
    };
    let eoe = stages.iter().filter(|&&s| s == "eo" || s == "oe").count();
    let json = bridges_json(&[BridgeReport::new("load", spec, cfg).unwrap()]);
    assert!(json.contains(&format!(r#""eoe_stages":{eoe},"#)));
    for bit in 0..spec.word_bits {
        for rail in ["t", "c"] {
            let id = format!("{bit}_{rail}");
            let mut node = format!("in_{id}");
            for &stage in stages {
                let r = parts.remove(format!("R_{stage}_{id}").as_str()).unwrap();
                let c = parts.remove(format!("C_{stage}_{id}").as_str()).unwrap();
                assert_eq!(r.a, node);
                assert_eq!((c.a, c.b), (r.b, "vss"));
                let expected = match stage {
                    "eo" | "oe" => (100.0, cfg.converter_cap_f),
                    "tx" | "rx" => (50.0, cfg.transceiver_cap_f),
                    _ => (cfg.link_ohm, cfg.link_cap_f),
                };
                assert_eq!((r.value, c.value), expected);
                node = r.b.into();
            }
            assert_eq!(node, format!("out_{id}"));
            let load = parts.remove(format!("C_store_{id}").as_str()).unwrap();
            assert_eq!(load.a, node);
            assert_eq!(load.value, cfg.slot_cap_f * spec.capacity as f64);
            let bleed = parts.remove(format!("R_bleed_{id}").as_str()).unwrap();
            assert_eq!((bleed.a, bleed.b), (node.as_str(), "vss"));
        }
    }
    assert!(parts.is_empty());
}

#[test]
fn every_link_domain_pair_and_depth_has_connected_rails_and_correct_converters() {
    let domains = [Lal2, S2Lal, Rtwo, Optical];
    for link in LINKS {
        for src_domain in domains {
            for dst_domain in domains {
                for capacity in [1, 2, 3, 4, 8] {
                    check_deck(&BridgeSpec {
                        src_domain,
                        dst_domain,
                        ..bridge(link, capacity)
                    });
                }
            }
        }
    }
}

#[test]
fn reject_unbalanced_floating_crossed_and_nonphysical_decks() {
    let spec = bridge(SyncWire, 2);
    let deck = emit_bridge_spice(&spec, BridgePhysical::new(spec.link)).unwrap();
    assert!(parse(&deck, &spec).is_some());
    for (from, to) in [
        (".ends", "*"),
        (".ends ", ".ends wrong"),
        (".subckt ", ".subckt second\n.subckt "),
        ("+ in_0_t", "+ unused"),
        ("R_wire_0_t in_0_t", "R_wire_0_t floating"),
        ("in_0_t out_0_t", "in_0_t out_0_c"),
        ("C_store_0_t out_0_t", "C_store_0_t island"),
        ("R_bleed_0_t", "R_bleed_0_c"),
        ("2e1", "-2"),
        ("2e1", "0"),
        ("5e-15", "NaN"),
        ("5e-15", "inf"),
        (".ends", "R_island a b 10\n.ends"),
    ] {
        let bad = deck.replacen(from, to, 1);
        assert_ne!(bad, deck);
        assert!(parse(&bad, &spec).is_none(), "{from} changed to {to}");
    }
}
