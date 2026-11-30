//! The schematic of a 2LAL cell, as the layout needs it: its transistors
//! (from the same builders as the SPICE benches, [`recant_spice::s2lal`]
//! in [`Family::Lal2`]), its ports, and the netlist LVS compares against.
//!
//! Every device is a 1-fin FET of the flavor's models at the cells' gate
//! length (the bench's devices: [`recant_spice::s2lal`] module notes).
//! Ground is the node `0` in the benches; here it is the net [`VSS`].

use recant_spice::asap7::Flavor;
use recant_spice::clocks;
use recant_spice::devices::{Device, Pair};
use recant_spice::lal2::{self, Family};
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_gates::Netlist;

use crate::rules::Rules;

/// The ground net.
pub const VSS: &str = "vss";
/// The supply net (PMOS bodies).
pub const VDD: &str = "vdd";

/// One transistor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fet {
    /// NMOS (else PMOS).
    pub nmos: bool,
    /// Drain net.
    pub d: String,
    /// Gate net.
    pub g: String,
    /// Source net.
    pub s: String,
}

/// A cell's schematic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schematic {
    /// Cell name.
    pub name: String,
    /// The transistors, in the builder's order.
    pub fets: Vec<Fet>,
    /// The port nets, in a fixed order.
    pub ports: Vec<String>,
    /// The flavor (models and VT layer).
    pub flavor: Flavor,
}

/// The devices of `n` (ground: [`VSS`]).
pub fn fets(n: &Netlist) -> Vec<Fet> {
    let net = |x: &String| if x == "0" { VSS.to_string() } else { x.clone() };
    n.devices()
        .iter()
        .map(|[d, g, s, b]| Fet {
            nmos: b == "0",
            d: net(d),
            g: net(g),
            s: net(s),
        })
        .collect()
}

/// The clock phases the devices of `n` use, in phase order.
pub fn phases(n: &Netlist) -> Vec<String> {
    let used: Vec<&str> = n.devices().iter().flatten().map(String::as_str).collect();
    (0..clocks::TICKS)
        .map(clocks::hat)
        .filter(|ph| used.contains(&ph.as_str()))
        .collect()
}

/// The bench node name of a net (ground is `0`).
pub fn bench_node(net: &str) -> &str {
    if net == VSS { "0" } else { net }
}

/// The 1-fin devices of `flavor` at the gate length of `r`.
pub fn pair(r: &Rules, flavor: Flavor) -> Pair {
    let (n, p) = flavor.models();
    let l = r.dbu.nm(r.gate_l) * 1e-9;
    Pair {
        nmos: Device {
            model: n,
            l,
            nfin: 1,
        },
        pmos: Device {
            model: p,
            l,
            nfin: 1,
        },
    }
}

impl Schematic {
    /// The 2LAL `cell` in `flavor`.
    pub fn lal2(r: &Rules, cell: Cell, flavor: Flavor) -> Schematic {
        let mut n = Netlist::new(&pair(r, flavor), false).of_family(Family::Lal2);
        cell.build(&mut n);
        let fets = fets(&n);
        let fam = Family::Lal2;
        let mut ports = Vec::new();
        for inp in cell.inputs() {
            for l in 0..2 {
                ports.extend(fam.wires(inp.name, l).into_iter().map(|w| w.0));
            }
        }
        for o in cell.outputs() {
            for l in 0..2 {
                ports.extend(fam.wires(o, l).into_iter().map(|w| w.0));
            }
        }
        ports.extend(phases(&n));
        for &a in cell.stages() {
            ports.push(lal2::clamp(a));
        }
        ports.extend([VSS.to_string(), VDD.to_string()]);
        Schematic {
            name: format!(
                "lal2_{}_{}",
                cell.name(),
                flavor.suffix().to_ascii_lowercase()
            ),
            fets,
            ports,
            flavor,
        }
    }

    /// Whether `net` is a port.
    pub fn is_port(&self, net: &str) -> bool {
        self.ports.iter().any(|p| p == net)
    }

    /// The LVS reference netlist: one subcircuit, MOSFETs with `L` and
    /// `W` = fins × fin width (the ASAP7 netlist convention), bodies on
    /// the rails.
    pub fn spice(&self, r: &Rules) -> String {
        let (nm, pm) = self.flavor.models();
        let l = r.dbu.nm(r.gate_l);
        let w = r.dbu.nm(r.fin_w_per_fin);
        let mut s = format!(".subckt {} {}\n", self.name, self.ports.join(" "));
        for (k, f) in self.fets.iter().enumerate() {
            let (m, b) = if f.nmos { (&nm, VSS) } else { (&pm, VDD) };
            s += &format!("M{k} {} {} {} {b} {m} L={l}n W={w}n\n", f.d, f.g, f.s);
        }
        s + ".ends\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_schematic() {
        let r = Rules::asap7();
        let s = Schematic::lal2(&r, Cell::Buffer, Flavor::Sram);
        assert_eq!(s.fets.len(), 8);
        assert_eq!(s.fets.iter().filter(|f| !f.nmos).count(), 2);
        assert_eq!(
            s.ports,
            ["a0h", "a1h", "q0h", "q1h", "ph1", "cl1", "vss", "vdd"]
        );
        let sp = s.spice(&r);
        assert!(sp.starts_with(".subckt lal2_buffer_sram a0h a1h q0h q1h ph1 cl1 vss vdd\n"));
        assert!(sp.contains("M0 ph1 a0h q0h vss nmos_sram L=20n W=27n\n"));
        assert!(sp.contains("pmos_sram"));
    }

    #[test]
    fn counts_match_the_benches() {
        // #269: 8/8/19/19/24/96
        let r = Rules::asap7();
        let n: Vec<usize> = Cell::ALL
            .iter()
            .map(|c| Schematic::lal2(&r, *c, Flavor::Lvt).fets.len())
            .collect();
        assert_eq!(n, [8, 8, 19, 19, 24, 96]);
    }
}
