//! Bare ASAP7 device instances for device-level decks (issue #86).
//!
//! The device parameters come from a cell's PEX extract (see
//! [`crate::pex::extract`]), so a deck built here uses the same model names,
//! gate length and instance form as the ASAP7 cells: an OSDI `N` instance
//! `N<name> d g s b <model> L=<l> nfin=<n>`. The extract keeps no other
//! instance parameter (the conversion drops `W=`, which is `nfin` times the
//! 27 nm fin pitch; BSIM-CMG sizes by `nfin`). Bodies go to the rails, as in
//! every ASAP7 cell (NMOS to VSS, PMOS to VDD).
//!
//! A [`Pair`] is bare: it omits the cell's extracted source/drain wiring.
//! A [`Tg`] adds it as a series resistor at each terminal (issue #94; the
//! values come from the cells' PEX networks, [`crate::pex_tg`]). The
//! model's own source/drain resistance (the cards' `rdsw` = 200, `rdsmod`
//! 0) is in both.

use crate::deck::{GMIN, Tools};
use crate::ngspice;

/// One device as the cells instantiate it.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// The model name, e.g. `nmos_lvt`.
    pub model: String,
    /// Gate length, m.
    pub l: f64,
    /// Number of fins.
    pub nfin: u32,
}

impl Device {
    /// The OSDI instance line `N<name> d g s b model L=.. nfin=..`.
    pub fn instance(&self, name: &str, d: &str, g: &str, s: &str, b: &str) -> String {
        format!(
            "N{name} {d} {g} {s} {b} {} L={:e} nfin={}\n",
            self.model, self.l, self.nfin
        )
    }

    /// The same device with `nfin` fins.
    pub fn with_nfin(&self, nfin: u32) -> Device {
        Device {
            nfin,
            ..self.clone()
        }
    }
}

/// The NMOS and the PMOS of a cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    /// The NMOS.
    pub nmos: Device,
    /// The PMOS.
    pub pmos: Device,
}

impl Pair {
    /// The pair with `nfin` fins each.
    pub fn with_nfin(&self, nfin: u32) -> Pair {
        Pair {
            nmos: self.nmos.with_nfin(nfin),
            pmos: self.pmos.with_nfin(nfin),
        }
    }
}

/// A transmission gate's devices with their source/drain contact
/// resistance: every device has `contact.0` ohms between its terminal and
/// the TG's first node and `contact.1` between its other terminal and the
/// second (0 for none: bare devices).
#[derive(Debug, Clone, PartialEq)]
pub struct Tg {
    /// The NMOS.
    pub nmos: Device,
    /// The PMOS.
    pub pmos: Device,
    /// Series resistance at the first and the second node, ohms.
    pub contact: (f64, f64),
}

impl Tg {
    /// The bare devices of `p`: no contact resistance.
    pub fn bare(p: &Pair) -> Tg {
        Tg {
            nmos: p.nmos.clone(),
            pmos: p.pmos.clone(),
            contact: (0.0, 0.0),
        }
    }

    /// The fins of the NMOS (the PMOS has the same in every cell TG).
    pub fn nfin(&self) -> u32 {
        self.nmos.nfin
    }
}

/// The first NMOS and the first PMOS instance of a converted extract (lines
/// `N... d g s b model L=.. nfin=..`); `None` if either is missing or lacks
/// `L` or `nfin`. For INVx1 these are its only two devices.
pub fn from_extract(extract: &str) -> Option<Pair> {
    let device = |prefix: &str| {
        extract.lines().find_map(|line| {
            let w: Vec<&str> = line.split_whitespace().collect();
            if !line.starts_with('N') || w.len() < 8 || !w[5].starts_with(prefix) {
                return None;
            }
            let get = |key: &str| {
                w[6..].iter().find_map(|kv| {
                    let (k, v) = kv.split_once('=')?;
                    k.eq_ignore_ascii_case(key).then_some(v)
                })
            };
            Some(Device {
                model: w[5].to_string(),
                l: get("L")?.parse().ok()?,
                nfin: get("nfin")?.parse().ok()?,
            })
        })
    };
    Some(Pair {
        nmos: device("nmos_")?,
        pmos: device("pmos_")?,
    })
}

/// The common deck head: title, model include, temperature, options and
/// the supply `Vdd vdd 0 <vdd>`. The options are [`GMIN`] and tolerances
/// tight enough for currents down to fA and for the 5 mV differences of the
/// on-resistance sweep (ngspice's defaults, `abstol` 1 pA and `reltol` 1e-3,
/// are not).
pub fn header(tools: &Tools, title: &str, temp: f64, vdd: f64) -> String {
    format!(
        "* {title}\n.include {}\n.temp {temp}\n\
.options gmin={GMIN} reltol=1e-6 abstol=1e-18 vntol=1e-9\nVdd vdd 0 {vdd}\n",
        tools.models.display(),
    )
}

/// The deck tail: load the OSDI model, then run the `.control` lines `body`.
pub fn control(tools: &Tools, body: &str) -> String {
    format!(
        ".control\npre_osdi {}\n{body}.endc\n.end\n",
        tools.osdi.display()
    )
}

/// An inverter of the bare devices `p` (input `a`, output `y`) at one input
/// state: the supply power `p_supply` (W) and `v_out` (V) at the operating
/// point, with a `.nodeset` of the output at its expected rail. This is the
/// DC part of the INVx1 leakage deck of [`crate::deck::leakage`] without the
/// cell's parasitic resistors and capacitors, which carry no DC current.
pub fn inverter_leakage(tools: &Tools, p: &Pair, temp: f64, vdd: f64, input_high: bool) -> String {
    let (vin, vout) = if input_high { (vdd, 0.0) } else { (0.0, vdd) };
    format!(
        "{}Vin a 0 {vin}\n{}{}.nodeset v(y)={vout}\n{}",
        header(tools, "bare-device inverter leakage", temp, vdd),
        p.nmos.instance("0", "y", "a", "0", "0"),
        p.pmos.instance("1", "y", "a", "vdd", "vdd"),
        control(
            tools,
            &format!(
                "op\nlet p_supply = -i(vdd)*{vdd}\nlet v_out = v(y)\nprint p_supply\nprint v_out\n"
            )
        )
    )
}

/// Run [`inverter_leakage`] and return the supply power in pW. Fails unless
/// the output is within 5% of the supply from its expected rail and the
/// power is positive (ngspice can return a failed operating point silently).
pub fn run_inverter_leakage(
    tools: &Tools,
    p: &Pair,
    temp: f64,
    vdd: f64,
    input_high: bool,
) -> Result<f64, String> {
    let out = ngspice::run(
        &tools.ngspice,
        &tools.lib_dir,
        &inverter_leakage(tools, p, temp, vdd, input_high),
    )
    .map_err(|e| e.to_string())?;
    let v = ngspice::values(&out);
    let (Some(&pw), Some(&vy)) = (v.get("p_supply"), v.get("v_out")) else {
        return Err(format!("no leakage results:\n{out}"));
    };
    let want = if input_high { 0.0 } else { vdd };
    if (vy - want).abs() > 0.05 * vdd || pw <= 0.0 {
        return Err(format!(
            "operating point failed: v(y) = {vy} V (expected {want} V), p = {pw} W"
        ));
    }
    Ok(pw * 1e12)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXTRACT: &str = "x_PM_INVx1_ASAP7_75t_L_A vss A N_M0_g N_M1_g PM_A\n\
N0 N_M0_d N_M0_g VSS VSS nmos_lvt L=2e-08 nfin=3\n\
N1 N_M1_d N_M1_g VDD VDD pmos_lvt L=2e-08 nfin=3\n";

    #[test]
    fn devices_from_the_extract() {
        let p = from_extract(EXTRACT).expect("pair");
        assert_eq!(
            p.nmos,
            Device {
                model: "nmos_lvt".into(),
                l: 2e-8,
                nfin: 3
            }
        );
        assert_eq!(p.pmos.model, "pmos_lvt");
        assert_eq!(
            p.with_nfin(1).pmos.instance("x", "d", "g", "s", "b"),
            "Nx d g s b pmos_lvt L=2e-8 nfin=1\n"
        );
        assert!(from_extract("N0 a b c d nmos_lvt L=2e-08 nfin=3\n").is_none());
    }

    #[test]
    fn inverter_deck_text() {
        let tools = Tools {
            ngspice: "ngspice".into(),
            lib_dir: "lib".into(),
            osdi: "b.osdi".into(),
            models: "m.lib".into(),
        };
        let d = inverter_leakage(&tools, &from_extract(EXTRACT).unwrap(), 25.0, 0.7, false);
        assert!(d.starts_with("* bare-device inverter leakage\n.include m.lib\n.temp 25\n"));
        assert!(d.contains(".options gmin=0.000000000000000001 reltol=1e-6 abstol=1e-18"));
        assert!(d.contains("Vdd vdd 0 0.7\nVin a 0 0\n"));
        assert!(d.contains("N0 y a 0 0 nmos_lvt L=2e-8 nfin=3\n"));
        assert!(d.contains("N1 y a vdd vdd pmos_lvt L=2e-8 nfin=3\n"));
        assert!(d.contains(".nodeset v(y)=0.7\n.control\npre_osdi b.osdi\nop\n"));
        assert!(d.ends_with("print v_out\n.endc\n.end\n"));
    }
}
