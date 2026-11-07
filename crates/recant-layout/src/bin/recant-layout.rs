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
    let [cell, flavor, dir] = args.as_slice() else {
        return Err("usage: recant-layout CELL FLAVOR DIR".into());
    };
    let cell = Cell::ALL
        .into_iter()
        .find(|c| c.name() == cell)
        .ok_or(format!("unknown cell {cell}"))?;
    let flavor = Flavor::ALL
        .into_iter()
        .find(|f| f.lib().eq_ignore_ascii_case(flavor))
        .ok_or(format!("unknown flavor {flavor}"))?;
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
    let cell = recant_layout::klayout::cell_violations(&drc);
    println!(
        "DRC: {} cell violations {cell:?} (all items: {drc:?})",
        cell.len()
    );
    let lvs = tools.lvs(&gds, &sp, &dir)?;
    println!("LVS: {}", if lvs.matched { "match" } else { "MISMATCH" });
    Ok(())
}
