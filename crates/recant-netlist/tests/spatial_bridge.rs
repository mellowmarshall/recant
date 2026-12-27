#![doc = "Independent FIFO, circuit and simulation checks for spatial channels."]

#[path = "spatial_bridge/spice.rs"]
mod spice;
#[path = "spatial_bridge/verilog.rs"]
mod verilog;

use recant_netlist::spatial_bridge::BridgeDomain::*;
use recant_netlist::spatial_bridge::BridgeLinkKind::*;
use recant_netlist::spatial_bridge::*;
use std::collections::VecDeque;

const LINKS: [BridgeLinkKind; 4] = [SyncWire, HybridBond, SerDes, OpticalWdm];

fn bridge(link: BridgeLinkKind, capacity: usize) -> BridgeSpec {
    BridgeSpec {
        name: format!("test_{}_{}", link.as_str(), capacity),
        word_bits: 16,
        capacity,
        link,
        src_domain: Lal2,
        dst_domain: Rtwo,
        allow_commit_horizon: false,
    }
}

fn reject(spec: &BridgeSpec) {
    let cfg = BridgePhysical::new(spec.link);
    assert!(spec.validate().is_err());
    assert!(BridgeSim::new(spec).is_err());
    assert!(emit_bridge_verilog(spec).is_err());
    assert!(emit_bridge_testbench(spec).is_err());
    assert!(emit_bridge_spice(spec, cfg).is_err());
    assert!(BridgeReport::new("", spec, cfg).is_err());
}

#[test]
fn identifiers_width_and_capacity_fail_closed() {
    let good = bridge(HybridBond, 3);
    for name in [
        "", "1fifo", "λ", "$x", "a-b", "x.y", "module", "wire", "a\n.ends",
    ] {
        reject(&BridgeSpec {
            name: name.into(),
            ..good.clone()
        });
    }
    for word_bits in [0, 33, usize::MAX] {
        reject(&BridgeSpec {
            word_bits,
            ..good.clone()
        });
    }
    for capacity in [0, 17, usize::MAX] {
        reject(&bridge(SyncWire, capacity));
    }
}

#[test]
fn all_physical_parameters_and_derived_totals_are_checked() {
    let spec = bridge(SyncWire, 2);
    let good = BridgePhysical::new(spec.link);
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -1.0, -0.0, 0.0] {
        for cfg in [
            BridgePhysical { vdd_v: x, ..good },
            BridgePhysical {
                link_ohm: x,
                ..good
            },
            BridgePhysical {
                link_cap_f: x,
                ..good
            },
            BridgePhysical {
                slot_cap_f: x,
                ..good
            },
            BridgePhysical {
                transceiver_cap_f: x,
                ..good
            },
            BridgePhysical {
                converter_cap_f: x,
                ..good
            },
        ] {
            assert!(cfg.validate().is_err());
            assert!(emit_bridge_spice(&spec, cfg).is_err());
            assert!(BridgeReport::new("", &spec, cfg).is_err());
        }
    }
    for cfg in [
        BridgePhysical {
            vdd_v: f64::MAX,
            ..good
        },
        BridgePhysical {
            vdd_v: f64::MIN_POSITIVE,
            ..good
        },
        BridgePhysical {
            slot_cap_f: f64::MAX,
            ..good
        },
        BridgePhysical {
            link_cap_f: f64::MAX,
            ..good
        },
    ] {
        assert!(emit_bridge_spice(&spec, cfg).is_err());
        assert!(BridgeReport::new("", &spec, cfg).is_err());
    }
}

#[test]
fn commit_is_an_explicit_external_dequeue() {
    let mut spec = bridge(OpticalWdm, 2);
    for enabled in [false, true] {
        spec.allow_commit_horizon = enabled;
        let mut ring = BridgeSim::new(&spec).unwrap();
        assert!(ring.commit().is_err());
        ring.send(0).unwrap();
        ring.send(11).unwrap();
        let full = ring.clone();
        if enabled {
            assert_eq!(ring.commit(), Ok(0));
            assert_eq!(ring.slots()[0], (0, 0));
            assert_eq!(ring.recv(), Ok(11));
        } else {
            assert!(ring.commit().is_err());
            assert_eq!(ring, full);
        }
        ring.check().unwrap();
        assert_eq!(
            emit_bridge_verilog(&spec).unwrap().contains("commit_en"),
            enabled
        );
        assert_eq!(
            emit_bridge_testbench(&spec).unwrap().contains("commit_en"),
            enabled
        );
    }
}

#[test]
fn every_width_and_depth_has_exact_inverses_and_atomic_stalls() {
    for capacity in [1, 2, 3, 4, 8, 16] {
        for width in [1, 2, 8, 16, 32] {
            let mask = u32::MAX >> (32 - width);
            let mut spec = bridge(SerDes, capacity);
            spec.word_bits = width;
            let mut ring = BridgeSim::new(&spec).unwrap();
            let empty = ring.clone();
            assert!(ring.recv().is_err());
            assert!(ring.unsend().is_err());
            if width < 32 {
                assert!(ring.send(mask + 1).is_err());
                assert!(ring.unrecv(mask + 1).is_err());
            }
            assert_eq!(ring, empty);
            for i in 0..capacity {
                let start = ring.clone();
                let word = mask.wrapping_sub(i as u32) & mask;
                ring.send(word).unwrap();
                assert_eq!(ring.unsend(), Ok(word));
                assert_eq!(ring, start);
                ring.send(word).unwrap();
                let filled = ring.clone();
                let front = ring.recv().unwrap();
                ring.unrecv(front).unwrap();
                assert_eq!(ring, filled);
                ring.check().unwrap();
            }
            let full = ring.clone();
            assert!(ring.send(0).is_err());
            assert!(ring.unrecv(0).is_err());
            assert_eq!(ring, full);
            for _ in 0..capacity {
                ring.unsend().unwrap();
            }
            assert_eq!(ring, empty);
        }
    }
}

#[test]
fn independent_queues_match_each_edge_and_its_inverse_across_clock_ratios() {
    for link in LINKS {
        for capacity in [1, 2, 3, 4, 8] {
            for (src, dst) in [(2, 7), (7, 3), (5, 4)] {
                let spec = bridge(link, capacity);
                let mut ring = BridgeSim::new(&spec).unwrap();
                let mut queue = VecDeque::new();
                let mut trace = Vec::new();
                for t in 0..60 {
                    let send = t % src == 0;
                    let recv = (t + 1) % dst == 0;
                    let snapshot = ring.clone();
                    if send && !recv && queue.len() < capacity {
                        ring.send(t).unwrap();
                        queue.push_back(t);
                        trace.push((snapshot, true, t));
                    } else if recv && !send && !queue.is_empty() {
                        let word = queue.pop_front().unwrap();
                        assert_eq!(ring.recv(), Ok(word));
                        trace.push((snapshot, false, word));
                    }
                    ring.check().unwrap();
                    assert_eq!(ring.count(), queue.len());
                    assert_eq!(ring.can_send(), queue.len() < capacity);
                    assert_eq!(ring.can_unrecv(), ring.can_send());
                    assert_eq!(ring.can_recv(), !queue.is_empty());
                    assert_eq!(ring.can_unsend(), ring.can_recv());
                    for i in 0..capacity {
                        let want = queue.get(i).map_or((0, 0), |&word| (word, word ^ 0xffff));
                        assert_eq!(ring.slots()[(ring.head() + i) % capacity], want);
                    }
                }
                for (snapshot, send, word) in trace.into_iter().rev() {
                    if send {
                        assert_eq!(ring.unsend(), Ok(word));
                    } else {
                        ring.unrecv(word).unwrap();
                    }
                    assert_eq!(ring, snapshot);
                }
                assert_eq!(ring, BridgeSim::new(&spec).unwrap());
            }
        }
    }
}

#[test]
fn report_escapes_arbitrary_labels_and_accounts_for_both_rails() {
    let spec = bridge(SyncWire, 3);
    let label = "A|B\n<&>\r\"\\`[x]*_~\0\t";
    let cfg = BridgePhysical {
        vdd_v: 2.0,
        slot_cap_f: 1.0,
        link_ohm: 3.0,
        link_cap_f: 5.0,
        ..BridgePhysical::new(spec.link)
    };
    let rows = [BridgeReport::new(label, &spec, cfg).unwrap()];
    let json = bridges_json(&rows);
    let md = bridges_markdown(&rows);
    assert_eq!(json, bridges_json(&rows));
    assert_eq!(md, bridges_markdown(&rows));
    for text in [&json, &md] {
        assert!(text.contains("[I] UNCALIBRATED"));
        assert!(!text.contains("-0.0") && !text.contains('\0'));
    }
    assert!(json.contains(r#""label":"A|B\n<&>\r\"\\`[x]*_~\u0000\t""#));
    assert!(json.contains(r#""storage_rails":96,"gate_equivalents":848,"area_um2":424"#));
    assert!(json.contains(r#""total_cap_f":2.56e2,"energy_j":5.12e2,"latency_s":2.4e1"#));
    assert!(md.contains("A&#124;B &lt;&amp;&gt; \"&#92;&#96;&#91;x&#93;&#42;&#95;&#126;&#0;&#9;"));
    let lines: Vec<_> = md.lines().filter(|l| l.starts_with('|')).collect();
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|l| l.matches('|').count() == 15));
}
