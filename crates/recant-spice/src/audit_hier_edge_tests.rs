#![doc = "Tier 1 hierarchical edge-case tests for cone aliasing, duplicate instances, framing errors, root resolution, and parameter syntax."]

use super::*;
use crate::asap7::Flavor;
use crate::audit::{AuditConfig, BalancePolicy, ViolationKind};
use crate::devices::{Device, Pair};
use crate::lal2::Family;
use crate::s2lal::Cell;
use crate::s2lal_gates::{Netlist, Rails};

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

fn cell_subckt(pair: &Pair, family: Family, name: &str, cell: Cell, meter: bool) -> String {
    let mut net = Netlist::new(pair, meter).of_family(family);
    cell.build(&mut net);
    let ports = match (family, cell) {
        (Family::Lal2, Cell::Buffer | Cell::Inverter) => "a0h a1h q0h q1h",
        (Family::Lal2, Cell::And | Cell::Or) => "a0h a1h b0h b1h q0h q1h",
        (Family::S2lal, Cell::Buffer | Cell::Inverter) => "a0h a0c a1h a1c q0h q0c q1h q1c",
        (Family::S2lal, Cell::And | Cell::Or) => "a0h a0c a1h a1c b0h b0c b1h b1c q0h q0c q1h q1c",
        _ => unreachable!("unsupported cell fixture"),
    };
    format!(".SUBCKT {name} {ports}\n{}.ENDS {name}\n", net.text())
}

fn lal2_buf(pair: &Pair, name: &str, phase: usize) -> String {
    let mut net = Netlist::new(pair, false).of_family(Family::Lal2);
    for l in 0..2u8 {
        net.buffer(phase, &Family::Lal2.control("a", l), &Rails::of("q", l));
    }
    format!(
        ".SUBCKT {name} a0h a1h q0h q1h\n{}.ENDS {name}\n",
        net.text()
    )
}

#[test]
fn hierarchical_lal2_and_s2lal_and_or_cells_preserve_dual_rail_cones() {
    let pair = asap7_pair(Flavor::Sram);
    for family in [Family::Lal2, Family::S2lal] {
        for cell in [Cell::And, Cell::Or] {
            let sub_name = format!("{}_{}", family.name(), cell.name());
            let sub = cell_subckt(&pair, family, &sub_name, cell, false);
            let cfg = HierConfig::for_audit(AuditConfig::for_cell(family, cell));
            let (deck, expected_fets) = match family {
                Family::Lal2 => (
                    format!(
                        "{sub}\
                         .SUBCKT mid_wrap in0h in1h c0h c1h m0h m1h\n\
                         Xleaf in0h in1h c0h c1h m0h m1h {sub_name}\n\
                         .ENDS mid_wrap\n\
                         .SUBCKT top p0h p1h r0h r1h out0h out1h alt0h alt1h\n\
                         Xdirect p0h p1h r0h r1h out0h out1h {sub_name}\n\
                         Xnested p0h p1h r0h r1h alt0h alt1h mid_wrap\n\
                         .ENDS top\n"
                    ),
                    38usize,
                ),
                Family::S2lal => (
                    format!(
                        "{sub}\
                         .SUBCKT mid_wrap in0h in0c in1h in1c c0h c0c c1h c1c m0h m0c m1h m1c\n\
                         Xleaf in0h in0c in1h in1c c0h c0c c1h c1c m0h m0c m1h m1c {sub_name}\n\
                         .ENDS mid_wrap\n\
                         .SUBCKT top p0h p0c p1h p1c r0h r0c r1h r1c \
                         out0h out0c out1h out1c alt0h alt0c alt1h alt1c\n\
                         Xdirect p0h p0c p1h p1c r0h r0c r1h r1c out0h out0c out1h out1c {sub_name}\n\
                         Xnested p0h p0c p1h p1c r0h r0c r1h r1c alt0h alt0c alt1h alt1c mid_wrap\n\
                         .ENDS top\n"
                    ),
                    60usize,
                ),
            };
            let rep = audit_hierarchical(&deck, &cfg);
            assert!(
                rep.is_clean(),
                "{} {} hierarchical failed: {rep:#?}",
                family.name(),
                cell.name()
            );
            assert_eq!(rep.stats.flattened_transistors, expected_fets);
            assert_eq!(rep.flat_report.dual_rail.len(), 2);
            let bases: Vec<&str> = rep
                .flat_report
                .dual_rail
                .iter()
                .map(|b| b.base.as_str())
                .collect();
            assert_eq!(bases, vec!["alt", "out"]);
            assert!(rep.flat_report.dual_rail.iter().all(|b| b.quad_balanced));
        }
    }

    let metered_s2_and = cell_subckt(&pair, Family::S2lal, "ms2_and", Cell::And, true);
    let metered_deck = format!(
        "{metered_s2_and}\
         .SUBCKT top u0h u0c u1h u1c v0h v0c v1h v1c z0h z0c z1h z1c\n\
         Xm u0h u0c u1h u1c v0h v0c v1h v1c z0h z0c z1h z1c ms2_and\n\
         .ENDS top\n"
    );
    let m_rep = audit_hierarchical(
        &metered_deck,
        &HierConfig::for_audit(AuditConfig::for_cell(Family::S2lal, Cell::And)),
    );
    assert!(m_rep.is_clean(), "metered s2_and failed: {m_rep:#?}");
    assert_eq!(m_rep.flat_report.dual_rail.len(), 1);
    assert_eq!(m_rep.flat_report.dual_rail[0].base, "z");

    let transitive_deck = "\
.SUBCKT leaf a0h a1h q0h q1h
M0 ph1 a0h q0h_x 0 nmos_sram L=20n nfin=1
M1 ph1 a1h q0h_x vdd pmos_sram L=20n nfin=1
M2 q0h_x a1h q0h 0 nmos_sram L=20n nfin=1
M3 q0h_x a0h q0h vdd pmos_sram L=20n nfin=1
M4 ph1 a1h q1h_x 0 nmos_sram L=20n nfin=1
M5 ph1 a0h q1h_x vdd pmos_sram L=20n nfin=1
M6 q1h_x a0h q1h 0 nmos_sram L=20n nfin=1
M7 q1h_x a1h q1h vdd pmos_sram L=20n nfin=1
.ENDS leaf
.SUBCKT mid a0h a1h m0h m1h
M0 m0h_tie a1h m0h 0 nmos_sram L=20n nfin=1
M1 m0h_tie a0h m0h vdd pmos_sram L=20n nfin=1
M2 m0h cl1 0 0 nmos_sram L=20n nfin=1
M3 m1h_tie a0h m1h 0 nmos_sram L=20n nfin=1
M4 m1h_tie a1h m1h vdd pmos_sram L=20n nfin=1
M5 m1h cl1 0 0 nmos_sram L=20n nfin=1
Xleaf a0h a1h m0h_tie m1h_tie leaf
.ENDS mid
.SUBCKT top a0h a1h res0h res1h
Xmid a0h a1h res0h res1h mid
.ENDS top
";
    let t_rep = audit_hierarchical(transitive_deck, &HierConfig::asap7_lal2());
    assert!(t_rep.is_clean(), "transitive cone alias failed: {t_rep:#?}");
    assert_eq!(t_rep.flat_report.dual_rail.len(), 1);
    assert_eq!(t_rep.flat_report.dual_rail[0].base, "res");
    assert_eq!(t_rep.flat_report.dual_rail[0].symbol0_fets, 7);
    assert_eq!(t_rep.flat_report.dual_rail[0].symbol1_fets, 7);
}

#[test]
fn rejects_duplicate_x_instance_names_in_one_scope_fail_closed() {
    let pair = asap7_pair(Flavor::Sram);
    let buf = lal2_buf(&pair, "pipe_buf", 1);
    let orphan_sub = format!(
        ".SUBCKT orphan_buf a0h a1h q0h q1h\n{}\
         Mbad q0h a0h n_orphan 0 nmos_sram L=20n nfin=1\n\
         .ENDS orphan_buf\n",
        {
            let mut n = Netlist::new(&pair, false).of_family(Family::Lal2);
            Cell::Buffer.build(&mut n);
            n.text().to_string()
        }
    );
    let dup_in_subckt = format!(
        "{orphan_sub}\
         .SUBCKT top a0h a1h b0h b1h p0h p1h q0h q1h\n\
         X1 a0h a1h p0h p1h orphan_buf\n\
         x1 b0h b1h q0h q1h orphan_buf\n\
         .ENDS top\n"
    );
    let rep = audit_hierarchical(&dup_in_subckt, &HierConfig::asap7_lal2());
    assert!(!rep.is_clean());
    assert_eq!(rep.count_hier_kind(HierViolationKind::DuplicateInstance), 1);
    assert_eq!(rep.hierarchy_violations[0].path, "x1");
    assert_eq!(rep.stats.expanded_instances, 1);
    assert_eq!(rep.stats.flattened_transistors, 9);
    assert!(
        rep.flat_report
            .violations
            .iter()
            .any(|v| v.kind == ViolationKind::FloatingNode && v.subject == "x1.n_orphan")
    );

    let dup_top = format!(
        "{buf}\
         Vdd vdd 0 0.7\n\
         Vph1 ph1 0 PWL(0 0 1n 0.7)\n\
         Vcl1 cl1 0 PWL(0 0.7 1n 0)\n\
         Va0h a0h 0 PWL(0 0.7 1n 0.7)\n\
         Va1h a1h 0 PWL(0 0 1n 0)\n\
         X1 a0h a1h p0h p1h pipe_buf\n\
         x1 a0h a1h q0h q1h pipe_buf\n\
         Cp0 p0h 0 1f\n\
         Cp1 p1h 0 1f\n"
    );
    let r_top = audit_hierarchical(&dup_top, &HierConfig::asap7_lal2());
    assert!(!r_top.is_clean());
    assert_eq!(
        r_top.count_hier_kind(HierViolationKind::DuplicateInstance),
        1
    );
    assert_eq!(r_top.stats.expanded_instances, 1);

    let same_name_diff_scopes = format!(
        "{buf}\
         .SUBCKT mid a0h a1h q0h q1h\n\
         X1 a0h a1h q0h q1h pipe_buf\n\
         .ENDS mid\n\
         .SUBCKT top a0h a1h q0h q1h\n\
         X1 a0h a1h q0h q1h mid\n\
         .ENDS top\n"
    );
    let r_ok = audit_hierarchical(&same_name_diff_scopes, &HierConfig::asap7_lal2());
    assert!(r_ok.is_clean(), "different scopes X1 failed: {r_ok:#?}");
    assert_eq!(r_ok.stats.expanded_instances, 2);
}

#[test]
fn propagates_unclosed_and_mismatched_ends_on_uninstantiated_subckts() {
    let pair = asap7_pair(Flavor::Sram);
    let good = lal2_buf(&pair, "good_buf", 1);
    let top_stim = "\
Vdd vdd 0 0.7
Vph1 ph1 0 PWL(0 0 1n 0.7)
Vcl1 cl1 0 PWL(0 0.7 1n 0)
Va0h a0h 0 PWL(0 0.7 1n 0.7)
Va1h a1h 0 PWL(0 0 1n 0)
Xtop a0h a1h q0h q1h good_buf
Cq0 q0h 0 1f
Cq1 q1h 0 1f
";

    let missing_ends_top = format!(
        "{good}{top_stim}\
         .SUBCKT unclosed_unused x0h x1h\n\
         M0 ph1 x0h x1h 0 nmos_sram L=20n nfin=1\n"
    );
    let r1 = audit_hierarchical(&missing_ends_top, &HierConfig::asap7_lal2());
    assert!(!r1.is_clean());
    assert!(r1.flat_report.violations.iter().any(|v| {
        v.kind == ViolationKind::MalformedElement
            && v.subject == "unclosed_unused"
            && v.detail.contains("missing .ends")
    }));

    let r2 = audit_hierarchical(
        &missing_ends_top,
        &HierConfig::asap7_lal2().with_root("good_buf"),
    );
    assert!(!r2.is_clean());
    assert!(r2.flat_report.violations.iter().any(|v| {
        v.kind == ViolationKind::MalformedElement
            && v.subject == "unclosed_unused"
            && v.detail.contains("missing .ends")
    }));

    let mismatched_ends = format!(
        "{good}\
         .SUBCKT bad_ends_unused x0h x1h\n\
         .ENDS wrong_name\n\
         {top_stim}"
    );
    let r3 = audit_hierarchical(&mismatched_ends, &HierConfig::asap7_lal2());
    assert!(!r3.is_clean());
    assert!(r3.flat_report.violations.iter().any(|v| {
        v.kind == ViolationKind::MalformedElement
            && v.subject == "bad_ends_unused"
            && v.detail.contains("does not match")
    }));

    let r4 = audit_hierarchical(
        &mismatched_ends,
        &HierConfig::asap7_lal2().with_root("good_buf"),
    );
    assert!(!r4.is_clean());
    assert!(r4.flat_report.violations.iter().any(|v| {
        v.kind == ViolationKind::MalformedElement
            && v.subject == "bad_ends_unused"
            && v.detail.contains("does not match")
    }));
}

#[test]
fn resolve_root_prefers_uncalled_root_and_respects_lexical_scoping() {
    let pair = asap7_pair(Flavor::Sram);
    let helper = lal2_buf(&pair, "unused_helper", 1);
    let leaf = lal2_buf(&pair, "leaf_last", 1);
    let deck = format!(
        "{helper}\
         .SUBCKT real_root a0h a1h q0h q1h\n\
         X1 a0h a1h q0h q1h leaf_last\n\
         .ENDS real_root\n\
         {leaf}"
    );
    let rep = audit_hierarchical(&deck, &HierConfig::asap7_lal2());
    assert!(rep.is_clean(), "resolve_root failed: {rep:#?}");
    assert_eq!(rep.stats.root.as_deref(), Some("real_root"));
    assert_eq!(rep.stats.expanded_instances, 1);

    let nested_shadow_deck = format!(
        ".SUBCKT outer_caller a0h a1h q0h q1h\n\
         {leaf}\
         X1 a0h a1h q0h q1h leaf_last\n\
         .ENDS outer_caller\n\
         {leaf}"
    );
    let shadow_rep = audit_hierarchical(&nested_shadow_deck, &HierConfig::asap7_lal2());
    assert!(
        shadow_rep.is_clean(),
        "lexical shadow failed: {shadow_rep:#?}"
    );
    assert_eq!(shadow_rep.stats.root.as_deref(), Some("leaf_last"));
    assert_eq!(shadow_rep.stats.expanded_instances, 0);
}

#[test]
fn rejects_duplicate_formal_ports_and_handles_spaced_params_and_uppercase_globals() {
    let pair = asap7_pair(Flavor::Sram);
    let mut net = Netlist::new(&pair, false).of_family(Family::Lal2);
    Cell::Buffer.build(&mut net);

    let dup_port_deck = format!(
        ".SUBCKT bad_ports a0h A0H q0h q1h\n{}.ENDS bad_ports\n\
         .SUBCKT top a0h a1h q0h q1h\n\
         X1 a0h a1h q0h q1h bad_ports\n\
         .ENDS top\n",
        net.text()
    );
    let r_dup = audit_hierarchical(&dup_port_deck, &HierConfig::asap7_lal2());
    assert!(!r_dup.is_clean());
    assert!(r_dup.flat_report.violations.iter().any(|v| {
        v.kind == ViolationKind::MalformedElement
            && v.detail.contains("duplicate formal port 'a0h'")
    }));

    let spaced_params_deck = format!(
        ".SUBCKT sp_buf a0h a1h q0h q1h m = 1 w = 20n\n{}.ENDS sp_buf\n\
         .SUBCKT top a0h a1h q0h q1h\n\
         X1 a0h a1h m0h m1h sp_buf PARAMS: m = 1 w = 20n\n\
         X2 m0h m1h n0h n1h sp_buf m = 1\n\
         X3 n0h n1h q0h q1h sp_buf m= 1 w =20n\n\
         .ENDS top\n",
        net.text()
    );
    let r_sp = audit_hierarchical(&spaced_params_deck, &HierConfig::asap7_lal2());
    assert!(r_sp.is_clean(), "spaced params failed: {r_sp:#?}");
    assert_eq!(r_sp.stats.expanded_instances, 3);
    assert_eq!(r_sp.stats.flattened_transistors, 24);

    let upper_global_deck = "\
.SUBCKT use_custom in_n out_n
M0 out_n in_n 0 0 nmos_sram L=20n nfin=1
M1 out_n in_n vdd vdd pmos_sram L=20n nfin=1
Rtap out_n vdd_aux 1k
.ENDS use_custom
Vdd vdd 0 0.7
Vaux vdd_aux 0 0.35
Vin in_n 0 PWL(0 0 1n 0.7)
X1 in_n out_n use_custom
Cout out_n 0 1f
";
    let mut audit_cfg = AuditConfig::asap7_lal2();
    audit_cfg.balance = BalancePolicy::Disabled;
    let mut hier_cfg = HierConfig::for_audit(audit_cfg);
    hier_cfg.global_rails.insert("VDD_AUX".to_string());
    let r_glob = audit_hierarchical(upper_global_deck, &hier_cfg);
    assert!(
        r_glob.is_clean(),
        "uppercase global_rails failed: {r_glob:#?}"
    );
}
