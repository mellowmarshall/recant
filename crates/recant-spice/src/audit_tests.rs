#![doc = "Tier 1 structural audit tests on real emitted 2LAL/S2LAL SPICE decks and corrupted variants."]

use super::*;
use crate::clocks::Timing;
use crate::devices::{Device, Pair};
use crate::lal2_chain::Op;
use crate::lal2_logic::{Gate, Net, bits, waves};
use crate::lal2_ring;
use crate::s2lal_bench::{self, Setup};
use crate::s2lal_load::Fanout;

fn asap7_pair(flavor: Flavor) -> Pair {
    let (nm, pm) = flavor.models();
    Pair {
        nmos: Device {
            model: nm,
            l: 20e-9,
            nfin: 1,
        },
        pmos: Device {
            model: pm,
            l: 20e-9,
            nfin: 1,
        },
    }
}

fn bench_setup(family: Family, flavor: Flavor) -> Setup {
    Setup {
        pair: asap7_pair(flavor),
        temp: 25.0,
        gate_cap: 1.07e-16,
        fanout: Fanout::Buffer,
        family,
    }
}

#[test]
fn real_emitted_cells_and_benches_pass_cleanly() {
    let timing = Timing::new(0.7, 1e-10);
    for family in Family::ALL {
        for cell in Cell::ALL {
            let cfg = AuditConfig::for_cell(family, cell);
            let setup = bench_setup(family, Flavor::Sram);
            let mut net = Netlist::new(&setup.pair, false).of_family(family);
            cell.build(&mut net);
            let net_report = audit_netlist(&net, &cfg);
            assert!(
                net_report.is_clean(),
                "{} {} bare netlist failed: {:?}",
                family.name(),
                cell.name(),
                net_report.violations
            );
            assert_eq!(net_report.transistor_count, net.transistors());
            assert!(!net_report.dual_rail.is_empty());
            for meter in [false, true] {
                let d = s2lal_bench::deck(&setup, cell, &timing, meter, false);
                let deck_report = audit_deck(&d, &cfg);
                assert!(
                    deck_report.is_clean(),
                    "{} {} bench (meter={meter}) failed: {:?}",
                    family.name(),
                    cell.name(),
                    deck_report.violations
                );
                assert_eq!(deck_report.transistor_count, d.netlist.transistors());
                assert!(deck_report.dual_rail.iter().all(|b| b.quad_balanced));
            }
        }
    }
}

#[test]
fn real_multistage_chain_symtree_and_ring_pass_cleanly() {
    let pair = asap7_pair(Flavor::Lvt);
    let net = Net {
        inputs: ["a", "b"].map(String::from).to_vec(),
        gates: vec![
            Gate {
                name: "g".into(),
                op: Op::Xor,
                ins: vec!["a".into(), "b".into()],
            },
            Gate {
                name: "q".into(),
                op: Op::And,
                ins: vec!["g".into(), "a".into()],
            },
        ],
        outputs: vec![("q".into(), 1)],
    };
    let inputs: Vec<Vec<bool>> = (0..4).map(|x| bits(x, 2)).collect();
    let w = waves(&inputs, 2);
    let mut plain_chain = net.chain(&w);
    plain_chain.check().expect("valid chain");
    let plain_built = plain_chain.build(&pair, None);
    let plain_text = format!("{}{}", plain_built.netlist.text(), plain_built.wires);
    let mut cfg_demorgan = AuditConfig::asap7_lal2();
    cfg_demorgan.balance = BalancePolicy::AllowDeMorganDelta(1);
    let plain_rep = audit_spice(&plain_text, &cfg_demorgan);
    assert!(
        plain_rep.is_clean(),
        "plain chain: {:?}",
        plain_rep.violations
    );
    assert_eq!(
        plain_rep.transistor_count,
        plain_built.netlist.transistors()
    );

    plain_chain.symtree = true;
    let sym_built = plain_chain.build(&pair, None);
    let sym_text = format!("{}{}", sym_built.netlist.text(), sym_built.wires);
    let sym_rep = audit_spice(&sym_text, &AuditConfig::asap7_lal2());
    assert!(
        sym_rep.is_clean(),
        "symtree chain: {:?}",
        sym_rep.violations
    );
    assert!(
        sym_rep
            .dual_rail
            .iter()
            .all(|d| d.symbol0_fets == d.symbol1_fets)
    );

    let ring = lal2_ring::netlist(&pair, lal2_ring::STAGES);
    let ring_rep = audit_netlist(&ring, &AuditConfig::asap7_lal2());
    assert!(ring_rep.is_clean(), "ring: {:?}", ring_rep.violations);
    assert_eq!(ring_rep.transistor_count, ring.transistors());
}

#[test]
fn detects_floating_nodes_including_metered_decks() {
    let setup = bench_setup(Family::Lal2, Flavor::Sram);
    let timing = Timing::new(0.7, 1e-10);
    let cfg = AuditConfig::asap7_lal2();

    let mut net = Netlist::new(&setup.pair, false).of_family(Family::Lal2);
    Cell::Buffer.build(&mut net);
    let dangling = net
        .text()
        .replacen("N0 ph1 a0h q0h 0", "N0 ph1 a0h n_orphan 0", 1);
    let rep = audit_spice(&dangling, &cfg);
    assert!(
        rep.violations
            .iter()
            .any(|v| v.kind == ViolationKind::FloatingNode && v.subject == "n_orphan")
    );
    let cap_masked = format!("{dangling}Cmask n_orphan 0 1f\n");
    assert!(
        audit_spice(&cap_masked, &cfg)
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::FloatingNode && v.subject == "n_orphan")
    );

    let metered = s2lal_bench::deck(&setup, Cell::Buffer, &timing, true, false);
    let m_orphan = metered
        .text
        .replacen("Vm0s q0h m0s 0", "Vm0s n_m_orphan m0s 0", 1);
    assert!(
        audit_spice(&m_orphan, &cfg)
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::FloatingNode && v.subject == "n_m_orphan")
    );
    let m_cap_orphan = format!("{m_orphan}Cmask n_m_orphan 0 1f\n");
    assert!(
        audit_spice(&m_cap_orphan, &cfg)
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::FloatingNode && v.subject == "n_m_orphan")
    );
    let m_float_gate = metered
        .text
        .replacen("Vm0g a0h m0g 0", "Vm0g g_m_float m0g 0", 1)
        .replacen("Vm5g a0h m5g 0", "Vm5g g_m_float m5g 0", 1);
    assert!(
        audit_spice(&m_float_gate, &cfg)
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::FloatingNode && v.subject == "g_m_float")
    );
}

#[test]
fn detects_shorted_rails_kvl_loops_degenerate_fets_and_body_ties() {
    let setup = bench_setup(Family::Lal2, Flavor::Sram);
    let timing = Timing::new(0.7, 1e-10);
    let d = s2lal_bench::deck(&setup, Cell::Buffer, &timing, false, false);
    let cfg = AuditConfig::asap7_lal2();

    assert!(
        audit_spice(&format!("{}Vshort vdd 0 0\n", d.text), &cfg)
            .count_kind(ViolationKind::ShortedRails)
            >= 1
    );
    assert!(
        audit_spice(&format!("{}Rshort ph1 ph5 0\n", d.text), &cfg)
            .count_kind(ViolationKind::ShortedRails)
            >= 1
    );
    assert!(
        audit_spice(
            &d.text.replacen("N0 ph1 a0h q0h 0", "N0 ph1 a0h 0 0", 1),
            &cfg
        )
        .count_kind(ViolationKind::ShortedRails)
            >= 1
    );
    let ao = format!(
        "{}N90 ph1 vdd mid 0 nmos_sram L=2e-8 nfin=1\nN91 mid vdd 0 0 nmos_sram L=2e-8 nfin=1\n",
        d.text
    );
    assert!(audit_spice(&ao, &cfg).count_kind(ViolationKind::ShortedRails) >= 1);
    assert!(
        audit_spice(&format!("{}Vdup ph1 0 0.7\n", d.text), &cfg)
            .count_kind(ViolationKind::ShortedRails)
            >= 1
    );

    let self_v = format!("{}Vself n_self n_self 0.7\n", d.text);
    assert!(
        audit_spice(&self_v, &cfg)
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::ShortedRails && v.subject == "Vself")
    );
    let zero_r_self = format!("{}Vloop n_a n_b 0.7\nRzero n_a n_b 0\n", d.text);
    assert!(
        audit_spice(&zero_r_self, &cfg)
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::ShortedRails && v.subject == "Vloop")
    );
    let kvl3 = format!(
        "{}Vk1 k_a k_b 0.3\nVk2 k_b k_c 0.4\nVk3 k_c k_a 0.7\n",
        d.text
    );
    assert!(
        audit_spice(&kvl3, &cfg)
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::ShortedRails && v.subject == "Vk3")
    );

    let degen = d.text.replacen("N0 ph1 a0h q0h 0", "N0 q0h a0h q0h 0", 1);
    assert_eq!(
        audit_spice(&degen, &cfg).count_kind(ViolationKind::DegenerateTransistor),
        1
    );
    let metered = s2lal_bench::deck(&setup, Cell::Buffer, &timing, true, false);
    let degen_m = metered.text.replacen("Vm0d ph1 m0d 0", "Vm0d q0h m0d 0", 1);
    assert_eq!(
        audit_spice(&degen_m, &cfg).count_kind(ViolationKind::DegenerateTransistor),
        1
    );
    let bad_body = d.text.replacen(
        "N0 ph1 a0h q0h 0 nmos_sram",
        "N0 ph1 a0h q0h vdd nmos_sram",
        1,
    );
    assert_eq!(
        audit_spice(&bad_body, &cfg).count_kind(ViolationKind::InvalidBodyTie),
        1
    );
}

#[test]
fn detects_dual_rail_imbalance_multiset_sizing_and_clk_signals() {
    let pair = asap7_pair(Flavor::Slvt);
    let mut lal2 = Netlist::new(&pair, false).of_family(Family::Lal2);
    Cell::Buffer.build(&mut lal2);
    let cfg_lal2 = AuditConfig::asap7_lal2();

    let dropped: String = lal2
        .text()
        .lines()
        .filter(|l| !l.starts_with("N7 "))
        .map(|l| format!("{l}\n"))
        .collect();
    let rep_imb = audit_spice(&dropped, &cfg_lal2);
    assert_eq!(rep_imb.count_kind(ViolationKind::DualRailImbalance), 1);
    assert_eq!(
        (
            rep_imb.dual_rail[0].symbol0_fets,
            rep_imb.dual_rail[0].symbol1_fets
        ),
        (4, 3)
    );

    let asym = lal2.text().replacen(
        "N4 ph1 a1h q1h 0 nmos_slvt L=2e-8 nfin=1",
        "N4 ph1 a1h q1h 0 nmos_slvt L=2e-8 nfin=2",
        1,
    );
    assert!(audit_spice(&asym, &cfg_lal2).count_kind(ViolationKind::SizingAsymmetry) >= 1);

    let multiset_swap = "\
.subckt lal2_par a0h a1h b0h b1h q0h q1h ph1 cl1 vss vdd
M0 ph1 a0h q0h vss nmos_slvt L=20n nfin=1
M1 ph1 b0h q0h vss nmos_slvt L=20n nfin=1
M2 ph1 a1h q0h vss nmos_slvt L=20n nfin=2
M3 ph1 a1h q0h vdd pmos_slvt L=20n nfin=1
M4 ph1 b1h q0h vdd pmos_slvt L=20n nfin=2
M5 ph1 a0h q0h vdd pmos_slvt L=20n nfin=2
M6 q0h cl1 vss vss nmos_slvt L=20n nfin=1
M7 ph1 a1h q1h vss nmos_slvt L=20n nfin=1
M8 ph1 b1h q1h vss nmos_slvt L=20n nfin=1
M9 ph1 a0h q1h vss nmos_slvt L=20n nfin=2
M10 ph1 a0h q1h vdd pmos_slvt L=20n nfin=1
M11 ph1 b0h q1h vdd pmos_slvt L=20n nfin=2
M12 ph1 a1h q1h vdd pmos_slvt L=20n nfin=2
M13 q1h cl1 vss vss nmos_slvt L=20n nfin=1
.ends
";
    assert!(audit_spice(multiset_swap, &cfg_lal2).count_kind(ViolationKind::SizingAsymmetry) >= 2);

    let mut s2 = Netlist::new(&pair, false).of_family(Family::S2lal);
    Cell::Buffer.build(&mut s2);
    let s2_drop: String = s2
        .text()
        .lines()
        .filter(|l| !l.starts_with("N3 "))
        .map(|l| format!("{l}\n"))
        .collect();
    let rep_s2 = audit_spice(&s2_drop, &AuditConfig::asap7_s2lal());
    assert!(
        rep_s2.count_kind(ViolationKind::DualRailImbalance) >= 1
            && !rep_s2.dual_rail[0].quad_balanced
    );

    let clk_dual = "\
.subckt lal2_clk_sig a0h a1h clk0h clk1h ph1 cl1 vss vdd ; inline comment
M0 ph1 a0h clk0h vss nfet_custom L=20n W=27n $ multi word inline comment
M1 ph1 a1h clk0h vdd pfet_custom L=20n W=27n
M2 clk0h a1h vss vss nfet_custom L=20n W=27n
M3 clk0h cl1 vss vss nfet_custom L=20n W=27n
M4 ph1 a1h clk1h vss nfet_custom L=20n W=27n
M5 ph1 a0h clk1h vdd pfet_custom L=20n W=27n
M6 clk1h a0h vss vss nfet_custom L=20n W=27n
M7 clk1h cl1 vss vss nfet_custom L=20n W=27n
.ends
";
    let mut custom_cfg = AuditConfig::asap7_lal2();
    custom_cfg.pdk.allowed_models = vec!["nfet_custom".into(), "pfet_custom".into()];
    let clk_rep = audit_spice(clk_dual, &custom_cfg);
    assert!(
        clk_rep.is_clean(),
        "clk dual-rail: {:?}",
        clk_rep.violations
    );
    assert_eq!(clk_rep.dual_rail.len(), 1);
    assert_eq!(clk_rep.dual_rail[0].base, "clk");
}

#[test]
fn audits_all_subckts_top_level_stimulus_and_malformed_lines() {
    let cfg = AuditConfig::asap7_lal2();
    let good_sub = "\
.subckt good_buf a0h a1h q0h q1h ph1 cl1 vss vdd
M0 ph1 a0h q0h vss nmos_sram L=20n W=27n
M1 ph1 a1h q0h vdd pmos_sram L=20n W=27n
M2 q0h a1h vss vss nmos_sram L=20n W=27n
M3 q0h cl1 vss vss nmos_sram L=20n W=27n
M4 ph1 a1h q1h vss nmos_sram L=20n W=27n
M5 ph1 a0h q1h vdd pmos_sram L=20n W=27n
M6 q1h a0h vss vss nmos_sram L=20n W=27n
M7 q1h cl1 vss vss nmos_sram L=20n W=27n
.ends
";
    let bad_first = format!(
        ".subckt bad_first a0h a1h q0h q1h ph1 cl1 vss vdd\n\
         M0 q0h a0h q0h vss nmos_sram L=20n W=27n\n.ends\n{good_sub}"
    );
    let rep_multi = audit_spice(&bad_first, &cfg);
    assert!(
        rep_multi
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::DegenerateTransistor
                && v.subject.starts_with("bad_first::"))
    );

    let tb_clean = format!(
        "{good_sub}Vdd vdd 0 0.7\nVph1 ph1 0 PWL(0 0 1n 0.7)\nVcl1 cl1 0 PWL(0 0.7 1n 0)\n\
         Va0h a0h 0 PWL(0 0.7 1n 0.7)\nVa1h a1h 0 PWL(0 0 1n 0)\n\
         X0 a0h a1h q0h q1h ph1 cl1 0 vdd good_buf\nCq0h q0h 0 1f\nCq1h q1h 0 1f\n"
    );
    let rep_tb = audit_spice(&tb_clean, &cfg);
    assert!(rep_tb.is_clean(), "tb_clean: {:?}", rep_tb.violations);

    let tb_bad_top = format!("{tb_clean}Vshort vdd 0 0\n");
    assert!(audit_spice(&tb_bad_top, &cfg).count_kind(ViolationKind::ShortedRails) >= 1);

    let malformed_deck = "\
.subckt outer a0h
.subckt inner b0h
M0 b0h b0h b0h vss nmos_sram L=20n W=27n
.ends
Vbad x 0 nan
Rneg a b -5
Ctrunc a b
Ltrunc a b
Xtrunc only_one
";
    let rep_mal = audit_spice(malformed_deck, &cfg);
    assert!(rep_mal.count_kind(ViolationKind::MalformedElement) >= 6);
    assert!(rep_mal.count_kind(ViolationKind::DegenerateTransistor) >= 1);
}

#[test]
fn detects_pdk_bounds_nan_rules_and_passes_pex_fixture() {
    let pair = asap7_pair(Flavor::Rvt);
    let mut net = Netlist::new(&pair, false).of_family(Family::Lal2);
    Cell::Buffer.build(&mut net);
    let cfg = AuditConfig::asap7_lal2();

    assert!(
        audit_spice(&net.text().replacen("L=2e-8", "L=14e-9", 1), &cfg)
            .count_kind(ViolationKind::DeviceBounds)
            >= 1
    );
    assert!(
        audit_spice(&net.text().replacen("nfin=1", "nfin=0", 1), &cfg)
            .count_kind(ViolationKind::DeviceBounds)
            >= 1
    );
    assert!(
        audit_spice(&net.text().replacen("nfin=1", "nfin=32", 1), &cfg)
            .count_kind(ViolationKind::DeviceBounds)
            >= 1
    );
    assert!(
        audit_spice(&net.text().replacen("nmos_rvt", "nmos_unknown", 1), &cfg)
            .count_kind(ViolationKind::DeviceBounds)
            >= 1
    );

    let mut bad_pdk = AuditConfig::asap7_lal2();
    bad_pdk.pdk.width_per_fin_m = f64::NAN;
    bad_pdk.pdk.min_l_m = -1.0;
    assert!(audit_netlist(&net, &bad_pdk).count_kind(ViolationKind::DeviceBounds) >= 2);

    let raw = include_str!("../tests/data/invx1_lvt_pex.sp");
    let mut pex_cfg = AuditConfig::asap7_lal2();
    pex_cfg.balance = BalancePolicy::Disabled;
    let rep = audit_spice(raw, &pex_cfg);
    assert!(rep.is_clean(), "INVx1 PEX: {:?}", rep.violations);
    assert_eq!(rep.subcircuit.as_deref(), Some("INVx1_ASAP7_75t_L"));
    assert_eq!(rep.transistor_count, 2);
}
