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
/// ignores `OMP_NUM_THREADS`). Measured on MSIGaming (i7-12700KF, 20
/// threads; issue #326, 2026-11-07), one run alone, other agents' load
/// 5–16: the 8-phase co-sim (10 MHz, random, 7 cycles) takes 4:16 at 2
/// threads, 2:34 at 4, 3:06 at 8 and 6:19 at 16; the closed loop's cycle
/// about 41 s, 20–26 s, 24 s and 53 s. Several runs at once: four 8-phase
/// runs take 324 s at 4 threads and 363 s at 2; the eight block runs take
/// 226 s at 4 threads (five at a time) and 206 s at 2 (all eight at once).
/// Every count gives the same waveform, byte for byte. KLU (`option klu`)
/// is not used: it stops the block, the 8-phase and the closed-loop decks
/// with "timestep too small".
pub const NGSPICE_THREADS: usize = 4;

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
    transient_on(
        tools,
        (title, temp, vdd),
        body,
        (tstop, tmax, NGSPICE_THREADS),
        vectors,
    )
}

/// [`transient`] at `threads` OpenMP threads (issue #517: a small cell
/// bench runs single-threaded; the waveform is the same at every count).
pub fn transient_on(
    tools: &Tools,
    (title, temp, vdd): (&str, f64, f64),
    body: &str,
    (tstop, tmax, threads): (f64, f64, usize),
    vectors: &[String],
) -> Result<Table, String> {
    let r = Run {
        title,
        temp,
        vdd,
        tstop,
        tmax,
        saved: None,
    };
    steered_threads(tools, &r, threads, body, ("", ""), vectors).map(|x| x.0)
}

/// One transient run's settings.
pub struct Run<'a> {
    /// The deck's title.
    pub title: &'a str,
    /// Temperature, °C.
    pub temp: f64,
    /// Supply, V.
    pub vdd: f64,
    /// End, s.
    pub tstop: f64,
    /// Largest step, s.
    pub tmax: f64,
    /// The vectors ngspice keeps: `None` every node's and branch's (its
    /// default); `Some(read)` only the vectors written and `read`, the
    /// vectors the `.control` lines read (a `save` line before `tran`).
    /// Kept vectors are output only: the solution and its time steps are
    /// the same either way, and a run keeps far less memory (issue #330).
    pub saved: Option<&'a [String]>,
}

/// The `save` line of run `r` writing `vectors` (none if it keeps every
/// vector): the written vectors, then each vector read that is not
/// written. ngspice always keeps `time`, the scale.
fn save(r: &Run, vectors: &[String]) -> String {
    let Some(read) = r.saved else {
        return String::new();
    };
    let mut v: Vec<&str> = vectors
        .iter()
        .filter(|x| *x != "time")
        .map(String::as_str)
        .collect();
    for x in read {
        if !v.contains(&x.as_str()) {
            v.push(x);
        }
    }
    // ngspice takes a bounded number of words per command; `save` lines
    // accumulate (issue #724: a ballasted 8-phase deck keeps > 1000)
    v.chunks(SAVE_WORDS)
        .map(|c| format!("save {}\n", c.join(" ")))
        .collect()
}

/// The vectors per `save` line.
pub const SAVE_WORDS: usize = 400;

/// Run a transient deck as [`transient`], with the `.control` lines
/// `steer.0` before the `tran` command and `steer.1` after it (a paused run
/// steered by `stop`, `alter` and `resume`): the waveform and ngspice's
/// output. After "timestep too small" the run is repeated once with half
/// the largest step.
pub fn steered(
    tools: &Tools,
    r: &Run,
    body: &str,
    steer: (&str, &str),
    vectors: &[String],
) -> Result<(Table, String), String> {
    steered_threads(tools, r, NGSPICE_THREADS, body, steer, vectors)
}

/// [`steered`] with an explicit OpenMP thread count `threads` (e.g. `1` for
/// small device-only decks where many runs execute concurrently).
pub fn steered_threads(
    tools: &Tools,
    r: &Run,
    threads: usize,
    body: &str,
    steer: (&str, &str),
    vectors: &[String],
) -> Result<(Table, String), String> {
    steered_mode(tools, r, (threads, None), body, steer, vectors)
}

/// [`steered_threads`] running `tran <tstep> <tstop> 0 <tmax> uic` (issue
/// #803: skips the transient DC operating point when the deck carries a
/// complete `.ic`). Rejects non-finite, non-positive, or `> r.tmax` `tstep`.
/// After `Timestep too small` at the initial timepoint (`t <= tstep`), retries
/// once with `tstep` widened by `5×` (capped at `r.tmax`, keeping `r.tmax`);
/// mid-run failures halve `r.tmax` and clamp `tstep` to it (`#805`).
pub fn steered_uic(
    tools: &Tools,
    r: &Run,
    (threads, tstep): (usize, f64),
    body: &str,
    steer: (&str, &str),
    vectors: &[String],
) -> Result<(Table, String), String> {
    if !tstep.is_finite() || tstep <= 0.0 || tstep > r.tmax {
        return Err(format!(
            "invalid uic tstep {tstep:e} (must be finite, > 0, and <= tmax {:e})",
            r.tmax
        ));
    }
    steered_mode(tools, r, (threads, Some(tstep)), body, steer, vectors)
}

/// Multiplier applied to `uic_tstep` when a `tran ... uic` run aborts with
/// `Timestep too small` at the initial timepoint (`t <= tstep`, `#805`).
const UIC_RETRY_MULT: f64 = 5.0;

/// Whether a `Timestep too small` error from a `uic` run occurred at the
/// initial timepoint (`initial timepoint` or `time = <t>` with `t <= tstep` on
/// a `Timestep too small` line).
fn is_initial_uic_abort(err: &str, tstep: f64) -> bool {
    for line in err.lines() {
        if !line.contains("Timestep too small") {
            continue;
        }
        if line.contains("initial timepoint") {
            return true;
        }
        if let Some((_, rest)) = line.split_once("time =") {
            let tok = rest
                .trim_start()
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == ':')
                .next()
                .unwrap_or("");
            if let Ok(t) = tok.parse::<f64>()
                && t.is_finite()
                && t >= 0.0
                && t <= tstep * 1.001
            {
                return true;
            }
        }
    }
    false
}

/// Retry `(tmax, uic_tstep)` after a `Timestep too small` failure.
/// On an initial-timepoint `uic` abort (`t <= tstep`), widen `tstep` by
/// [`UIC_RETRY_MULT`] (capped at `tmax`) while keeping `tmax` unchanged;
/// otherwise halve `tmax` and clamp any `uic_tstep` to it.
fn retry_params(tmax: f64, uic_tstep: Option<f64>, err: &str) -> (f64, Option<f64>) {
    if let Some(s) = uic_tstep
        && is_initial_uic_abort(err, s)
    {
        let wider = (s * UIC_RETRY_MULT).min(tmax);
        if wider > s {
            return (tmax, Some(wider));
        }
    }
    let half = 0.5 * tmax;
    (half, uic_tstep.map(|s| s.min(half)))
}

/// Shared retry wrapper for [`steered_threads`] and [`steered_uic`].
fn steered_mode(
    tools: &Tools,
    r: &Run,
    (threads, uic_tstep): (usize, Option<f64>),
    body: &str,
    steer: (&str, &str),
    vectors: &[String],
) -> Result<(Table, String), String> {
    match steered_once(tools, r, (threads, r.tmax, uic_tstep), body, steer, vectors) {
        Err(e) if e.contains("Timestep too small") => {
            let (retry_tmax, retry_tstep) = retry_params(r.tmax, uic_tstep, &e);
            steered_once(
                tools,
                r,
                (threads, retry_tmax, retry_tstep),
                body,
                steer,
                vectors,
            )
            .map_err(|e2| format!("{e2}\n(after a first failure: {e})"))
        }
        out => out,
    }
}

/// One run of [`steered_mode`] with `(threads, tmax, uic_tstep)`.
fn steered_once(
    tools: &Tools,
    r: &Run,
    (threads, tmax, uic_tstep): (usize, f64, Option<f64>),
    body: &str,
    steer: (&str, &str),
    vectors: &[String],
) -> Result<(Table, String), String> {
    let (title, tstop) = (r.title, r.tstop);
    let path = std::env::temp_dir().join(format!(
        "recant-s2lal-{}-{}.txt",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let deck = deck_threads(
        tools,
        r,
        (threads, tmax, uic_tstep),
        body,
        steer,
        &path,
        vectors,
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
    Ok((table, out))
}

/// The deck of one run of [`steered`] with largest step `tmax`, writing
/// `vectors` to `wave`: the run settings ([`NGSPICE_THREADS`], the vectors
/// kept) in its `.control` lines before `tran`.
#[cfg(test)]
fn deck(
    tools: &Tools,
    r: &Run,
    tmax: f64,
    body: &str,
    steer: (&str, &str),
    wave: &std::path::Path,
    vectors: &[String],
) -> String {
    deck_threads(
        tools,
        r,
        (NGSPICE_THREADS, tmax, None),
        body,
        steer,
        wave,
        vectors,
    )
}

/// The `tran` command line of a transient deck (non-`uic` stays byte-identical).
pub(crate) fn tran_line(tstop: f64, tmax: f64, uic_tstep: Option<f64>) -> String {
    match uic_tstep {
        None => format!("tran {tmax:e} {tstop:e} 0 {tmax:e}"),
        Some(tstep) => format!("tran {tstep:e} {tstop:e} 0 {tmax:e} uic"),
    }
}

fn deck_threads(
    tools: &Tools,
    r: &Run,
    (threads, tmax, uic_tstep): (usize, f64, Option<f64>),
    body: &str,
    steer: (&str, &str),
    wave: &std::path::Path,
    vectors: &[String],
) -> String {
    format!(
        "{}.options abstol={TRAN_ABSTOL:e}\n{body}{}",
        devices::header(tools, r.title, r.temp, r.vdd),
        devices::control(
            tools,
            &format!(
                "set num_threads={threads}\nreset\nset wr_singlescale\nset wr_vecnames\n\
option numdgt=12\n{}{}{}\n{}wrdata {} {}\n",
                save(r, vectors),
                steer.0,
                tran_line(r.tstop, tmax, uic_tstep),
                steer.1,
                wave.display(),
                vectors.join(" ")
            )
        )
    )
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The run settings reach the deck: the threads before `reset` and
    /// `tran`, the steering around `tran`, the waveform written last.
    #[test]
    fn the_run_settings_reach_the_deck() {
        let tools = Tools {
            ngspice: "ngspice".into(),
            lib_dir: "lib".into(),
            osdi: "b.osdi".into(),
            models: "m.lib".into(),
        };
        let r = Run {
            title: "t",
            temp: 25.0,
            vdd: 0.7,
            tstop: 1e-6,
            tmax: 2e-9,
            saved: None,
        };
        let steer = ("stop when time = 1e-7\n", "resume\n");
        let v = ["v(a)".to_string()];
        let d = deck(&tools, &r, 1e-9, "R1 a 0 1\n", steer, "w.txt".as_ref(), &v);
        assert!(d.contains(".options abstol=1e-15\nR1 a 0 1\n.control\npre_osdi b.osdi\n"));
        let lines: Vec<&str> = d.lines().collect();
        let at = |p: &str| {
            lines
                .iter()
                .position(|l| l.starts_with(p))
                .unwrap_or_else(|| panic!("no {p}"))
        };
        assert_eq!(
            lines[at("set num_threads")],
            format!("set num_threads={NGSPICE_THREADS}")
        );
        assert!(at("set num_threads") < at("reset") && at("reset") < at("tran "));
        assert_eq!(lines[at("tran ")], "tran 1e-9 1e-6 0 1e-9");
        assert!(at("stop when") < at("tran ") && at("tran ") < at("resume"));
        assert_eq!(lines[at("wrdata")], "wrdata w.txt v(a)");
        assert!(at("resume") < at("wrdata"));
        // the transient path ([`transient`]) steers nothing: the same
        // settings, `tran` right after them
        let d = deck(
            &tools,
            &r,
            1e-9,
            "R1 a 0 1\n",
            ("", ""),
            "w.txt".as_ref(),
            &v,
        );
        let c = &d[d.find(".control\n").expect("control")..];
        let want = format!(
            ".control\npre_osdi b.osdi\nset num_threads={NGSPICE_THREADS}\nreset\n\
set wr_singlescale\nset wr_vecnames\noption numdgt=12\ntran 1e-9 1e-6 0 1e-9\n\
wrdata w.txt v(a)\n.endc\n.end\n"
        );
        assert_eq!(c, want);
        // with a save list: every vector written and every vector the
        // steering reads, once, before the steering and `tran`; nothing
        // else (ngspice keeps `time` anyway)
        let read = ["v(q)".to_string(), "v(a)".to_string()];
        let kept = Run {
            saved: Some(&read),
            ..r
        };
        let v = ["time", "v(a)", "i(vph3)"].map(String::from);
        let d = deck(
            &tools,
            &kept,
            1e-9,
            "R1 a 0 1\n",
            steer,
            "w.txt".as_ref(),
            &v,
        );
        let lines: Vec<&str> = d.lines().collect();
        let save = lines
            .iter()
            .position(|l| l.starts_with("save "))
            .expect("a save line");
        assert_eq!(lines[save], "save v(a) i(vph3) v(q)");
        let stop = lines.iter().position(|l| l.starts_with("stop when"));
        assert!(save < stop.expect("steered"));
        let wrdata = lines
            .iter()
            .find(|l| l.starts_with("wrdata"))
            .expect("wrdata");
        for x in v.iter().chain(&read) {
            assert!(
                x == "time" || lines[save].split(' ').any(|w| w == x),
                "{x} written or read but not kept"
            );
            assert!(!x.starts_with("i(") || wrdata.contains(x.as_str()));
        }
    }

    #[test]
    fn save_splits_past_400_vectors() {
        let total = 2 * SAVE_WORDS + 50;
        let read: Vec<String> = (0..total).map(|i| format!("v(n{i})")).collect();
        let r = Run {
            title: "t",
            temp: 25.0,
            vdd: 0.7,
            tstop: 1e-6,
            tmax: 2e-9,
            saved: Some(&read),
        };
        let vectors = ["time".to_string(), "v(n0)".to_string(), "v(n1)".to_string()];
        let out = save(&r, &vectors);
        let save_lines: Vec<&str> = out.lines().collect();
        assert_eq!(save_lines.len(), 3);
        let mut seen = Vec::new();
        for (idx, line) in save_lines.iter().enumerate() {
            let words: Vec<&str> = line
                .strip_prefix("save ")
                .expect("save prefix")
                .split(' ')
                .collect();
            let want = if idx < 2 { SAVE_WORDS } else { 50 };
            assert_eq!(words.len(), want, "line {idx}");
            seen.extend(words);
        }
        assert_eq!(seen.len(), total);
        for name in &read {
            assert_eq!(
                seen.iter().filter(|&&w| w == name.as_str()).count(),
                1,
                "{name}"
            );
        }
    }

    #[test]
    fn uic_deck_emits_tstep_and_uic_without_changing_default() {
        let tools = Tools {
            ngspice: "ngspice".into(),
            lib_dir: "lib".into(),
            osdi: "b.osdi".into(),
            models: "m.lib".into(),
        };
        let r = Run {
            title: "t",
            temp: 25.0,
            vdd: 0.7,
            tstop: 1.6e-6,
            tmax: 1.220703125e-11,
            saved: None,
        };
        let v = ["v(a)".to_string()];
        let d_base = deck_threads(
            &tools,
            &r,
            (4, r.tmax, None),
            "R1 a 0 1\n",
            ("", ""),
            "w.txt".as_ref(),
            &v,
        );
        let d_uic = deck_threads(
            &tools,
            &r,
            (4, r.tmax, Some(1e-15)),
            "R1 a 0 1\n",
            ("", ""),
            "w.txt".as_ref(),
            &v,
        );
        assert!(d_base.contains("tran 1.220703125e-11 1.6e-6 0 1.220703125e-11\n"));
        assert!(!d_base.contains(" uic\n"));
        assert!(d_uic.contains("tran 1e-15 1.6e-6 0 1.220703125e-11 uic\n"));
        for bad in [0.0, -1e-15, f64::NAN, f64::INFINITY, r.tmax * 2.0] {
            assert!(
                steered_uic(&tools, &r, (4, bad), "R1 a 0 1\n", ("", ""), &v).is_err(),
                "should reject tstep {bad:e}"
            );
        }
    }

    #[test]
    fn uic_retry_widens_initial_tstep_and_halves_mid_run_tmax() {
        let tmax = 1.220703125e-11;
        let seg2_err = "doAnalyses: TRAN: Timestep too small; time = 1e-16, timestep = 1.52588e-23: trouble with node \"vr4_hn5_1h#branch\"\n";
        let eq_err = "doAnalyses: TRAN: Timestep too small; time = 1e-14, timestep = 1e-23\n";
        let init_err = "doAnalyses: TRAN: Timestep too small; initial timepoint: trouble with node \"vhn5_1h#branch\"\n";
        let mid_err = "doAnalyses: TRAN: Timestep too small; time = 5.3e-7, timestep = 1e-23: trouble with node \"n1\"\n";
        let neg_err = "doAnalyses: TRAN: Timestep too small; time = -1e-16, timestep = 1e-23\n";
        let nan_err = "doAnalyses: TRAN: Timestep too small; time = NaN, timestep = 1e-23\n";
        let noise_err = "note: initial timepoint ok\nbreakpoint set to time = 0\ndoAnalyses: TRAN: Timestep too small; time = 5.3e-7, timestep = 1e-23\n";

        assert!(is_initial_uic_abort(seg2_err, 1e-14));
        assert!(is_initial_uic_abort(eq_err, 1e-14));
        assert!(is_initial_uic_abort(init_err, 1e-14));
        assert!(!is_initial_uic_abort(mid_err, 1e-14));
        assert!(!is_initial_uic_abort(neg_err, 1e-14));
        assert!(!is_initial_uic_abort(nan_err, 1e-14));
        assert!(!is_initial_uic_abort(noise_err, 1e-14));

        // Initial-timepoint uic abort widens tstep 5x while keeping tmax
        assert_eq!(
            retry_params(tmax, Some(1e-14), seg2_err),
            (tmax, Some(5e-14))
        );
        assert_eq!(
            retry_params(tmax, Some(1e-14), init_err),
            (tmax, Some(5e-14))
        );
        // When tstep is already at tmax, fall back to halving tmax
        assert_eq!(
            retry_params(tmax, Some(tmax), init_err),
            (0.5 * tmax, Some(0.5 * tmax))
        );
        // Mid-run uic abort and non-uic abort both halve tmax
        assert_eq!(
            retry_params(tmax, Some(1e-14), mid_err),
            (0.5 * tmax, Some(1e-14))
        );
        assert_eq!(
            retry_params(tmax, Some(0.8 * tmax), mid_err),
            (0.5 * tmax, Some(0.5 * tmax))
        );
        assert_eq!(retry_params(tmax, None, seg2_err), (0.5 * tmax, None));
    }
}
