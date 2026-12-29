#![doc = "A-STA signoff fed by RC extracted from the routed polygons."]

use std::collections::BTreeMap;

use recant_netlist::asta::run_asta;
use recant_netlist::asta_char::{AdiabaticCharLib, ClockWaveform, TechNode};
use recant_netlist::asta_ingest::{
    lib_from_engine1_json_hybrid, lib_from_engine1_payloads, parse_engine1_char_json,
};
use recant_netlist::asta_types::{AstaConfig, AstaReport, ClockPhaseRc, ExtractedRcNetwork, NetRc};
use recant_netlist::r4lal::R4lalNetlist;

use crate::r4lal::rc::{Attach, Mesh};

#[doc = "Resistance and capacitance of one clock phase, extracted from the routed tree polygons."]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClockTreeRc {
    #[doc = "Loss-equivalent series resistance of the tree in ohms."]
    pub r_tree_ohm: f64,
    #[doc = "Tree wire capacitance in farads, without ballast."]
    pub c_tree_f: f64,
    #[doc = "Drawn MIM ballast capacitance in farads."]
    pub c_ballast_f: f64,
    #[doc = "Worst root-to-node Elmore delay in seconds."]
    pub elmore_s: f64,
    #[doc = "Coupling capacitance to anti-phase wires in farads."]
    pub c_anti_f: f64,
}

const MEASURED: [&str; 3] = [
    include_str!("../../rules/r4lal2w/engine1_tt.json"),
    include_str!("../../rules/r4lal2w/engine1_ss.json"),
    include_str!("../../rules/r4lal2w/engine1_ff.json"),
];

#[doc = "Characterization library and operating point for A-STA."]
#[derive(Clone, Debug)]
pub struct SignoffSetup {
    pub(crate) lib: AdiabaticCharLib,
    pub(crate) cfg: AstaConfig,
}

impl SignoffSetup {
    #[doc = "Built-in analytical GF180MCU estimate at the nominal operating point."]
    pub fn analytical() -> Self {
        Self {
            lib: AdiabaticCharLib::gf180_r4lal_2w(),
            cfg: AstaConfig::for_node(TechNode::Gf180Mcu5Lm9k),
        }
    }

    #[doc = "Built-in cells measured after layout on ngspice at TT 27 C, SS -40 C, and FF 125 C by `recant-rc2gds --characterize`."]
    pub fn measured() -> Result<Self, String> {
        Self::from_engine1(&MEASURED.map(str::to_string))
    }

    #[doc = "Setup from Engine 1 JSON payloads: one file overlays the analytical library; several files must cover every used cell and corner."]
    pub fn from_engine1(files: &[String]) -> Result<Self, String> {
        let node = TechNode::Gf180Mcu5Lm9k;
        let (lib, first) = match files {
            [] => return Ok(Self::analytical()),
            [one] => lib_from_engine1_json_hybrid(one)?,
            many => {
                let all = many
                    .iter()
                    .map(|j| parse_engine1_char_json(j))
                    .collect::<Result<Vec<_>, _>>()?;
                let first = all[0].clone();
                (lib_from_engine1_payloads(&all)?, first)
            }
        };
        if lib.node != node {
            return Err("Engine 1 payload does not describe GF180MCU".into());
        }
        let mut cfg = match lib.waveform {
            ClockWaveform::Trapezoid => AstaConfig::for_node(node),
            ClockWaveform::Sine => AstaConfig::for_node_sine(node),
        };
        let scale = cfg.freq_hz / first.f_clk_hz;
        cfg.freq_hz = first.f_clk_hz;
        cfg.vdd_v = first.vdd_v;
        for t in [
            &mut cfg.t_ramp_s,
            &mut cfg.t_hold_s,
            &mut cfg.t_recover_s,
            &mut cfg.min_hold_margin_s,
            &mut cfg.min_recovery_margin_s,
        ] {
            *t *= scale;
        }
        Ok(Self { lib, cfg })
    }

    pub(crate) fn run(
        &self,
        net: &R4lalNetlist,
        rc: &ExtractedRcNetwork,
    ) -> Result<AstaReport, String> {
        run_asta(net, &self.lib, rc, &self.cfg)
    }
}

fn clock_rc(m: &Mesh, root: usize) -> Result<ClockTreeRc, String> {
    let total: Vec<f64> = m.cap_f.iter().zip(&m.mim_f).map(|(a, b)| a + b).collect();
    let delay = m.solve(root, &total)?;
    let sum: f64 = total.iter().sum();
    let loss: f64 = total.iter().zip(&delay).map(|(c, d)| c * d).sum();
    Ok(ClockTreeRc {
        r_tree_ohm: loss / (sum * sum),
        c_tree_f: m.wire_cap_f(),
        c_ballast_f: m.mim_f.iter().sum(),
        elmore_s: delay.iter().copied().fold(0.0, f64::max),
        c_anti_f: 0.0,
    })
}

pub(crate) type WireMap = BTreeMap<(Option<usize>, String), (usize, bool)>;

#[doc = "Reduce extracted meshes to per-phase clock RC and worst-rail RC per logical wire."]
pub(crate) fn reduce(
    attaches: &[Attach],
    meshes: &[Mesh],
    wires: &WireMap,
) -> Result<([ClockTreeRc; 4], BTreeMap<usize, NetRc>), String> {
    let mut clocks = [ClockTreeRc::default(); 4];
    let mut seen = [false; 4];
    let mut rails: BTreeMap<(usize, bool), NetRc> = BTreeMap::new();
    for m in meshes {
        let ends: Vec<&Attach> = m.attaches.iter().map(|(k, _)| &attaches[*k]).collect();
        if let Some(i) = ends.iter().position(|a| a.inst.is_none() && a.l == 4) {
            let p: usize = ends[i].port[1..]
                .parse()
                .map_err(|_| "bad clock port name")?;
            clocks[p] = clock_rc(m, m.attaches[i].1)?;
            seen[p] = true;
            continue;
        }
        let find = |a: &Attach| wires.get(&(a.inst, a.port.clone())).copied();
        let ids: Vec<Option<(usize, bool)>> = ends.iter().map(|a| find(a)).collect();
        let [Some(a), Some(b)] = ids[..] else {
            return Err(format!("signal wire with unexpected pins {ends:?}"));
        };
        if a != b {
            return Err(format!("wires {a:?} and {b:?} are shorted"));
        }
        let (r, _) = m.two_port(m.attaches[0].1, m.attaches[1].1)?;
        let slot = rails.entry(a).or_default();
        slot.r_wire_ohm += r;
        slot.c_wire_f += m.wire_cap_f();
    }
    if seen.contains(&false) {
        return Err("a clock phase has no connected tree".into());
    }
    let mut nets: BTreeMap<usize, NetRc> = BTreeMap::new();
    for ((w, _), rc) in rails {
        let slot = nets.entry(w).or_default();
        slot.r_wire_ohm = slot.r_wire_ohm.max(rc.r_wire_ohm);
        slot.c_wire_f = slot.c_wire_f.max(rc.c_wire_f);
    }
    Ok((clocks, nets))
}

pub(crate) fn network(
    clocks: &[ClockTreeRc; 4],
    nets: &BTreeMap<usize, NetRc>,
) -> ExtractedRcNetwork {
    ExtractedRcNetwork {
        net_rc: nets.clone(),
        clock_phases: std::array::from_fn(|p| ClockPhaseRc {
            phase: p,
            r_clk_ohm: clocks[p].r_tree_ohm,
            c_clk_f: clocks[p].c_tree_f + clocks[p].c_ballast_f,
            tau_elmore_s: clocks[p].elmore_s,
            c_anti_f: clocks[p].c_anti_f,
        }),
        mim_trim: None,
        gals_links: Vec::new(),
        resonator: None,
        array_copies: 1,
    }
}
