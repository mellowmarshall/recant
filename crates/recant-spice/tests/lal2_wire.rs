//! The interconnect model of issue #17 on the real tools: the committed
//! `setRC.tcl` is the platform's, the CMOS cells of the 2LAL mapping have
//! the transistors (PEX netlist) and widths (LEF) the mapping uses, and the
//! wired 2LAL buffer at the τ_stage preset's point (LVT TT 25 °C, 0.70 V,
//! 1 ns ramps) lags its unwired self by a wire term inside the generated
//! preset's Elmore range for each wire, at more energy per operation.
//!
//! Needs the tools fetched by `scripts/spice/setup.sh` (set `RECANT_TOOLS`,
//! default in `config/tools-dir`). Run with
//! `cargo test --release -p recant-spice --test lal2_wire -- --ignored --nocapture`.

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::Timing;
use recant_spice::lal2_wire::{self, CMOS_CELLS, CPP_UM, Quantile, WIDE_CELLS};
use recant_spice::lal2_wire_report::{NETS, TAU};
use recant_spice::lal2_wire_run::simulate;
use recant_spice::ngspice;
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::{self, Cond, GRID_RAMPS};
use recant_spice::wire::{Rc, SETRC, SETRC_SOURCE};
use recant_spice::wire_preset;
use recant_spice::{tgate_tau, wire_nets};

fn read(rel: &str) -> String {
    let p = asap7::tools_dir().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The estimated peak memory of a wired buffer run, bytes: 15% over the
/// largest measured, 29.8 MiB (MSIGaming, 2026-11-08, every ngspice
/// process's `VmHWM` polled every 20 ms: 26.9–29.8 MiB over 3 runs).
const RUN: u64 = 34 << 20;

/// The committed `setRC.tcl` is the platform file, in the Liberty units
/// [`recant_spice::wire`] reads it in; the CMOS cells have the stated
/// transistors in the RVT PEX netlist and the rule's width in the RVT LEF,
/// the wide cells their stated transistors and LEF widths,
/// whose site is one [`CPP_UM`] wide (defined in the platform's SRAM cell
/// LEF).
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn platform_files_match_the_model() {
    assert_eq!(read(SETRC_SOURCE), SETRC);
    let lib = read("asap7-lib/asap7sc7p5t_INVBUF_RVT_TT_nldm_220122.lib");
    assert!(lib.contains("pulling_resistance_unit : \"1kohm\";"));
    assert!(lib.contains("capacitive_load_unit (1,ff);"));
    let pex = read("asap7-lib/pex_R.sp");
    let lef = read("src/orfs/flow/platforms/asap7/lef/asap7sc7p5t_28_R_1x_220121a.lef");
    // the platform defines the site in the SRAM cell LEF (read first)
    let sram = read("src/orfs/flow/platforms/asap7/lef/asap7sc7p5t_28_SRAM_1x_220121a.lef");
    let site = sram.split("SITE asap7sc7p5t\n").nth(1).expect("site");
    let size: Vec<&str> = site
        .split_whitespace()
        .skip_while(|w| *w != "SIZE")
        .collect();
    assert_eq!(size[1].parse::<f64>().unwrap(), CPP_UM, "{:?}", &size[..4]);
    let cells = CMOS_CELLS
        .iter()
        .map(|&(_, b, n)| (b, n, lal2_wire::cell_width_um(n)));
    for (base, n, width) in cells.chain(WIDE_CELLS) {
        let name = format!("{base}_ASAP7_75t_R");
        let sub = pex
            .split(&format!(".subckt {name} "))
            .nth(1)
            .and_then(|s| s.split(".ends").next())
            .unwrap_or_else(|| panic!("{name} in the PEX netlist"));
        let k = sub.lines().filter(|l| l.starts_with('M')).count();
        assert_eq!(k, n, "{name} transistors");
        let mac = lef.split(&format!("MACRO {name}\n")).nth(1).expect("macro");
        let w: f64 = mac
            .split_whitespace()
            .skip_while(|w| *w != "SIZE")
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        assert!((w - width).abs() < 1e-9, "{name}: {w} µm");
        println!("{name}: {k} transistors, {w} µm");
    }
}

/// The wired buffer's lag over the unwired one lies inside the generated
/// preset's Elmore range for each wire (lowest to highest R_on), and the
/// energy per operation rises with the wire.
#[test]
#[ignore = "needs the ASAP7 SPICE tools (scripts/spice/setup.sh)"]
fn wire_lag_inside_the_preset_range() {
    let mut cache = Cache::open(None).unwrap();
    let b = vdd_flavor::bench(&asap7::tools_dir(), &mut cache, Flavor::Lvt, Cond::TYPICAL).unwrap();
    let t = Timing::new(tgate_tau::VDD, GRID_RAMPS[0]);
    let rows = wire_nets::parse(NETS).unwrap();
    let rc = Rc::asap7();
    let r = wire_preset::tau_row(TAU).unwrap();
    let (lo, hi) = (
        r.num("r_on_min_ohm").unwrap(),
        r.num("r_on_max_ohm").unwrap(),
    );
    let gates = r.num("c_gates_f").unwrap();
    let bare = ngspice::sized(RUN, || simulate(&b, Cell::Buffer, &t, None)).unwrap();
    let mut energy = bare.outcome.per_op();
    for q in Quantile::ALL {
        // the wire alone, as the preset's term (no in-cell C added)
        let mut l = wire_preset::load(Cell::Buffer, q, &r, &rows, &rc).unwrap();
        l.cell_c = 0.0;
        let run = ngspice::sized(RUN, || simulate(&b, Cell::Buffer, &t, Some(&l))).unwrap();
        let wire = run.lag.unwrap() - bare.lag.unwrap();
        let range = (l.out.added_tau(lo, gates), l.out.added_tau(hi, gates));
        println!(
            "{}: wire lag {:.3} ps, Elmore {:.3}–{:.3} ps, {:.4} aJ/op, used {:.3}",
            q.name(),
            wire * 1e12,
            range.0 * 1e12,
            range.1 * 1e12,
            run.outcome.per_op() * 1e18,
            run.used
        );
        assert!(range.0 < wire && wire < range.1, "{}", q.name());
        assert!(run.outcome.per_op() > energy && run.used < 1.0);
        energy = run.outcome.per_op();
    }
    budget_kept();
}

/// Every ngspice run of the process so far was admitted by its budget and
/// stayed within its estimate (issues #330, #342).
fn budget_kept() {
    let (made, bad) = ngspice::audit();
    assert!(made > 0 && bad.is_empty(), "{made} runs: {bad:?}");
}
