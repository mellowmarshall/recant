//! `recant-layout CELL FLAVOR DIR`: generate the 2LAL cell (buffer,
//! inverter, and, or, latch, cswap) in a flavor (rvt, lvt, slvt, sram)
//! under the ASAP7 rules, write `DIR/<name>.gds` and its LVS reference
//! `DIR/<name>.sp`, then run the DRC and LVS checks and print the results.

use std::path::PathBuf;

use recant_layout::klayout::Tools;
use recant_layout::rules::Rules;
use recant_spice::asap7::{self, Flavor};
use recant_spice::s2lal::Cell;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [cmd, flavor, dir] = args.as_slice()
        && cmd == "calibrate"
    {
        return calibrate(flavor, dir);
    }
    let [cell, flavor, dir] = args.as_slice() else {
        return Err("usage: recant-layout CELL FLAVOR DIR".into());
    };
    let flavor = flavor_of(flavor)?;
    let cell = Cell::ALL
        .into_iter()
        .find(|c| c.name() == cell)
        .ok_or(format!("unknown cell {cell}"))?;
    let r = Rules::asap7();
    let g = recant_layout::generate(&r, cell, flavor)?;
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let gds = dir.join(format!("{}.gds", g.schematic.name));
    let sp = dir.join(format!("{}.sp", g.schematic.name));
    std::fs::write(&gds, g.gds(&r)).map_err(|e| e.to_string())?;
    std::fs::write(&sp, g.schematic.spice(&r)).map_err(|e| e.to_string())?;
    println!(
        "{}: {} transistors, width {} nm ({} CPP), height {} nm ({} rows)",
        g.schematic.name,
        g.schematic.fets.len(),
        r.dbu.nm(g.layout.width),
        g.layout.width / r.cpp,
        r.dbu.nm(g.layout.height),
        g.rows
    );
    let tools = Tools::locate(&asap7::tools_dir())?;
    let drc = tools.drc(&gds, &dir)?;
    let bad = recant_layout::klayout::cell_violations(&drc);
    println!(
        "DRC: {} cell violations {bad:?} (all items: {drc:?})",
        bad.len()
    );
    let lvs = tools.lvs(&gds, &sp, &g.must_connect(&r), &dir)?;
    println!("LVS: {}", if lvs.matched { "match" } else { "MISMATCH" });
    // extraction, calibrated on the official cells of this flavor
    use recant_layout::calibrate::{self as cal, FIT_CELLS};
    let fit: Vec<_> = FIT_CELLS
        .iter()
        .map(|c| tools.official(c, flavor, &dir))
        .collect::<Result<_, _>>()?;
    let model = recant_layout::extract::Model::new(&r, cal::fit(&fit));
    let geo = g.named(&r, &lvs.geometry)?;
    let para = model.extract(&geo);
    for (n, c) in recant_layout::postlayout::totals_ff(&para) {
        println!("C {n:10} {c:.4} fF");
    }
    let fin_um = r.dbu.nm(r.fin_w_per_fin) * 1e-3;
    for pick in recant_spice::lal2_prefix::PICKS
        .iter()
        .filter(|p| p.flavor == flavor && p.hz != 10e6)
    {
        let text = recant_layout::extract::netlist(&geo, &para, fin_um);
        let runs = recant_layout::postlayout::run(&asap7::tools_dir(), cell, pick, text, &para)?;
        let e = |o: &recant_spice::s2lal_bench::Outcome| {
            (
                o.per_op(),
                recant_layout::postlayout::delivered(o),
                o.swing_error,
                o.track.clone(),
            )
        };
        println!("{} Hz: schematic {:?}", pick.hz, e(&runs.schematic));
        println!("{} Hz: extracted {:?}", pick.hz, e(&runs.extracted));
        println!("{} Hz: lumped {:?}", pick.hz, e(&runs.lumped));
        println!(
            "{} Hz: match {:?}",
            pick.hz,
            recant_layout::postlayout::verdict(&runs)
        );
    }
    Ok(())
}

fn flavor_of(name: &str) -> Result<Flavor, String> {
    Flavor::ALL
        .into_iter()
        .find(|f| f.lib().eq_ignore_ascii_case(name))
        .ok_or(format!("unknown flavor {name}"))
}

/// `recant-layout calibrate FLAVOR DIR`: fit the extraction to the PEX of
/// the official cells and print the coefficients and each net's error.
fn calibrate(flavor: &str, dir: &str) -> Result<(), String> {
    use recant_layout::calibrate::{self as cal, CHECK_CELLS, FIT_CELLS};
    let flavor = flavor_of(flavor)?;
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tools = Tools::locate(&asap7::tools_dir())?;
    let fit: Vec<_> = FIT_CELLS
        .iter()
        .map(|c| tools.official(c, flavor, &dir))
        .collect::<Result<_, _>>()?;
    let theta = cal::fit(&fit);
    let model = recant_layout::extract::Model::new(&Rules::asap7(), theta.clone());
    for (n, t) in recant_layout::extract::names().iter().zip(&theta) {
        println!("{n:24} {t:.6e}");
    }
    let check: Vec<_> = CHECK_CELLS
        .iter()
        .map(|c| tools.official(c, flavor, &dir))
        .collect::<Result<_, _>>()?;
    for (label, cases) in [("fit", &fit), ("check", &check)] {
        let mut rel = Vec::new();
        for c in cases.iter() {
            for (net, pex, ext) in cal::errors(c, &model) {
                let e = ext / pex - 1.0;
                println!(
                    "{label} {:28} {net:6} pex {:.4} fF model {:.4} fF ({:+.1}%)",
                    c.name,
                    pex * 1e15,
                    ext * 1e15,
                    100.0 * e
                );
                rel.push(e.abs());
            }
        }
        rel.sort_by(f64::total_cmp);
        let med = rel.get(rel.len() / 2).copied().unwrap_or(0.0);
        let max = rel.last().copied().unwrap_or(0.0);
        println!(
            "{label}: {} nets, median |error| {:.1}%, max {:.1}%",
            rel.len(),
            100.0 * med,
            100.0 * max
        );
    }
    Ok(())
}
