#![doc = "Tier 1 hierarchical `.SUBCKT` / `X...` 2LAL/S2LAL SPICE audit tests."]

use super::*;
use crate::asap7::Flavor;
use crate::audit::{AuditConfig, BalancePolicy, ViolationKind};
use crate::devices::{Device, Pair};
use crate::lal2::Family;
use crate::lal2_ring;
use crate::lal2_symtree;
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

fn lal2_stage_subckt(pair: &Pair, name: &str, phase: usize, invert: bool, meter: bool) -> String {
    let mut net = Netlist::new(pair, meter).of_family(Family::Lal2);
    for l in 0..2u8 {
        let src = if invert { 1 - l } else { l };
        net.buffer(phase, &Family::Lal2.control("a", src), &Rails::of("q", l));
    }
    format!(
        ".SUBCKT {name} a0h a1h q0h q1h\n{}.ENDS {name}\n",
        net.text()
    )
}

fn s2lal_cell_subckt(pair: &Pair, name: &str, cell: Cell, meter: bool) -> String {
    let mut net = Netlist::new(pair, meter).of_family(Family::S2lal);
    cell.build(&mut net);
    let ports = match cell {
        Cell::Buffer | Cell::Inverter => "a0h a0c a1h a1c q0h q0c q1h q1c",
        Cell::Latch => "a0h a0c a1h a1c r0h r0c r1h r1c q0h q0c q1h q1c",
        Cell::Cswap => {
            "c0h c0c c1h c1c a0h a0c a1h a1c b0h b0c b1h b1c co0h co0c co1h co1c ao0h ao0c ao1h ao1c bo0h bo0c bo1h bo1c"
        }
        Cell::And | Cell::Or => "a0h a0c a1h a1c b0h b0c b1h b1c q0h q0c q1h q1c",
    };
    format!(".subckt {name} {ports}\n{}.ends\n", net.text())
}

#[test]
fn real_multistage_lal2_and_s2lal_hierarchies_pass_cleanly() {
    let pair = asap7_pair(Flavor::Sram);
    let buf1 = lal2_stage_subckt(&pair, "LAL2_BUF_P1", 1, false, false);
    let inv2 = lal2_stage_subckt(&pair, "LAL2_INV_P2", 2, true, false);
    let mut sym_net = Netlist::new(&pair, false).of_family(Family::Lal2);
    lal2_symtree::xor(&mut sym_net, 3, "a", "b", "q");
    let sym_sub = format!(
        ".SUBCKT lal2_sym_xor a0h a1h b0h b1h q0h q1h\n{}.ENDS lal2_sym_xor\n",
        sym_net.text()
    );
    let chain_deck = format!(
        "* Multi-stage 2LAL hierarchical chain with comments & continuations\n\
         {buf1}{inv2}{sym_sub}\
         .SUBCKT two_stage_pipe in0h in1h out0h out1h ; inline comment\n\
         Xbuf1 in0h in1h mid0h mid1h\n\
         + lal2_buf_p1 params: m=1\n\
         Xinv2 mid0h mid1h out0h out1h LAL2_INV_P2 $ trailing comment\n\
         .ENDS two_stage_pipe\n\
         .SUBCKT top_pipe x0h x1h y0h y1h z0h z1h\n\
         Xpa x0h x1h p0h p1h two_stage_pipe\n\
         Xpb y0h y1h q0h q1h two_stage_pipe\n\
         Xxor p0h p1h q0h q1h z0h z1h lal2_sym_xor\n\
         .ENDS top_pipe\n"
    );
    let rep = audit_hierarchical(&chain_deck, &HierConfig::asap7_lal2());
    assert!(rep.is_clean(), "lal2 hierarchy failed: {rep:#?}");
    assert_eq!(rep.stats.root.as_deref(), Some("top_pipe"));
    assert_eq!(rep.stats.defined_subcircuits, 5);
    assert_eq!(rep.stats.expanded_instances, 7);
    assert_eq!(rep.stats.max_depth_reached, 2);
    assert_eq!(rep.stats.flattened_transistors, 8 + 8 + 8 + 8 + 30);
    assert!(!rep.stats.aborted_by_limit);
    assert!(
        rep.flat_report
            .dual_rail
            .iter()
            .all(|b| b.symbol0_fets == b.symbol1_fets)
    );

    let s2_pair = asap7_pair(Flavor::Slvt);
    let s2_buf = s2lal_cell_subckt(&s2_pair, "s2_buf", Cell::Buffer, false);
    let s2_inv = s2lal_cell_subckt(&s2_pair, "s2_inv", Cell::Inverter, false);
    let s2_latch = s2lal_cell_subckt(&s2_pair, "s2_latch", Cell::Latch, false);
    let s2_cswap = s2lal_cell_subckt(&s2_pair, "s2_cswap", Cell::Cswap, false);
    let s2_deck = format!(
        "{s2_buf}{s2_inv}{s2_latch}{s2_cswap}\
         .SUBCKT s2_top a0h a0c a1h a1c r0h r0c r1h r1c b0h b0c b1h b1c \
         co0h co0c co1h co1c ao0h ao0c ao1h ao1c bo0h bo0c bo1h bo1c\n\
         X1 a0h a0c a1h a1c m0h m0c m1h m1c s2_buf\n\
         X2 m0h m0c m1h m1c n0h n0c n1h n1c s2_inv\n\
         X3 n0h n0c n1h n1c r0h r0c r1h r1c l0h l0c l1h l1c s2_latch\n\
         X4 l0h l0c l1h l1c n0h n0c n1h n1c b0h b0c b1h b1c \
         co0h co0c co1h co1c ao0h ao0c ao1h ao1c bo0h bo0c bo1h bo1c s2_cswap\n\
         .ENDS s2_top\n"
    );
    let s2_rep = audit_hierarchical(&s2_deck, &HierConfig::asap7_s2lal());
    assert!(s2_rep.is_clean(), "s2lal hierarchy failed: {s2_rep:#?}");
    assert_eq!(s2_rep.stats.expanded_instances, 4);
    assert_eq!(s2_rep.stats.max_depth_reached, 1);
    assert_eq!(s2_rep.stats.flattened_transistors, 12 + 12 + 40 + 156);
    assert!(s2_rep.flat_report.dual_rail.iter().all(|b| b.quad_balanced));
    assert!(
        !s2_rep
            .flat_report
            .dual_rail
            .iter()
            .any(|b| b.base == "x4.ao" || b.base == "x4.bo")
    );

    let ring_net = lal2_ring::netlist(&pair, lal2_ring::STAGES);
    let ring_deck = format!(
        ".SUBCKT ring_core in0h in1h out0h out1h\n\
         {buf1}\
         Xpad in0h in1h out0h out1h LAL2_BUF_P1\n\
         .ENDS ring_core\n\
         .SUBCKT ring_wrap wa wab wb wbb w0h w1h z0h z1h\n\
         {}\
         Xsub w0h w1h z0h z1h ring_core\n\
         .ENDS ring_wrap\n",
        ring_net.text()
    );
    let ring_cfg = HierConfig::asap7_lal2().with_root("ring_wrap");
    let ring_rep = audit_hierarchical(&ring_deck, &ring_cfg);
    assert!(ring_rep.is_clean(), "ring wrapper failed: {ring_rep:#?}");
    assert_eq!(
        ring_rep.stats.flattened_transistors,
        ring_net.transistors() + 8
    );
}

#[test]
fn metered_hierarchy_and_lexical_nested_subckts_work_end_to_end() {
    let pair = asap7_pair(Flavor::Lvt);
    let m_buf = lal2_stage_subckt(&pair, "metered_buf", 1, false, true);
    let m_inv = lal2_stage_subckt(&pair, "metered_inv", 2, true, true);
    let clean_deck = format!(
        ".GLOBAL phi0 phi1 phi2 phi3 phi4 phi5 phi6 phi7\n\
         .SUBCKT outer_stage a0h a1h q0h q1h\n\
         {m_buf}{m_inv}\
         Xbuf0h_1 a0h a1h mid0h mid1h metered_buf\n\
         Xinv1h_2 mid0h mid1h q0h q1h metered_inv\n\
         .ENDS outer_stage\n\
         Vdd vdd 0 0.7\n\
         Vph1 ph1 0 PWL(0 0 1n 0.7)\n\
         Vph2 ph2 0 PWL(0 0 1n 0.7)\n\
         Vcl1 cl1 0 PWL(0 0.7 1n 0)\n\
         Vcl2 cl2 0 PWL(0 0.7 1n 0)\n\
         Va0h a0h 0 PWL(0 0.7 1n 0.7)\n\
         Va1h a1h 0 PWL(0 0 1n 0)\n\
         Xtop a0h a1h q0h q1h outer_stage\n\
         Cq0h q0h 0 1f\n\
         Cq1h q1h 0 1f\n"
    );
    let rep = audit_hierarchical(&clean_deck, &HierConfig::asap7_lal2());
    assert!(rep.is_clean(), "metered hierarchy failed: {rep:#?}");
    assert_eq!(rep.stats.expanded_instances, 3);
    assert_eq!(rep.stats.max_depth_reached, 2);
    assert_eq!(rep.stats.flattened_transistors, 16);
    assert!(
        !rep.flat_report
            .dual_rail
            .iter()
            .any(|b| b.base.starts_with("xtop.xbuf"))
    );

    let broken_meter = clean_deck.replacen("Vm0s q0h m0s 0", "Vm0s n_meter_orphan m0s 0", 1);
    let bad_rep = audit_hierarchical(&broken_meter, &HierConfig::asap7_lal2());
    assert!(!bad_rep.is_clean());
    assert!(bad_rep.flat_report.violations.iter().any(|v| {
        v.kind == ViolationKind::FloatingNode && v.subject == "xtop.xbuf0h_1.n_meter_orphan"
    }));
}

#[test]
fn detects_undefined_duplicate_arity_and_missing_root_violations() {
    let pair = asap7_pair(Flavor::Sram);
    let buf = lal2_stage_subckt(&pair, "buf_cell", 1, false, false);

    let undef = format!(
        "{buf}\
         .SUBCKT top a0h a1h q0h q1h\n\
         X1 a0h a1h q0h q1h no_such_cell\n\
         .ENDS top\n"
    );
    let r_undef = audit_hierarchical(&undef, &HierConfig::asap7_lal2());
    assert!(!r_undef.is_clean());
    assert_eq!(
        r_undef.count_hier_kind(HierViolationKind::UndefinedSubcircuit),
        1
    );
    assert_eq!(r_undef.hierarchy_violations[0].path, "x1");

    let dup = format!(
        "{buf}\
         .SUBCKT BUF_CELL a0h a1h q0h q1h\n\
         .ENDS BUF_CELL\n\
         .SUBCKT top a0h a1h q0h q1h\n\
         X1 a0h a1h q0h q1h buf_cell\n\
         .ENDS top\n"
    );
    let r_dup = audit_hierarchical(&dup, &HierConfig::asap7_lal2());
    assert!(!r_dup.is_clean());
    assert_eq!(
        r_dup.count_hier_kind(HierViolationKind::DuplicateSubcircuit),
        1
    );

    let arity = format!(
        "{buf}\
         .SUBCKT top a0h a1h q0h q1h\n\
         Xfew a0h a1h q0h buf_cell\n\
         Xmany a0h a1h q0h q1h extra_n buf_cell\n\
         .ENDS top\n"
    );
    let r_arity = audit_hierarchical(&arity, &HierConfig::asap7_lal2());
    assert!(!r_arity.is_clean());
    assert_eq!(
        r_arity.count_hier_kind(HierViolationKind::PortArityMismatch),
        2
    );

    let r_miss_root = audit_hierarchical(
        &buf,
        &HierConfig::asap7_lal2().with_root("nonexistent_root"),
    );
    assert!(!r_miss_root.is_clean());
    assert_eq!(
        r_miss_root.count_hier_kind(HierViolationKind::MissingRootSubcircuit),
        1
    );
}

#[test]
fn detects_direct_and_mutual_recursion_cycles_without_overflow() {
    let self_rec = "\
.SUBCKT self_loop a0h a1h q0h q1h
Xself a0h a1h q0h q1h self_loop
.ENDS self_loop
";
    let r_self = audit_hierarchical(self_rec, &HierConfig::asap7_lal2());
    assert!(!r_self.is_clean());
    assert_eq!(r_self.count_hier_kind(HierViolationKind::RecursionCycle), 1);
    assert!(
        r_self.hierarchy_violations[0]
            .detail
            .contains("self_loop -> self_loop")
    );
    assert!(!r_self.stats.aborted_by_limit);

    let mutual_rec = "\
.SUBCKT alpha a b
Xb a b beta
.ENDS alpha
.SUBCKT beta a b
Xc a b gamma
.ENDS beta
.SUBCKT gamma a b
Xa a b alpha
.ENDS gamma
Xtop n0 n1 alpha
";
    let r_mut = audit_hierarchical(mutual_rec, &HierConfig::asap7_lal2());
    assert!(!r_mut.is_clean());
    assert_eq!(r_mut.count_hier_kind(HierViolationKind::RecursionCycle), 1);
    assert!(
        r_mut.hierarchy_violations[0]
            .detail
            .contains("alpha -> beta -> gamma -> alpha")
    );
}

#[test]
fn enforces_depth_instance_device_and_zero_flattening_limits_fail_closed() {
    let pair = asap7_pair(Flavor::Sram);
    let leaf = lal2_stage_subckt(&pair, "leaf_buf", 1, false, false);
    let mut tree = leaf;
    for lvl in 0..20usize {
        let child = if lvl == 0 {
            "leaf_buf".to_string()
        } else {
            format!("lvl_{}", lvl - 1)
        };
        tree.push_str(&format!(
            ".SUBCKT lvl_{lvl} a0h a1h q0h q1h\n\
             Xa a0h a1h m0h m1h {child}\n\
             Xb m0h m1h q0h q1h {child}\n\
             .ENDS lvl_{lvl}\n"
        ));
    }
    tree.push_str("Xroot in0h in1h out0h out1h lvl_19\n");

    let depth_cfg = HierConfig::asap7_lal2().with_limits(HierLimits {
        max_depth: 3,
        max_instances: 1000,
        max_flattened_devices: 100_000,
    });
    let r_depth = audit_hierarchical(&tree, &depth_cfg);
    assert!(!r_depth.is_clean());
    assert!(r_depth.stats.aborted_by_limit);
    assert_eq!(
        r_depth.count_hier_kind(HierViolationKind::DepthLimitExceeded),
        1
    );
    assert!(r_depth.stats.max_depth_reached <= 3);
    assert_eq!(r_depth.count_flat_kind(ViolationKind::FloatingNode), 0);
    assert_eq!(r_depth.count_flat_kind(ViolationKind::DualRailImbalance), 0);

    let inst_cfg = HierConfig::asap7_lal2().with_limits(HierLimits {
        max_depth: 32,
        max_instances: 12,
        max_flattened_devices: 100_000,
    });
    let r_inst = audit_hierarchical(&tree, &inst_cfg);
    assert!(!r_inst.is_clean());
    assert!(r_inst.stats.aborted_by_limit);
    assert_eq!(
        r_inst.count_hier_kind(HierViolationKind::InstanceLimitExceeded),
        1
    );
    assert_eq!(r_inst.stats.expanded_instances, 12);

    let dev_cfg = HierConfig::asap7_lal2().with_limits(HierLimits {
        max_depth: 32,
        max_instances: 1000,
        max_flattened_devices: 10,
    });
    let r_dev = audit_hierarchical(&tree, &dev_cfg);
    assert!(!r_dev.is_clean());
    assert!(r_dev.stats.aborted_by_limit);
    assert_eq!(
        r_dev.count_hier_kind(HierViolationKind::DeviceLimitExceeded),
        1
    );
    assert_eq!(r_dev.stats.flattened_devices, 10);
    assert_eq!(r_dev.count_flat_kind(ViolationKind::FloatingNode), 0);
    assert_eq!(r_dev.count_flat_kind(ViolationKind::DualRailImbalance), 0);

    let zero_cfg = HierConfig::asap7_lal2().with_limits(HierLimits {
        max_depth: 0,
        max_instances: 10,
        max_flattened_devices: 10,
    });
    let r_zero = audit_hierarchical(&tree, &zero_cfg);
    assert!(!r_zero.is_clean());
    assert!(r_zero.stats.aborted_by_limit);
    assert_eq!(r_zero.count_hier_kind(HierViolationKind::InvalidLimits), 1);
}

#[test]
fn propagates_nested_floating_shorted_and_dual_rail_violations() {
    let pair = asap7_pair(Flavor::Sram);
    let mut bad_float_net = Netlist::new(&pair, false).of_family(Family::Lal2);
    Cell::Buffer.build(&mut bad_float_net);
    let float_body =
        bad_float_net
            .text()
            .replacen("N0 ph1 a0h q0h 0", "N0 ph1 a0h n_dangling 0", 1);
    let float_deck = format!(
        ".SUBCKT bad_buf a0h a1h q0h q1h\n\
         {float_body}\
         Cmask n_dangling 0 1f\n\
         .ENDS bad_buf\n\
         .SUBCKT mid a0h a1h q0h q1h\n\
         Xleaf a0h a1h q0h q1h bad_buf\n\
         .ENDS mid\n\
         .SUBCKT top a0h a1h q0h q1h\n\
         X1 a0h a1h q0h q1h mid\n\
         .ENDS top\n"
    );
    let r_float = audit_hierarchical(&float_deck, &HierConfig::asap7_lal2());
    assert!(!r_float.is_clean());
    assert!(
        r_float.flat_report.violations.iter().any(|v| {
            v.kind == ViolationKind::FloatingNode && v.subject == "x1.xleaf.n_dangling"
        })
    );

    let short_deck = "\
.SUBCKT bad_clk a0h a1h q0h q1h
M0 ph1 a0h q0h 0 nmos_sram L=20n nfin=1
M1 ph1 a1h q0h vdd pmos_sram L=20n nfin=1
M2 q0h a1h 0 0 nmos_sram L=20n nfin=1
M3 q0h cl1 0 0 nmos_sram L=20n nfin=1
M4 ph1 a1h q1h 0 nmos_sram L=20n nfin=1
M5 ph1 a0h q1h vdd pmos_sram L=20n nfin=1
M6 q1h a0h 0 0 nmos_sram L=20n nfin=1
M7 q1h cl1 0 0 nmos_sram L=20n nfin=1
Vbad_short ph1 ph5 0
.ENDS bad_clk
.SUBCKT top a0h a1h q0h q1h
Xs a0h a1h q0h q1h bad_clk
.ENDS top
";
    let r_short = audit_hierarchical(short_deck, &HierConfig::asap7_lal2());
    assert!(!r_short.is_clean());
    assert!(r_short.count_flat_kind(ViolationKind::ShortedRails) >= 1);

    let mut s2_net = Netlist::new(&pair, false).of_family(Family::S2lal);
    Cell::Buffer.build(&mut s2_net);
    let dropped_s2: String = s2_net
        .text()
        .lines()
        .filter(|l| !l.starts_with("N3 "))
        .map(|l| format!("{l}\n"))
        .collect();
    let imbal_deck = format!(
        ".SUBCKT broken_s2 a0h a0c a1h a1c q0h q0c q1h q1c\n{dropped_s2}.ENDS broken_s2\n\
         .SUBCKT top a0h a0c a1h a1c q0h q0c q1h q1c\n\
         X1 a0h a0c a1h a1c q0h q0c q1h q1c broken_s2\n\
         .ENDS top\n"
    );
    let r_imbal = audit_hierarchical(&imbal_deck, &HierConfig::asap7_s2lal());
    assert!(!r_imbal.is_clean());
    assert!(r_imbal.count_flat_kind(ViolationKind::DualRailImbalance) >= 1);
    assert!(r_imbal.into_result().is_err());

    let port_override = "\
.SUBCKT custom_rails in_n out_n vdd
M0 out_n in_n 0 0 nmos_sram L=20n nfin=1
M1 out_n in_n vdd vdd pmos_sram L=20n nfin=1
.ENDS custom_rails
.SUBCKT top in_n out_n
Xbad in_n out_n 0 custom_rails
.ENDS top
";
    let mut cmos_cfg = AuditConfig::asap7_lal2();
    cmos_cfg.balance = BalancePolicy::Disabled;
    let r_port = audit_hierarchical(port_override, &HierConfig::for_audit(cmos_cfg));
    assert!(!r_port.is_clean());
    assert_eq!(r_port.count_flat_kind(ViolationKind::InvalidBodyTie), 1);
}
