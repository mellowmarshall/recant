//! `recant-s2lal OUT.md [CACHE.tsv]` | `recant-s2lal --slice2 OUT.md [CACHE.tsv]` | `recant-s2lal --vdd-flavor OUT.md CACHE.tsv [SEL]` | `recant-s2lal --ring OUT.md VF_CACHE.tsv CACHE.tsv` | `recant-s2lal --wires OUT.md VF_CACHE.tsv` | `recant-s2lal --pick-wires OUT.md VF_CACHE.tsv CACHE.tsv [SEL]` | `recant-s2lal --datapath OUT.md CACHE.tsv [report]` | `recant-s2lal --datapath-tsv OUT.tsv CACHE.tsv` | `recant-s2lal --front OUT.md CACHE.tsv [report|DECK LIMIT]` | `recant-s2lal --front-tsv OUT.tsv CACHE.tsv` | `recant-s2lal --restart OUT.md CACHE.tsv [candidates|report]` | `recant-s2lal --restart-tsv OUT.tsv CACHE.tsv` | `recant-s2lal --cmos-caps OUT.tsv` | `recant-s2lal --point CELL FLAVOR VDD RAMP [buffer|own] [sine|N=<n>|meter|null|2lal]`
//!
//! Runs the S2LAL slice-1 checks and the energy-vs-ramp sweep of issue #88
//! (see `recant_spice::s2lal_sweep`), one ngspice run at a time, and writes
//! the markdown report of `recant_spice::s2lal_report` to OUT.md. With
//! CACHE.tsv, finished runs are kept there and a stopped sweep resumes
//! (delete the file after changing the code). `--slice2` runs the
//! slice-2 sweep of issue #269 (`recant_spice::lal2_sweep`: 2LAL cells,
//! harmonic clocks, the waveform/crowbar loss) and writes
//! `recant_spice::lal2_report`. `--vdd-flavor` runs the Vdd × flavor sweep
//! of issue #16 (`recant_spice::vdd_flavor`) and writes
//! `recant_spice::vdd_flavor_report`. SEL splits it across processes
//! (`recant_spice::vdd_flavor_candidates::Selection`): a comma list of
//! flavors runs only their grid; a comma list of ramps (seconds) runs the
//! candidates of those clocks from a cache holding the whole grid (add
//! `nocswap` to leave the CSWAP out: provisional picks; add `bank=<i>` to
//! run the harmonic stage with bank `i` of
//! `vdd_flavor_candidates::harmonic_banks` only). Each process
//! writes its own cache; join them, then run once without SEL (or with
//! `report`: from the cache only, simulating nothing) for the report.
//! `--ring` runs the 2LAL retention ring of issue #274
//! (`recant_spice::lal2_ring`) at the retention pick read from the Vdd ×
//! flavor cache VF_CACHE.tsv (not written), keeps its runs in CACHE.tsv
//! and writes `recant_spice::lal2_ring_report`, then the helper-clamp
//! generators at the picks (`recant_spice::lal2_clampgen_report`); it
//! fails unless the ring holds at every corner and temperature and every
//! generator run finishes. `--wires` runs the wire-loaded 2LAL stages of
//! issue #17 (`recant_spice::lal2_wire_run`) at the #16 picks read from
//! VF_CACHE.tsv (not written) and writes `recant_spice::lal2_wire_report`;
//! it reports the margins and fails only if a run fails (a tool error).
//! `--pick-wires` runs the #16 pick rule with the #17 stage wires (issue
//! #20, `recant_spice::vdd_flavor_wire`), the #16 results read from
//! VF_CACHE.tsv (not written), its runs kept in CACHE.tsv, and writes
//! `recant_spice::vdd_flavor_wire_report`. SEL is a comma list: ramps in
//! seconds (default every pick ramp), `full=length` or `full=coupling`
//! (only that whole-rule probe), `report` (from the cache only). A clock
//! without a pick is a result; it fails only if a run could not finish.
//! `--datapath` runs the 2LAL prefix bit-slice and the register-file row
//! of issue #20 (`recant_spice::lal2_prefix_report`,
//! `recant_spice::lal2_rf_report`) at the #290 picks with their wires and
//! writes their report; the runs and the #16 shifts are kept in CACHE.tsv
//! (`report`: from the cache only); it fails if a run fails a check or
//! could not finish. `--datapath-tsv` writes the same runs' measured
//! summary (`recant_spice::lal2_datapath_tsv`, the input of the stage-2
//! energy parameters of issue #23) from the cache alone, simulating
//! nothing; it fails if a planned run is not in the cache.
//! `--front` runs at most LIMIT new runs of the issue #419 deck DECK
//! (`recant_spice::lal2_front_report::Deck::name`: `1a-p1`, `1b`,
//! `dec5_31`, …; a batch, resumable from CACHE.tsv) and counts that deck's
//! points; with `report` (or no DECK) it writes the report of every #419
//! run in the cache, simulating nothing; it fails if a point in scope
//! (`Deck::in_scope`) is missing (a point that is not functional is
//! reported as such). `--front-tsv`
//! writes their measured rows (`recant_spice::lal2_front_tsv`) from the
//! cache alone.
//! `--restart` runs the 2LAL domain stop and restart of issue #301
//! (`recant_spice::lal2_restart_report`): the candidate sequences at TT
//! 25 °C (`candidates`: only these), then the chosen one and the
//! reference at every corner and temperature and the chosen one at the
//! pick rule's droop (one supply step lower), kept in CACHE.tsv
//! (`report`: from the cache only); it fails if a run of the chosen
//! sequence is not functional or over the pick rule's margin (at the
//! droop: not functional), or a planned run is missing.
//! `--restart-tsv` writes those runs' measured summary
//! (`recant_spice::lal2_restart_tsv`, the input of the core model's
//! idle-stopped row, #363) from the cache alone, simulating nothing; it
//! fails if a planned run is not in the cache.
//! `--cmos-caps` measures the CMOS cells' capacitance of the total k_C
//! (`recant_spice::cmos_cap`, issue #17) into OUT.tsv. `--point`
//! runs one cell and prints its result. Needs the tools of
//! `scripts/spice/setup.sh` (`RECANT_TOOLS`, default in
//! `config/tools-dir`). Exits 1 if a check fails.

use std::path::PathBuf;
use std::process::ExitCode;

use recant_spice::asap7::{self, Flavor};
use recant_spice::clocks::{Shape, Timing};
use recant_spice::harmonic::Bank;
use recant_spice::lal2::Family;
use recant_spice::lal2_deck_record::{self, Table};
use recant_spice::s2lal::Cell;
use recant_spice::s2lal_cache::Cache;
use recant_spice::s2lal_load::Fanout;
use recant_spice::s2lal_report;
use recant_spice::s2lal_sweep::{self, Bench};
use recant_spice::vdd_flavor_candidates::{self, Selection};
use recant_spice::vdd_flavor_wire_report::FullProbe;
use recant_spice::wire::Rc;
use recant_spice::{
    cmos_cap, lal2_clampgen_report, lal2_datapath_tsv, lal2_front_md, lal2_front_report,
    lal2_front_tsv, lal2_prefix_report, lal2_report, lal2_restart_report, lal2_restart_tsv,
    lal2_rf_report, lal2_ring_report, lal2_sweep, lal2_wire_report, lal2_wire_run, vdd_flavor_pick,
    vdd_flavor_report, vdd_flavor_wire_report, wire_nets, wire_preset,
};

const USAGE: &str = "usage: recant-s2lal OUT.md [CACHE.tsv] | recant-s2lal --slice2 OUT.md [CACHE.tsv] | recant-s2lal --vdd-flavor OUT.md CACHE.tsv [SEL] | recant-s2lal --ring OUT.md VF_CACHE.tsv CACHE.tsv | recant-s2lal --wires OUT.md VF_CACHE.tsv | recant-s2lal --pick-wires OUT.md VF_CACHE.tsv CACHE.tsv [SEL] | recant-s2lal --datapath OUT.md CACHE.tsv [report] | recant-s2lal --datapath-tsv OUT.tsv CACHE.tsv | recant-s2lal --front OUT.md CACHE.tsv [report|DECK LIMIT] | recant-s2lal --front-tsv OUT.tsv CACHE.tsv | recant-s2lal --restart OUT.md CACHE.tsv [candidates|report] | recant-s2lal --restart-tsv OUT.tsv CACHE.tsv | recant-s2lal --cmos-caps OUT.tsv | recant-s2lal --point CELL FLAVOR VDD RAMP [buffer|own] [sine|N=<n>|meter|null|2lal]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("--point") if args.len() >= 5 => point(&args[1..]),
        Some("--slice2") if (2..=3).contains(&args.len()) => slice2(&args[1], args.get(2)),
        Some("--vdd-flavor") if (3..=4).contains(&args.len()) => {
            vdd_flavor(&args[1], &args[2], args.get(3))
        }
        Some("--ring") if args.len() == 4 => ring(&args[1], &args[2], &args[3]),
        Some("--wires") if args.len() == 3 => wires(&args[1], &args[2]),
        Some("--pick-wires") if (4..=5).contains(&args.len()) => {
            pick_wires(&args[1], &args[2], &args[3], args.get(4))
        }
        Some("--datapath") if (3..=4).contains(&args.len()) => {
            datapath(&args[1], &args[2], args.get(3))
        }
        Some("--datapath-tsv") if args.len() == 3 => datapath_tsv(&args[1], &args[2]),
        Some("--front") if (3..=5).contains(&args.len()) => {
            front(&args[1], &args[2], args.get(3), args.get(4))
        }
        Some("--front-tsv") if args.len() == 3 => front_tsv(&args[1], &args[2]),
        Some("--restart-tsv") if args.len() == 3 => restart_tsv(&args[1], &args[2]),
        Some("--restart") if (3..=4).contains(&args.len()) => {
            restart(&args[1], &args[2], args.get(3))
        }
        Some("--cmos-caps") if args.len() == 2 => cmos_caps(&args[1]),
        Some(p) if !p.starts_with('-') && args.len() <= 2 => report(p, args.get(1)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn flavor(s: &str) -> Result<Flavor, String> {
    Flavor::ALL
        .into_iter()
        .find(|f| f.lib().eq_ignore_ascii_case(s))
        .ok_or(format!("unknown flavor {s}"))
}

fn point(a: &[String]) -> Result<bool, String> {
    let cell = Cell::ALL
        .into_iter()
        .find(|c| c.name() == a[0])
        .ok_or(format!("unknown cell {}", a[0]))?;
    let flavor = flavor(&a[1])?;
    let num = |s: &str| s.parse::<f64>().map_err(|e| format!("{s}: {e}"));
    let opt = |k: &str| a[4..].iter().any(|x| x == k);
    let mut t = Timing::new(num(&a[2])?, num(&a[3])?);
    if opt("sine") {
        t = t.with_shape(Shape::FlatTopSine);
    }
    if let Some(n) = a[4..].iter().find_map(|x| x.strip_prefix("N=")) {
        let n = n.parse::<usize>().map_err(|e| format!("N={n}: {e}"))?;
        t = t.with_shape(Shape::Harmonic(Bank::ideal(n)));
    }
    let fam = if opt("2lal") {
        Family::Lal2
    } else {
        Family::S2lal
    };
    let l = if opt("own") {
        Fanout::Own
    } else {
        Fanout::Buffer
    };
    let b = Bench::load(&asap7::tools_dir(), flavor)?.of_family(fam);
    let start = std::time::Instant::now();
    let o = b.run(cell, &t, l, opt("meter"), opt("null"))?;
    let c = o.clocks();
    println!(
        "{} {} {} {} {} V ramp {:e} s: {:.4} aJ/op (clocks {:.4e} / {:.4e} J, data net {:.3e}, supply net {:.3e}), \
swing {:.4} ({}), track {:?}, devices {:?}, loads {:.3e}, {} points, {:.1} s",
        fam.name(),
        cell.name(),
        a[1],
        l.name(),
        t.vdd,
        t.ramp,
        o.per_op() * 1e18,
        c.delivered,
        c.returned,
        o.data.net(),
        o.supply.net(),
        o.swing_error,
        o.worst,
        o.track,
        o.devices,
        o.loads,
        o.points,
        start.elapsed().as_secs_f64()
    );
    Ok(o.functional() && o.tracks())
}

fn slice2(path: &str, cache: Option<&String>) -> Result<bool, String> {
    let mut c = Cache::open(cache.map(PathBuf::from))?;
    eprintln!("{} cached results", c.len());
    let r = lal2_sweep::run_all(&asap7::tools_dir(), &mut c, |line| eprintln!("{line}"))?;
    std::fs::write(path, lal2_report::render(&r)).map_err(|e| format!("{path}: {e}"))?;
    Ok(lal2_report::functional_pass(&r))
}

fn vdd_flavor(path: &str, cache: &str, sel: Option<&String>) -> Result<bool, String> {
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    eprintln!("{} cached results", c.len());
    let sel = match sel.map(String::as_str) {
        None => Selection::All,
        Some("report") => {
            c.freeze();
            Selection::All
        }
        Some(s) => {
            let cswap = !s.split(',').any(|x| x == "nocswap");
            let bank = s
                .split(',')
                .find_map(|x| x.strip_prefix("bank="))
                .map(|b| b.parse::<usize>().map_err(|e| format!("bank={b}: {e}")))
                .transpose()?;
            let items: Vec<&str> = s
                .split(',')
                .filter(|x| *x != "nocswap" && !x.starts_with("bank="))
                .collect();
            match items.iter().map(|x| x.parse::<f64>()).collect() {
                Ok(ramps) => Selection::Ramps(ramps, cswap, bank),
                Err(_) => {
                    Selection::Grid(items.iter().map(|x| flavor(x)).collect::<Result<_, _>>()?)
                }
            }
        }
    };
    let log = |line: &str| eprintln!("{line}");
    let r = vdd_flavor_candidates::run_all(&asap7::tools_dir(), &mut c, &sel, &log)?;
    if sel != Selection::All {
        return Ok(true);
    }
    std::fs::write(path, vdd_flavor_report::render(&r)).map_err(|e| format!("{path}: {e}"))?;
    Ok(vdd_flavor_report::picked(&r))
}

fn ring(path: &str, vf: &str, cache: &str) -> Result<bool, String> {
    let mut v = Cache::open(Some(PathBuf::from(vf)))?;
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    let log = |line: &str| eprintln!("{line}");
    let tools = asap7::tools_dir();
    let r = lal2_ring_report::picks(&tools, &mut v, &log)?;
    let ring = lal2_ring_report::run_all(&tools, &r, &mut c, &log)?;
    let gens = lal2_clampgen_report::run_all(&tools, &r, &mut c, &log)?;
    let gate = lal2_clampgen_report::per_clamp_gate(&r, &gens);
    let text = lal2_ring_report::render(&ring, gate) + &lal2_clampgen_report::render(&r, &gens);
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))?;
    Ok(ring.holds_everywhere() && gens.iter().all(|g| g.generator.is_some()))
}

fn wires(path: &str, vf: &str) -> Result<bool, String> {
    let mut v = Cache::open(Some(PathBuf::from(vf)))?;
    let log = |line: &str| eprintln!("{line}");
    let tools = asap7::tools_dir();
    let r = lal2_ring_report::picks(&tools, &mut v, &log)?;
    let rows = wire_nets::parse(lal2_wire_report::NETS)?;
    let x = lal2_wire_run::run_all(&tools, &r, &mut v, &rows, &Rc::asap7(), &log)?;
    std::fs::write(path, lal2_wire_report::render(&x)?).map_err(|e| format!("{path}: {e}"))?;
    Ok(x.runs.len() == x.jobs)
}

fn pick_wires(path: &str, vf: &str, cache: &str, sel: Option<&String>) -> Result<bool, String> {
    let mut v = Cache::open(Some(PathBuf::from(vf)))?;
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    let mut ramps = vdd_flavor_pick::PICK_RAMPS.to_vec();
    let mut full = FullProbe::ALL.to_vec();
    for x in sel
        .map_or("", String::as_str)
        .split(',')
        .filter(|x| !x.is_empty())
    {
        match x {
            "report" => c.freeze(),
            "full=length" => full = vec![FullProbe::Length],
            "full=coupling" => full = vec![FullProbe::Coupling],
            _ => {
                let r = x.parse::<f64>().map_err(|e| format!("{x}: {e}"))?;
                if ramps.len() == vdd_flavor_pick::PICK_RAMPS.len() {
                    ramps.clear();
                }
                ramps.push(r);
            }
        }
    }
    let log = |line: &str| eprintln!("{line}");
    let tools = asap7::tools_dir();
    let x = vdd_flavor_wire_report::run_all(&tools, &mut v, &mut c, (&ramps, &full), &log)?;
    std::fs::write(path, vdd_flavor_wire_report::render(&x)).map_err(|e| format!("{path}: {e}"))?;
    Ok(vdd_flavor_wire_report::errors(&x) == 0)
}

fn datapath(path: &str, cache: &str, sel: Option<&String>) -> Result<bool, String> {
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    if sel.is_some_and(|s| s == "report") {
        c.freeze();
    }
    let log = |line: &str| eprintln!("{line}");
    let rows = lal2_rf_report::run_all(&asap7::tools_dir(), &mut c, &log)?;
    let runs = lal2_prefix_report::run_all(&asap7::tools_dir(), &mut c, &log)?;
    let text = lal2_prefix_report::render(&runs) + "\n" + &lal2_rf_report::render(&rows);
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))?;
    let missing =
        lal2_prefix_report::planned() - runs.len() + lal2_rf_report::planned() - rows.len();
    Ok(missing + lal2_prefix_report::failures(&runs) + lal2_rf_report::failures(&rows) == 0)
}

/// The #419 runs in the cache, after running at most `limit` new runs of
/// the deck named `sel` (none, or `report`: the cache only).
fn front_runs(
    cache: &str,
    sel: Option<&String>,
    limit: Option<&String>,
) -> Result<Vec<lal2_front_report::DeckRun>, String> {
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    let log = |line: &str| eprintln!("{line}");
    let decks = lal2_front_report::decks();
    if let Some(name) = sel.filter(|s| *s != "report") {
        let d = decks.iter().find(|d| d.name() == *name);
        let d = d.ok_or(format!("--front: no deck {name}"))?;
        let n = limit.map_or(Ok(usize::MAX), |l| {
            l.parse().map_err(|_| format!("--front: limit {l}"))
        })?;
        let done = lal2_front_report::run(&asap7::tools_dir(), &mut c, *d, n, &log)?;
        if limit.is_some() {
            // a batch: its own deck's points only, no report
            return Ok(done);
        }
    }
    c.freeze();
    let mut out = Vec::new();
    for d in decks {
        out.extend(lal2_front_report::run(
            &asap7::tools_dir(),
            &mut c,
            d,
            0,
            &log,
        )?);
    }
    Ok(out)
}

fn front(
    path: &str,
    cache: &str,
    sel: Option<&String>,
    limit: Option<&String>,
) -> Result<bool, String> {
    let runs = front_runs(cache, sel, limit)?;
    if limit.is_some() {
        let f = runs
            .iter()
            .filter(|d| d.runs.iter().any(|r| !r.1.o.functional()))
            .count();
        eprintln!(
            "batch: {} points of the deck in the cache, {f} failing a check",
            runs.len()
        );
        return Ok(f == 0);
    }
    std::fs::write(path, lal2_front_md::render(&runs)?).map_err(|e| format!("{path}: {e}"))?;
    // the points in scope must all be in the cache; a point failing a
    // check is a finding the report marks, not a failed command
    let planned: usize = lal2_front_report::decks()
        .iter()
        .map(|d| d.planned().len())
        .sum();
    let have = runs.iter().filter(|d| d.deck.in_scope(&d.at)).count();
    let failed = runs
        .iter()
        .filter(|d| d.runs.iter().any(|r| !r.1.o.functional()))
        .count();
    eprintln!(
        "{have} of {planned} points in scope in the cache ({} in all), {failed} not functional",
        runs.len()
    );
    Ok(have == planned)
}

fn front_tsv(path: &str, cache: &str) -> Result<bool, String> {
    let runs = front_runs(cache, None, None)?;
    let name = std::path::Path::new(cache)
        .file_name()
        .map_or(cache.into(), |n| n.to_string_lossy());
    let labels = lal2_deck_record::front_labels(&runs);
    let decks = deck_lines(cache, Table::Front, &labels)?;
    std::fs::write(path, lal2_front_tsv::table(&runs, &name, &decks))
        .map_err(|e| format!("{path}: {e}"))?;
    Ok(true)
}

/// The deck record lines of `labels` of `table`, with each flavor's bench
/// devices (read from `cache`, frozen).
fn deck_lines(cache: &str, table: Table, labels: &[String]) -> Result<String, String> {
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    c.freeze();
    let tools = asap7::tools_dir();
    let typical = recant_spice::vdd_flavor::Cond::TYPICAL;
    let mut pair = |f| {
        Ok(recant_spice::vdd_flavor::bench(&tools, &mut c, f, typical)?
            .setup
            .pair)
    };
    lal2_deck_record::lines(table, labels, &mut pair)
}

fn restart(path: &str, cache: &str, sel: Option<&String>) -> Result<bool, String> {
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    let sel = match sel.map(String::as_str) {
        Some("candidates") => lal2_restart_report::Sel::Candidates,
        Some("report") => {
            c.freeze();
            lal2_restart_report::Sel::All
        }
        None => lal2_restart_report::Sel::All,
        Some(x) => return Err(format!("--restart: unknown selection {x}")),
    };
    let log = |line: &str| eprintln!("{line}");
    let runs = lal2_restart_report::run_all(&asap7::tools_dir(), &mut c, sel, &log)?;
    let text = lal2_restart_report::render(&runs);
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))?;
    let planned = lal2_restart_report::planned(sel);
    Ok(runs.len() == planned && lal2_restart_report::failures(&runs) == 0)
}

fn restart_tsv(path: &str, cache: &str) -> Result<bool, String> {
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    c.freeze();
    let log = |line: &str| eprintln!("{line}");
    let sel = lal2_restart_report::Sel::All;
    let runs = lal2_restart_report::run_all(&asap7::tools_dir(), &mut c, sel, &log)?;
    if runs.len() != lal2_restart_report::planned(sel) {
        return Err(format!("{cache}: not every planned run is in the cache"));
    }
    let name = std::path::Path::new(cache)
        .file_name()
        .map_or(cache.into(), |n| n.to_string_lossy());
    let decks = deck_lines(
        cache,
        Table::Restart,
        &lal2_deck_record::restart_labels(&runs),
    )?;
    let text = lal2_restart_tsv::table(&lal2_restart_tsv::rows(&runs)?, &name, &decks);
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))?;
    Ok(true)
}

fn datapath_tsv(path: &str, cache: &str) -> Result<bool, String> {
    let mut c = Cache::open(Some(PathBuf::from(cache)))?;
    c.freeze();
    let log = |line: &str| eprintln!("{line}");
    let rows = lal2_rf_report::run_all(&asap7::tools_dir(), &mut c, &log)?;
    let runs = lal2_prefix_report::run_all(&asap7::tools_dir(), &mut c, &log)?;
    if runs.len() != lal2_prefix_report::planned() || rows.len() != lal2_rf_report::planned() {
        return Err(format!("{cache}: not every planned run is in the cache"));
    }
    let name = std::path::Path::new(cache)
        .file_name()
        .map_or(cache.into(), |n| n.to_string_lossy());
    let labels = lal2_deck_record::datapath_labels(&runs, &rows);
    let decks = deck_lines(cache, Table::Datapath, &labels)?;
    let text = lal2_datapath_tsv::table(&runs, &rows, &name, &decks);
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))?;
    Ok(true)
}

/// The platform Liberty file (gzipped NLDM) of each CMOS cell's group.
const CMOS_LIBERTY: [(&str, &str); 2] = [
    ("BUFx2", "INVBUF_{f}_TT_nldm_220122"),
    ("AND2x2", "SIMPLE_{f}_TT_nldm_211120"),
];

fn cmos_caps(path: &str) -> Result<bool, String> {
    let t = asap7::tools_dir();
    let r = wire_preset::tau_row(lal2_wire_report::TAU)?;
    let shift = (r.num("dvtshift_n_v")?, r.num("dvtshift_p_v")?);
    let (f, vdd, temp) = (
        wire_preset::FLAVOR,
        recant_spice::tgate_tau::VDD,
        r.num("temp_c")?,
    );
    let case = asap7::Case::load(&t, f, "TT")?;
    let tools = case.tools(shift)?;
    let pex = format!("asap7-lib/pex_{}.sp", f.suffix());
    let netlist = std::fs::read_to_string(t.join(&pex)).map_err(|e| format!("{pex}: {e}"))?;
    let mut rows = Vec::new();
    let mut libs = Vec::new();
    for (base, group) in CMOS_LIBERTY {
        let cell = wire_preset::cmos_cell(base, f);
        let rel = format!(
            "src/orfs/flow/platforms/asap7/lib/NLDM/asap7sc7p5t_{}.lib.gz",
            group.replace("{f}", f.lib())
        );
        let gz = std::process::Command::new("gzip")
            .arg("-dc")
            .arg(t.join(&rel))
            .output()
            .map_err(|e| format!("gzip {rel}: {e}"))?;
        let lib = String::from_utf8(gz.stdout).map_err(|e| format!("{rel}: {e}"))?;
        if !gz.status.success() || !lib.contains("capacitive_load_unit (1,ff);") {
            return Err(format!("{rel}: not a Liberty file in fF"));
        }
        let c_in: f64 = recant_spice::liberty::pin_capacitance(&lib, &cell, "A")
            .and_then(|c| c.parse().ok())
            .ok_or(format!("no pin A capacitance of {cell} in {rel}"))?;
        let c_self = cmos_cap::measure_self(&tools.tools, &netlist, &cell, vdd, temp)?;
        eprintln!(
            "{cell}: C_in {c_in:.4} fF (Liberty), C_self {:.4} fF",
            c_self * 1e15
        );
        rows.push(cmos_cap::row(
            &cell,
            f.lib(),
            "TT",
            temp,
            vdd,
            (c_in * 1e-15, c_self),
        ));
        libs.push(rel);
    }
    let head = format!(
        "CMOS cell capacitance (issue #17), written by recant-s2lal --cmos-caps: c_in_f the pin A\n\
         capacitance of {}; c_self_f ngspice .ac on the ASAP7 PEX cells ({pex}),\n\
         {} TT cards with the #94 fitted shifts ({:.4} / {:.4} V)",
        libs.join(" and "),
        f.lib(),
        shift.0,
        shift.1
    );
    std::fs::write(path, cmos_cap::tsv(&head, &rows)).map_err(|e| format!("{path}: {e}"))?;
    Ok(true)
}

fn report(path: &str, cache: Option<&String>) -> Result<bool, String> {
    let mut c = Cache::open(cache.map(PathBuf::from))?;
    eprintln!("{} cached results", c.len());
    let r = s2lal_sweep::run_all(&asap7::tools_dir(), &mut c, |line| eprintln!("{line}"))?;
    std::fs::write(path, s2lal_report::render(&r)).map_err(|e| format!("{path}: {e}"))?;
    Ok(s2lal_report::checks_pass(&r) && s2lal_report::functional_pass(&r))
}
