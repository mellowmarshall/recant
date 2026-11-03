//! The ngspice transient runner of the S2LAL benches (issue #88): run a
//! deck, read the waveforms it writes with `wrdata`, and the energy of a
//! source over a window.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::deck::Tools;
use crate::devices;
use crate::energy::{self, Flow, Table};
use crate::ngspice;

/// `abstol` of the transient decks, amperes (overrides the header's 1e-18,
/// which is meant for DC leakage; with metering sources on the device
/// bodies, whose currents are near 1e-27 A, the transient then fails with
/// "timestep too small"). At this level the energy error is below
/// 1e-15 A × 0.7 V × 100 ns ≈ 1e-22 J per run.
pub const TRAN_ABSTOL: f64 = 1e-15;

/// OpenMP threads of the transient runs (the tools' `spinit` sets 8, which
/// ignores `OMP_NUM_THREADS`; the host is shared).
pub const NGSPICE_THREADS: usize = 2;

static SEQ: AtomicUsize = AtomicUsize::new(0);

/// Run a transient deck: `body` (elements; the supply `Vdd vdd 0 <vdd>`
/// comes from the header) from 0 to `tstop` with largest step `tmax`,
/// writing `vectors` with `wrdata`. Fails unless the waveform reaches
/// `tstop`. If ngspice stops with "timestep too small" (seen once, on a data
/// rail of the sinusoidal bench, where the sampled `max` of two sinusoids
/// has a kink), the run is repeated once with half the largest step.
#[allow(clippy::too_many_arguments)]
pub fn transient(
    tools: &Tools,
    title: &str,
    temp: f64,
    vdd: f64,
    body: &str,
    tstop: f64,
    tmax: f64,
    vectors: &[String],
) -> Result<Table, String> {
    match transient_once(tools, title, temp, vdd, body, tstop, tmax, vectors) {
        Err(e) if e.contains("Timestep too small") => {
            transient_once(tools, title, temp, vdd, body, tstop, 0.5 * tmax, vectors)
                .map_err(|e2| format!("{e2}\n(after a first failure: {e})"))
        }
        r => r,
    }
}

#[allow(clippy::too_many_arguments)]
fn transient_once(
    tools: &Tools,
    title: &str,
    temp: f64,
    vdd: f64,
    body: &str,
    tstop: f64,
    tmax: f64,
    vectors: &[String],
) -> Result<Table, String> {
    let path = std::env::temp_dir().join(format!(
        "recant-s2lal-{}-{}.txt",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let deck = format!(
        "{}.options abstol={TRAN_ABSTOL:e}\n{body}{}",
        devices::header(tools, title, temp, vdd),
        devices::control(
            tools,
            &format!(
                "set num_threads={NGSPICE_THREADS}\nreset\nset wr_singlescale\nset wr_vecnames\n\
option numdgt=12\ntran {tmax:e} {tstop:e} 0 {tmax:e}\nwrdata {} {}\n",
                path.display(),
                vectors.join(" ")
            )
        )
    );
    let out = ngspice::run(&tools.ngspice, &tools.lib_dir, &deck).map_err(|e| e.to_string());
    let text = std::fs::read_to_string(&path);
    let _ = std::fs::remove_file(&path);
    let out = out?;
    let table = energy::parse(&text.map_err(|e| format!("no waveform ({e}):\n{out}"))?)?;
    let end = table["time"].last().copied().unwrap_or(0.0);
    if end < tstop * (1.0 - 1e-9) {
        return Err(format!(
            "{title}: run stopped at {end:e} s of {tstop:e} s:\n{out}"
        ));
    }
    Ok(table)
}

/// A column of `t`, or an error naming it.
pub fn col<'a>(t: &'a Table, name: &str) -> Result<&'a [f64], String> {
    t.get(name)
        .map(Vec::as_slice)
        .ok_or(format!("no {name} in the waveform"))
}

/// The energy flow of source `V<name>` at node `node` over `[t0, t1]`.
pub fn source_flow(t: &Table, name: &str, node: &str, t0: f64, t1: f64) -> Result<Flow, String> {
    let i = col(t, &format!("i({})", name.to_ascii_lowercase()))?;
    let time = col(t, "time")?;
    let v = col(t, &format!("v({node})"))?;
    Ok(energy::integrate(time, v, i, -1.0, t0, t1))
}
