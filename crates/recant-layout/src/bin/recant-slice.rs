//! `recant-slice DIR`: place the 8-level 2LAL slice of issue #1003 on its
//! power-clock grid, write `DIR/slice.gds` and its LVS reference
//! `DIR/slice.sp`, run KLayout DRC and LVS, extract it, and compare the
//! bare, #17-wired and post-layout chains on ngspice at 10 MHz (SRAM
//! 0.70 V, TT); print the report and fail unless it holds
//! ([`recant_layout::slice_report::Report::verdict`]).

use std::path::PathBuf;

use recant_layout::klayout::Tools;
use recant_layout::rules::Rules;
use recant_layout::slice::{self, Slice};
use recant_layout::slice_report;
use recant_spice::asap7::{self, Flavor};

/// The data through the chain, wave −1 first.
const BITS: [bool; 7] = [true, false, true, true, false, false, true];

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir] = args.as_slice() else {
        return Err("usage: recant-slice DIR".into());
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let r = Rules::asap7();
    let chain = slice::chain(&BITS);
    let s = Slice::new(&r, &chain, Flavor::Sram)?;
    let t = asap7::tools_dir();
    let tools = Tools::locate(&t)?;
    let rep = slice_report::run(&tools, &t, &chain, &s, &dir)?;
    print!("{}", rep.text());
    rep.verdict()
}
