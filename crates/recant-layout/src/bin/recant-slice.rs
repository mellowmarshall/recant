//! `recant-slice DIR [--bits N]`: place the 8-level 2LAL slice of issues
//! #1003 and #1009 (`N` bit rows, default 1) on its power-clock grid,
//! write `DIR/slice.gds` and its LVS reference `DIR/slice.sp`, run KLayout
//! DRC and LVS, extract it, and compare the bare, #17-wired and
//! post-layout chains on ngspice at 10 MHz (SRAM 0.70 V, TT); print the
//! report and fail unless it holds
//! ([`recant_layout::slice_report::Report::verdict`]).

use std::path::PathBuf;

use recant_layout::klayout::Tools;
use recant_layout::rules::Rules;
use recant_layout::slice::{self, Slice};
use recant_layout::slice_report;
use recant_spice::asap7::{self, Flavor};

/// The data through the chain, wave −1 first.
const BITS: [bool; 7] = [true, false, true, true, false, false, true];

const USAGE: &str = "usage: recant-slice DIR [--bits N]";

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (dir, bits) = match args.as_slice() {
        [dir] => (dir, 1),
        [dir, flag, n] if flag == "--bits" => (
            dir,
            n.parse::<usize>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or(format!("--bits {n}: not a positive count\n{USAGE}"))?,
        ),
        _ => return Err(USAGE.into()),
    };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let r = Rules::asap7();
    let chain = slice::chain(bits, &BITS);
    let s = Slice::new(&r, &chain, Flavor::Sram)?;
    let t = asap7::tools_dir();
    let tools = Tools::locate(&t)?;
    let rep = slice_report::run(&tools, &t, &chain, &s, &dir)?;
    print!("{}", rep.text());
    rep.verdict()
}
