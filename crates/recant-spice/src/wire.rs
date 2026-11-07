//! Interconnect models for ASAP7 (issue #17): R and C per unit length of
//! each routing layer and R per via, from the PDK platform's own file, and
//! a distributed π-model of one wire.
//!
//! **Source.** The ORFS ASAP7 platform's `setRC.tcl` ([`SETRC_SOURCE`] in
//! the tools directory; committed verbatim as
//! `tests/data/asap7_setrc.tcl`, [`SETRC`]), the per-layer values
//! OpenROAD's parasitic estimates use for this PDK (`set_layer_rc -layer`
//! and `-via`). The values are in the ASAP7 Liberty units
//! (`pulling_resistance_unit : "1kohm"`, `capacitive_load_unit (1,ff)`) per
//! micron ([`R_UNIT_OHM`], [`C_UNIT_F`]). The tech LEF carries no R or C.
//! The file is not independent of OpenRCX: ORFS fitted it to OpenRCX SPEFs
//! extracted with the same rules (ORFS commits a3ea4d0a and 4a0a713a). So
//! the Baseline A cross-check (`recant-baseline wires`: setRC from the
//! routed lengths against the routed PicoRV32's SPEF, within 2%) confirms
//! the units, the join of routes to nets and the layer mix, not the
//! extraction itself. M1's capacitance in the file is `1e-10`, a
//! placeholder: its fitted value was negative (−4.85e-2), M1 is not a
//! signal routing layer of the platform (Baseline A routes signals on
//! M2–M7, with no wire on M1), and M1 inside a cell is in the PEX netlists
//! ([`crate::pex_tg`]).
//!
//! **π-model.** A wire of total `R`, `C` is `n` sections in series, each
//! `R/n` with `C/(2n)` at both ends ([`Wire::pi`]). Its Elmore time
//! constant from a driver `R_d` to a far-end load `C_far` is
//! `R_d (C + C_far) + R (C/2 + C_far)` ([`Wire::elmore`]); the part the
//! wire adds to the driver's `R_d C_far` is [`Wire::added_tau`].

use std::fmt::Write as _;

/// The ORFS platform file of the layer values, relative to the tools
/// directory (ORFS commit 202c7fccbce32e86db899c54b0a0f0484f869cc3, that of
/// `scripts/spice/setup.sh`; BSD-3-Clause, see `tests/data/NOTICE`).
pub const SETRC_SOURCE: &str = "src/orfs/flow/platforms/asap7/setRC.tcl";

/// The committed copy of [`SETRC_SOURCE`].
pub const SETRC: &str = include_str!("../tests/data/asap7_setrc.tcl");

/// The file's resistance unit, ohms (the ASAP7 Liberty's `1kohm`).
pub const R_UNIT_OHM: f64 = 1e3;

/// The file's capacitance unit, farads (the ASAP7 Liberty's `1 fF`).
pub const C_UNIT_F: f64 = 1e-15;

/// π sections per wire in the SPICE decks.
pub const PI_SECTIONS: usize = 4;

/// One routing layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// `M1` … `M9`.
    pub name: String,
    /// Ω per µm.
    pub r_per_um: f64,
    /// F per µm.
    pub c_per_um: f64,
    /// The line of [`SETRC`] (1-based).
    pub line: usize,
}

/// One via (cut) layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Via {
    /// `V1` … `V9`.
    pub name: String,
    /// Ω per via.
    pub r: f64,
    /// The line of [`SETRC`] (1-based).
    pub line: usize,
}

/// The layer and via values of a `setRC.tcl`.
#[derive(Debug, Clone, PartialEq)]
pub struct Rc {
    /// Routing layers, in file order.
    pub layers: Vec<Layer>,
    /// Via layers, in file order.
    pub vias: Vec<Via>,
}

fn value(f: &[&str], key: &str, line: usize) -> Result<f64, String> {
    let i = f
        .iter()
        .position(|x| *x == key)
        .ok_or(format!("setRC line {line}: no {key}"))?;
    f.get(i + 1)
        .and_then(|s| s.parse().ok())
        .ok_or(format!("setRC line {line}: bad {key}"))
}

impl Rc {
    /// Read the `set_layer_rc` lines of a `setRC.tcl` text (the
    /// `set_wire_rc` averages are not used).
    pub fn parse(text: &str) -> Result<Rc, String> {
        let mut rc = Rc {
            layers: Vec::new(),
            vias: Vec::new(),
        };
        for (i, l) in text.lines().enumerate() {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.first() != Some(&"set_layer_rc") {
                continue;
            }
            let line = i + 1;
            let name = |k: &str| {
                let j = f.iter().position(|x| *x == k)?;
                f.get(j + 1).map(|s| s.to_string())
            };
            let r = value(&f, "-resistance", line)? * R_UNIT_OHM;
            if let Some(name) = name("-layer") {
                let c_per_um = value(&f, "-capacitance", line)? * C_UNIT_F;
                rc.layers.push(Layer {
                    name,
                    r_per_um: r,
                    c_per_um,
                    line,
                });
            } else if let Some(name) = name("-via") {
                rc.vias.push(Via { name, r, line });
            } else {
                return Err(format!("setRC line {line}: neither -layer nor -via"));
            }
        }
        if rc.layers.is_empty() {
            return Err("setRC: no set_layer_rc -layer line".into());
        }
        Ok(rc)
    }

    /// The committed platform values ([`SETRC`]).
    pub fn asap7() -> Rc {
        Rc::parse(SETRC).expect("the committed setRC.tcl parses")
    }

    /// The layer `name`.
    pub fn layer(&self, name: &str) -> Result<&Layer, String> {
        self.layers
            .iter()
            .find(|l| l.name == name)
            .ok_or(format!("no layer {name} in setRC"))
    }

    /// The via `name`.
    pub fn via(&self, name: &str) -> Result<&Via, String> {
        self.vias
            .iter()
            .find(|v| v.name == name)
            .ok_or(format!("no via {name} in setRC"))
    }

    /// The cut layer between routing layers `Mk` and `Mk+1` (`V{k}`).
    pub fn via_above(&self, layer: &str) -> Result<&Via, String> {
        let k = layer
            .strip_prefix('M')
            .ok_or(format!("{layer} is not a routing layer"))?;
        self.via(&format!("V{k}"))
    }
}

/// A wire's lumped totals.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Wire {
    /// Total resistance, ohms.
    pub r: f64,
    /// Total capacitance, farads.
    pub c: f64,
}

impl Wire {
    /// A wire `len_um` long with `r_per_um` Ω/µm and `c_per_um` F/µm.
    pub fn of(len_um: f64, r_per_um: f64, c_per_um: f64) -> Wire {
        Wire {
            r: len_um * r_per_um,
            c: len_um * c_per_um,
        }
    }

    /// A wire `len_um` long on `layer`.
    pub fn on(layer: &Layer, len_um: f64) -> Wire {
        Wire::of(len_um, layer.r_per_um, layer.c_per_um)
    }

    /// The Elmore time constant from a driver of `r_drive` ohms through the
    /// wire to `c_far` farads at its far end, seconds.
    pub fn elmore(&self, r_drive: f64, c_far: f64) -> f64 {
        r_drive * (self.c + c_far) + self.r * (0.5 * self.c + c_far)
    }

    /// The part of [`Wire::elmore`] the wire adds to `r_drive · c_far`.
    pub fn added_tau(&self, r_drive: f64, c_far: f64) -> f64 {
        self.elmore(r_drive, c_far) - r_drive * c_far
    }

    /// SPICE lines of the wire from node `from` to node `to` as
    /// [`PI_SECTIONS`] π sections, element names prefixed `name`; the
    /// internal nodes are `{to}_p1` … (returned with `to`).
    pub fn pi(&self, name: &str, from: &str, to: &str) -> (String, Vec<String>) {
        let n = PI_SECTIONS;
        let (rs, cs) = (self.r / n as f64, self.c / n as f64);
        let nodes: Vec<String> = (0..=n)
            .map(|k| match k {
                0 => from.to_string(),
                k if k == n => to.to_string(),
                k => format!("{to}_p{k}"),
            })
            .collect();
        let mut s = String::new();
        for k in 0..n {
            let _ = writeln!(s, "Rw{name}_{k} {} {} {rs:e}", nodes[k], nodes[k + 1]);
        }
        for (k, x) in nodes.iter().enumerate() {
            let c = if k == 0 || k == n { 0.5 * cs } else { cs };
            let _ = writeln!(s, "Cw{name}_{k} {x} 0 {c:e}");
        }
        (s, nodes[1..].to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn committed_platform_values() {
        let rc = Rc::asap7();
        let m2 = rc.layer("M2").expect("M2");
        // setRC.tcl line 2: M2 2.97127E-02 kΩ/µm, 1.74942E-01 fF/µm
        assert_eq!(m2.line, 2);
        assert!((m2.r_per_um - 29.7127).abs() < 1e-9);
        assert!((m2.c_per_um - 0.174942e-15).abs() < 1e-27);
        let m3 = rc.layer("M3").expect("M3");
        assert_eq!(m3.line, 3);
        assert!((m3.c_per_um - 0.155554e-15).abs() < 1e-27);
        assert!((rc.layer("M1").expect("M1").r_per_um - 70.4175).abs() < 1e-9);
        let v1 = rc.via_above("M1").expect("V1");
        assert_eq!((v1.name.as_str(), v1.line), ("V1", 14));
        assert!((v1.r - 17.2).abs() < 1e-9);
        assert_eq!(rc.layers.len(), 9);
        assert_eq!(rc.vias.len(), 9);
        assert!(rc.layer("M10").is_err() && rc.via_above("X").is_err());
        assert!(Rc::parse("set_layer_rc -layer M1 -resistance x").is_err());
        assert!(Rc::parse("set_layer_rc -resistance 1").is_err());
        assert!(Rc::parse("").is_err());
    }

    #[test]
    fn pi_model_and_elmore() {
        let w = Wire::of(10.0, 30.0, 0.2e-15);
        assert!((w.r - 300.0).abs() < 1e-9 && (w.c - 2e-15).abs() < 1e-27);
        let (text, nodes) = w.pi("q", "q", "qf");
        assert_eq!(nodes, ["qf_p1", "qf_p2", "qf_p3", "qf"]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2 * PI_SECTIONS + 1);
        assert_eq!(lines[0], "Rwq_0 q qf_p1 7.5e1");
        assert_eq!(lines[PI_SECTIONS], "Cwq_0 q 0 2.5e-16");
        assert_eq!(lines[PI_SECTIONS + 1], "Cwq_1 qf_p1 0 5e-16");
        let total: f64 = lines[PI_SECTIONS..]
            .iter()
            .map(|l| l.rsplit(' ').next().unwrap().parse::<f64>().unwrap())
            .sum();
        assert!((total - w.c).abs() < 1e-27);
        // 1 kΩ driver, 1 fF far: 1e3·3e-15 + 300·(1e-15 + 1e-15)
        assert!((w.elmore(1e3, 1e-15) - 3.6e-12).abs() < 1e-24);
        assert!((w.added_tau(1e3, 1e-15) - 2.6e-12).abs() < 1e-24);
    }
}
