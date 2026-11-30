//! The routed-net statistics of a Baseline A run (issue #17;
//! `recant-baseline --wires RUN OUT.tsv`): OpenROAD writes the routed
//! design's DEF ([`def_script`]), whose routes give each net's length per
//! layer and vias ([`crate::def_routes`]); the run's OpenRCX SPEF gives
//! its wire C, R and loads ([`crate::spef_nets`]). The joined nets are
//! summarized per fan-out bucket in `recant_spice::wire_nets`' format, with
//! the platform `setRC.tcl` prediction from the same lengths beside the
//! extracted values.

use std::collections::HashMap;
use std::path::Path;

use recant_spice::wire::Rc;
use recant_spice::wire_nets::{self, CLOCK, DATA, Net, Row};

use crate::def_routes::NetRoute;
use crate::flow::{run as flow_run, write};
use crate::spef_nets::SpefNet;
use crate::tools::Tools;

/// The DEF file the script writes in the run's `pnr` directory.
pub const DEF: &str = "final.def";

/// The OpenROAD script that writes the DEF of the routed `odb` to `def`.
pub fn def_script(odb: &Path, def: &Path) -> String {
    format!("read_db {}\nwrite_def {}\n", odb.display(), def.display())
}

/// Write the DEF of the routed design in `run`'s `pnr` directory with
/// OpenROAD, read it and the run's SPEF, and summarize them under the
/// platform's `setRC.tcl` (which must equal the committed copy).
pub fn run(tools: &Tools, run: &Path) -> Result<(Vec<Row>, Skipped), String> {
    let pnr = run.join("pnr");
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()));
    let rc = Rc::parse(&read(&tools.platform().join("setRC.tcl"))?)?;
    if rc != Rc::asap7() {
        return Err("the platform setRC.tcl differs from the committed copy".into());
    }
    let def = pnr.join(DEF);
    write(
        &pnr.join("wires.tcl"),
        &def_script(&pnr.join(crate::pnr::files::ODB), &def),
    )?;
    let mut c = tools.openroad(crate::tools::OPENROAD_THREADS);
    c.arg("wires.tcl").current_dir(&pnr);
    flow_run(c, &pnr.join("wires.log"))?;
    let routes = crate::def_routes::parse(&read(&def)?)?;
    let spef = crate::spef_nets::parse(&read(&pnr.join(crate::pnr::files::SPEF))?)?;
    summarize(&routes, &spef, &rc)
}

/// Nets left out of the statistics, by reason.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Skipped {
    /// Not in the SPEF (unrouted or tied).
    pub no_spef: usize,
    /// No load pin.
    pub no_load: usize,
    /// Neither `SIGNAL` nor `CLOCK`.
    pub other_use: usize,
}

/// One joined net with the `setRC.tcl` prediction from its routes.
/// A net with wire on M1 is refused: the platform's M1 capacitance is a
/// placeholder, so its `setRC.tcl` prediction would be meaningless (the
/// Baseline A routes have none: M1 is pin access only, at a via).
fn joined(r: &NetRoute, s: &SpefNet, rc: &Rc) -> Result<Net, String> {
    if r.len_um.get("M1").is_some_and(|&l| l > 0.0) {
        return Err(format!("{:.3} µm of wire on M1", r.len_um["M1"]));
    }
    let (mut c_setrc, mut r_setrc) = (0.0, 0.0);
    for (layer, len) in &r.len_um {
        let l = rc.layer(layer)?;
        c_setrc += len * l.c_per_um;
        r_setrc += len * l.r_per_um;
    }
    for (via, k) in &r.vias {
        r_setrc += *k as f64 * rc.via(via)?.r;
    }
    Ok(Net {
        loads: s.loads,
        len_um: r.length(),
        c: s.c,
        r: s.r,
        c_setrc,
        r_setrc,
        vias: r.via_count(),
        c_coupling: s.cc,
    })
}

/// The summary rows of the routed nets `routes` with the SPEF nets `spef`
/// under the layer values `rc`: the data nets' buckets, then the clock
/// nets' [`wire_nets::ALL`] row.
pub fn summarize(
    routes: &[(String, NetRoute)],
    spef: &HashMap<String, SpefNet>,
    rc: &Rc,
) -> Result<(Vec<Row>, Skipped), String> {
    let (mut data, mut clock) = (Vec::new(), Vec::new());
    let mut skipped = Skipped::default();
    for (name, r) in routes {
        let set = match r.usage.as_str() {
            "SIGNAL" => &mut data,
            "CLOCK" => &mut clock,
            _ => {
                skipped.other_use += 1;
                continue;
            }
        };
        let Some(s) = spef.get(name) else {
            skipped.no_spef += 1;
            continue;
        };
        if s.loads == 0 {
            skipped.no_load += 1;
            continue;
        }
        set.push(joined(r, s, rc).map_err(|e| format!("net {name}: {e}"))?);
    }
    if data.is_empty() || clock.is_empty() {
        return Err("no data or no clock nets joined".into());
    }
    let mut rows = wire_nets::rows(DATA, &data);
    rows.push(wire_nets::row(CLOCK, wire_nets::ALL, &clock));
    Ok((rows, skipped))
}

/// The summary file's head for a run at `run` (shown as given).
pub fn head(run: &str, skipped: &Skipped) -> String {
    format!(
        "Routed-net statistics of Baseline A (issue #17), written by recant-baseline --wires\n\
         from {run}: pnr/{DEF} (write_def of pnr/final.odb) and pnr/final.spef (OpenRCX,\n\
         ORFS asap7 rcx_patterns.rules); setRC columns from the ORFS asap7 setRC.tcl.\n\
         Left out: {} nets not in the SPEF, {} without a load pin, {} neither SIGNAL nor CLOCK.",
        skipped.no_spef, skipped.no_load, skipped.other_use
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn route(usage: &str, m2: f64, v1: usize) -> NetRoute {
        NetRoute {
            pins: Vec::new(),
            usage: usage.into(),
            len_um: BTreeMap::from([("M2".to_string(), m2), ("M3".to_string(), 1.0)]),
            vias: BTreeMap::from([("V1".to_string(), v1)]),
        }
    }

    #[test]
    fn joins_routes_and_extracted_nets() {
        let rc = Rc::asap7();
        let routes = vec![
            ("a".to_string(), route("SIGNAL", 2.0, 2)),
            ("b".to_string(), route("SIGNAL", 4.0, 2)),
            ("c".to_string(), route("CLOCK", 10.0, 0)),
            ("d".to_string(), route("POWER", 1.0, 0)),
            ("e".to_string(), route("SIGNAL", 1.0, 0)),
            ("f".to_string(), route("SIGNAL", 1.0, 0)),
        ];
        let net = |c: f64, loads: usize| SpefNet {
            c,
            r: 100.0,
            cc: 0.25 * c,
            loads,
        };
        let spef = HashMap::from([
            ("a".to_string(), net(1e-15, 1)),
            ("b".to_string(), net(2e-15, 1)),
            ("c".to_string(), net(5e-15, 7)),
            ("f".to_string(), net(1e-15, 0)),
        ]);
        let (rows, sk) = summarize(&routes, &spef, &rc).expect("summary");
        assert_eq!(
            sk,
            Skipped {
                no_spef: 1,
                no_load: 1,
                other_use: 1
            }
        );
        let one = wire_nets::find(&rows, DATA, "1").unwrap();
        assert_eq!(one.num("nets").unwrap(), 2.0);
        assert_eq!(one.num("len_total_um").unwrap(), 8.0);
        assert!((one.num("c_coupling_f").unwrap() - 0.75e-15).abs() < 1e-27);
        let (m2, m3) = (rc.layer("M2").unwrap(), rc.layer("M3").unwrap());
        let want = 6.0 * m2.c_per_um + 2.0 * m3.c_per_um;
        assert!((one.num("c_setrc_f").unwrap() - want).abs() < 1e-27);
        let r_want = 6.0 * m2.r_per_um + 2.0 * m3.r_per_um + 4.0 * rc.via("V1").unwrap().r;
        assert!((one.num("r_setrc_ohm").unwrap() - r_want).abs() < 1e-9);
        let clk = wire_nets::find(&rows, CLOCK, wire_nets::ALL).unwrap();
        assert_eq!(clk.num("loads").unwrap(), 7.0);
        assert!(head("run", &sk).contains("1 nets not in the SPEF"));
        let mut on_m1 = route("SIGNAL", 1.0, 0);
        on_m1.len_um.insert("M1".into(), 0.1);
        let m1 = vec![
            ("a".to_string(), on_m1),
            ("c".to_string(), route("CLOCK", 1.0, 0)),
        ];
        assert!(summarize(&m1, &spef, &rc).unwrap_err().contains("M1"));
        let only_clock = vec![("c".to_string(), route("CLOCK", 1.0, 0))];
        assert!(summarize(&only_clock, &spef, &rc).is_err());
    }
}
