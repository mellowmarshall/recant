#![doc = "Post-route hierarchical SPICE from extracted transistors, cell wiring, and top-level RC."]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use recant_netlist::r4lal::{R4lalCellKind, R4lalNetlist};
use recant_netlist::r4lal_spice::wire_port_bases;

use crate::r4lal::core::Core;
use crate::r4lal::library::{CellLibrary, LibCell};
use crate::r4lal::rc::{Attach, Mesh};
use crate::r4lal::tech::Tech;

const MIN_CAP_F: f64 = 1e-21;
const PIN_LOAD_F_PER_FET: f64 = 1.0e-15;

#[doc = "Clock wiring in the emitted netlist."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockView {
    #[doc = "Every extracted resistor, reduced exactly to the clock pins."]
    Mesh,
    #[doc = "Elmore-matched star without coupling between pins, for long transients."]
    Star,
}

fn emit_cell(out: &mut String, t: &Tech, role: &str, c: &LibCell) {
    let mut names: Vec<String> = c.graph.nets.iter().map(|n| format!("i_{n}")).collect();
    for (port, &n) in &c.port_net {
        names[n].clone_from(port);
    }
    let _ = writeln!(out, ".subckt {role} {}", c.canonical_ports.join(" "));
    let um = t.rules.um(1);
    for (k, (f, j)) in c.graph.fets.iter().zip(&c.junctions).enumerate() {
        let model = if f.pmos { "pmos_3p3" } else { "nmos_3p3" };
        let _ = writeln!(
            out,
            "M{k} {} {} {} {} {model} w={:.3}u l={:.3}u ad={:.5}p as={:.5}p pd={:.4}u ps={:.4}u",
            names[f.d],
            names[f.g],
            names[f.s],
            names[f.b],
            f.w_nm as f64 * 1e-3,
            f.l_nm as f64 * 1e-3,
            j[0].area_du2 * um * um,
            j[1].area_du2 * um * um,
            j[0].perim_du * um,
            j[1].perim_du * um
        );
    }
    for (n, &cap) in c.net_cap_f.iter().enumerate() {
        if cap > MIN_CAP_F && names[n] != "vss" && names[n] != "vdd" {
            let _ = writeln!(out, "C{n} {} vss {cap:.5e}", names[n]);
        }
    }
    let _ = writeln!(out, ".ends {role}\n");
}

#[doc = "Extracted transistor-level subcircuits of every stage cell and the keeper."]
pub(crate) fn emit_library(lib: &CellLibrary) -> String {
    let mut out = String::new();
    for (role, c) in lib.cells.iter().filter(|(_, c)| !c.graph.fets.is_empty()) {
        emit_cell(&mut out, &lib.tech, role, c);
    }
    out
}

fn access_name(core: &Core, a: &Attach) -> String {
    match a.inst {
        Some(i) => format!("{}_{}", core.placed.insts[i].name, a.port),
        None => a.port.clone(),
    }
}

struct Wires {
    text: String,
    nodes: BTreeMap<String, String>,
}

impl Wires {
    fn cap(&mut self, tag: &str, node: &str, f: f64) {
        if f > MIN_CAP_F {
            let _ = writeln!(self.text, "C{tag} {node} vss {f:.5e}");
        }
    }

    fn signal(&mut self, k: usize, m: &Mesh, ends: [String; 2]) -> Result<(), String> {
        let (r, far) = m.two_port(m.attaches[0].1, m.attaches[1].1)?;
        let c = m.wire_cap_f();
        let _ = writeln!(self.text, "Rs{k} {} {} {r:.5}", ends[0], ends[1]);
        self.cap(&format!("s{k}a"), &ends[0], c * (1.0 - far));
        self.cap(&format!("s{k}b"), &ends[1], c * far);
        for e in ends {
            self.nodes.insert(e.clone(), e);
        }
        Ok(())
    }

    fn clock(&mut self, core: &Core, attaches: &[Attach], root: &str, m: &Mesh) {
        let mut names: Vec<String> = (0..m.cap_f.len())
            .map(|n| format!("clk_{root}_{n}"))
            .collect();
        for &(k, n) in m.attaches.iter().filter(|(k, _)| attaches[*k].port == root) {
            names[n].clone_from(&attaches[k].port);
        }
        for (k, &(a, b, r)) in m.res.iter().enumerate() {
            let _ = writeln!(self.text, "Rt{root}_{k} {} {} {r:.6}", names[a], names[b]);
        }
        for (n, (c, mim)) in m.cap_f.iter().zip(&m.mim_f).enumerate() {
            self.cap(&format!("t{root}_{n}"), &names[n], *c);
            self.cap(&format!("mim{root}_{n}"), &names[n], *mim);
        }
        for &(k, n) in &m.attaches {
            self.nodes
                .insert(access_name(core, &attaches[k]), names[n].clone());
        }
    }
}

#[doc = "Emit the post-route netlist with the same ports as the pre-layout R4LAL-2W netlist."]
pub(crate) fn emit(
    net: &R4lalNetlist,
    lib: &CellLibrary,
    core: &Core,
    attaches: &[Attach],
    meshes: &[Mesh],
    top: &str,
    view: ClockView,
) -> Result<String, String> {
    let mut out = format!(
        "* Post-route extracted netlist of {top}: transistors, cell wiring and routed RC from GDSII polygons\n\n"
    );
    let mut roles: BTreeSet<&str> = core
        .placed
        .insts
        .iter()
        .filter(|i| i.port_base.is_none())
        .map(|i| i.role.as_str())
        .collect();
    roles.insert(R4lalCellKind::Buf.cell_name());
    for role in roles {
        emit_cell(&mut out, &lib.tech, role, &lib.cells[role]);
    }
    let mut w = Wires {
        text: String::new(),
        nodes: BTreeMap::new(),
    };
    for (k, m) in meshes.iter().enumerate() {
        let root = m
            .attaches
            .iter()
            .map(|&(a, n)| (&attaches[a], n))
            .find(|(a, _)| a.inst.is_none() && a.l == 4);
        if let Some((root, node)) = root {
            let load = |k: usize| {
                let role = attaches[k].inst.map(|i| &core.placed.insts[i].role);
                let fets = role.map_or(0, |r| lib.cells[r].graph.fets.len());
                fets as f64 * PIN_LOAD_F_PER_FET
            };
            let small = match view {
                ClockView::Mesh => m.reduced(),
                ClockView::Star => {
                    let loads: Vec<f64> = m.attaches.iter().map(|a| load(a.0)).collect();
                    m.star(node, &loads)?
                }
            };
            w.clock(core, attaches, &root.port, &small);
            continue;
        }
        let ends: Vec<String> = m
            .attaches
            .iter()
            .map(|(a, _)| access_name(core, &attaches[*a]))
            .collect();
        let ends = <[String; 2]>::try_from(ends)
            .map_err(|e| format!("signal wire reaches {} pins: {e:?}", e.len()))?;
        w.signal(k, m, ends)?;
    }
    let bases = wire_port_bases(net);
    let _ = write!(out, ".subckt {top} p0 p1 p2 p3 vdd vss");
    let io = [
        &net.inputs,
        &net.scratch_inputs,
        &net.outputs,
        &net.scratch_outputs,
    ];
    for &wire in io.into_iter().flatten() {
        let _ = write!(out, " {0}_h {0}_l", bases[wire]);
    }
    out.push('\n');
    for inst in core.placed.insts.iter().filter(|i| i.port_base.is_none()) {
        let _ = write!(out, "{}", inst.name);
        for port in &lib.cells[&inst.role].canonical_ports {
            let own = format!("{}_{port}", inst.name);
            let node = match port.as_str() {
                "vdd" | "vss" => port,
                _ => w
                    .nodes
                    .get(&own)
                    .ok_or_else(|| format!("no routed wire reaches {own}"))?,
            };
            let _ = write!(out, " {node}");
        }
        let _ = writeln!(out, " {}", inst.role);
    }
    out.push_str(&w.text);
    let _ = writeln!(out, ".ends {top}");
    Ok(out)
}
