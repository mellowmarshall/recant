//! App 4's markdown section (#54): the system [I], the compute per event,
//! the Amdahl table (compute-only against whole-system ratio), the CR2032
//! lifetime with each harvester, the energy-neutral break-even and the
//! Tier-2 NVM write endurance, from [`crate::apps_battery`]'s events, then
//! the same system with the radio ([`crate::apps_battery_radio`]).

use std::fmt::Write;

use recant_energy::calibrate::Pair;

use crate::apps_auv::pair;
use crate::apps_battery::{Event, NOT_PRICED};
use crate::apps_battery_nvm::{
    FRAME_HEADER_BYTES, LOG_REGION_BYTES, MISSION_YEARS, NVMS, WEAR_LEVELING,
};
use crate::apps_battery_power::{DAY_S, DUTY_HZ, HARVESTERS, Status, System, YEAR_S};
use crate::apps_battery_radio as radio;

/// `x` in 4 significant figures, in exponent form past 1e6 or under 1e-3.
pub fn sig(x: f64) -> String {
    match x != 0.0 && !(1e-3..1e6).contains(&x.abs()) {
        true => format!("{x:.3e}"),
        false => format!("{x:.3}"),
    }
}

/// `x` as `low..high` in [`sig`] form, or one value when both ends agree.
pub fn band(x: Pair) -> String {
    let (a, b) = (sig(x.0), sig(x.1));
    match a == b {
        true => a,
        false => format!("{a}..{b}"),
    }
}

fn statuses(a: Status, b: Status) -> String {
    match a == b {
        true => a.name().to_string(),
        false => format!("{}..{}", a.name(), b.name()),
    }
}

/// The apps of `events` in order, each with its first event.
pub fn apps(events: &[Event]) -> Vec<&Event> {
    let mut out: Vec<&Event> = Vec::new();
    for e in events {
        if out.last().is_none_or(|l| l.app != e.app) {
            out.push(e);
        }
    }
    out
}

fn system(s: &mut String, sys: &System) {
    let (c, w) = (&sys.cell, &sys.wake);
    let _ = writeln!(
        s,
        "### The system [I]\n\n- Cell: {}: {} mAh at {} V = {:.1} J usable; self-discharge {}%/year = {:.3} µW mean (not offset by a harvester: the cell is primary); shelf life {} years, the cap of every lifetime.\n- Per event, the same for Recant and Baseline A: wake {:.1} nJ, {:.1} nJ per ADC sample, sensor IO {:.1} nJ; sleep floor {:.3} µW. Load = rate × (compute + wake + samples × ADC + IO) + sleep; drain = max(0, load − harvest) + self-discharge; lifetime = cell energy / drain, capped by the shelf life.\n- Event rates: {} Hz. A rate is INFEASIBLE for an arm when its active time per event is longer than the period.\n- Tier-2 NVM log: {} KiB region, wear-leveling efficiency {}, {FRAME_HEADER_BYTES}-byte frame header, one program of every page a frame touches per event; missions {} years.\n\n| Harvester | Mean power (µW) | Conditions |\n|---|---|---|",
        c.name,
        c.capacity_mah,
        c.volts,
        c.energy_j(),
        c.self_discharge_per_year * 100.0,
        c.self_discharge_w() * 1e6,
        c.shelf_years,
        w.wake_j * 1e9,
        w.adc_sample_j * 1e9,
        w.io_j * 1e9,
        w.sleep_w * 1e6,
        DUTY_HZ.map(|h| h.to_string()).join(", "),
        LOG_REGION_BYTES / 1024,
        WEAR_LEVELING,
        MISSION_YEARS.map(|y| y.to_string()).join(", "),
    );
    for h in HARVESTERS {
        let _ = writeln!(s, "| {} | {} | {} |", h.name, h.watts * 1e6, h.conditions);
    }
    let _ = writeln!(
        s,
        "\n| NVM | Endurance (cycles) | Page (bytes) |\n|---|---|---|"
    );
    for n in NVMS {
        let _ = writeln!(s, "| {} | {:e} | {} |", n.name, n.endurance, n.page_bytes);
    }
}

fn compute(s: &mut String, sys: &System, events: &[Event]) {
    let _ = writeln!(
        s,
        "\n### Compute per event\n\n| App | Unit | Set | Label | Ledger rows | Recant (nJ) | Recant active (ms) | Baseline A | Baseline A (nJ) | Baseline A active (ms) | Compute ratio | ADC samples | Wake + ADC + IO (nJ) | Frame (bytes) | Source |\n|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    );
    for e in events {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} | {:.4} | {} | {:.3} | {:.4} | {} | {} | {:.1} | {} | {} |",
            e.app,
            e.unit,
            e.set,
            e.label,
            e.rows,
            pair(e.recant_j, 1e9, 3),
            e.recant_s * 1e3,
            e.baseline,
            e.baseline_j * 1e9,
            e.baseline_s * 1e3,
            pair(e.ratio(), 1.0, 4),
            e.adc_samples,
            sys.overhead_j(e.adc_samples) * 1e9,
            e.frame_bytes,
            e.source
        );
    }
}

fn fits(e: &Event, hz: f64) -> &'static str {
    match (hz * e.recant_s <= 1.0, hz * e.baseline_s <= 1.0) {
        (true, true) => "both",
        (false, true) => "Recant INFEASIBLE",
        (true, false) => "Baseline A INFEASIBLE",
        (false, false) => "neither",
    }
}

fn amdahl(s: &mut String, sys: &System, events: &[Event]) {
    let _ = writeln!(
        s,
        "\n### Amdahl: compute-only against whole-system ratio\n\nThe system ratio is Recant's load over Baseline A's at the rate; the wake, ADC, IO and sleep floor are the same on both sides, so it lies between the compute ratio and 1 and nears 1 as they dominate.\n\n| App | Set | Rate (Hz) | Fits | Compute ratio | System ratio | Recant load (µW) | Baseline A load (µW) |\n|---|---|---|---|---|---|---|---|"
    );
    for e in events {
        for hz in DUTY_HZ {
            let r = |x: f64| sys.ratio(x, e.baseline_j, e.adc_samples, hz);
            let load = |x: f64| sys.load_w(x, e.adc_samples, hz) * 1e6;
            let _ = writeln!(
                s,
                "| {} | {} | {hz} | {} | {} | {} | {} | {} |",
                e.app,
                e.set,
                fits(e, hz),
                pair(e.ratio(), 1.0, 4),
                pair((r(e.recant_j.0), r(e.recant_j.1)), 1.0, 4),
                band((load(e.recant_j.0), load(e.recant_j.1))),
                sig(load(e.baseline_j))
            );
        }
    }
}

/// One arm's lifetime cells at `hz` and harvest `w`: days, years, status
/// (the band from its high-energy end to its low-energy end).
pub fn life(sys: &System, e: &Event, j: Pair, active_s: f64, hz: f64, w: f64) -> [String; 3] {
    let st = |x: f64| sys.status(x, active_s, e.adc_samples, hz, w);
    let (hi, lo) = (st(j.1), st(j.0));
    if hi == Status::Infeasible {
        return ["—".into(), "—".into(), statuses(hi, lo)];
    }
    let t = |x: f64| sys.lifetime_s(sys.load_w(x, e.adc_samples, hz), w);
    let (short, long) = (t(j.1), t(j.0));
    [
        band((short / DAY_S, long / DAY_S)),
        band((short / YEAR_S, long / YEAR_S)),
        statuses(hi, lo),
    ]
}

fn lifetime(s: &mut String, sys: &System, events: &[Event]) {
    let _ = writeln!(
        s,
        "\n### CR2032 lifetime\n\n| App | Set | Rate (Hz) | Harvester | Recant (days) | Recant (years) | Recant | Baseline A (days) | Baseline A (years) | Baseline A |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    for e in events {
        for hz in DUTY_HZ {
            for h in HARVESTERS {
                let [rd, ry, rs] = life(sys, e, e.recant_j, e.recant_s, hz, h.watts);
                let b = (e.baseline_j, e.baseline_j);
                let [bd, by, bs] = life(sys, e, b, e.baseline_s, hz, h.watts);
                let _ = writeln!(
                    s,
                    "| {} | {} | {hz} | {} | {rd} | {ry} | {rs} | {bd} | {by} | {bs} |",
                    e.app, e.set, h.name
                );
            }
        }
    }
}

fn neutral(s: &mut String, sys: &System, events: &[Event]) {
    let _ = writeln!(
        s,
        "\n### Energy-neutral break-even\n\nThe highest event rate each harvester carries with no drain on the cell but its self-discharge: (harvest − sleep) / whole event. Max rate = 1 / active time.\n\n| App | Set | Harvester | Recant neutral (Hz) | Baseline A neutral (Hz) | Recant max rate (Hz) | Baseline A max rate (Hz) |\n|---|---|---|---|---|---|---|"
    );
    for e in events {
        for h in HARVESTERS.iter().filter(|h| h.watts > 0.0) {
            let f = |x: f64| sys.neutral_hz(x, e.adc_samples, h.watts);
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} |",
                e.app,
                e.set,
                h.name,
                band((f(e.recant_j.1), f(e.recant_j.0))),
                sig(f(e.baseline_j)),
                sig(1.0 / e.recant_s),
                sig(1.0 / e.baseline_s)
            );
        }
    }
}

fn pass(ok: bool) -> &'static str {
    match ok {
        true => "PASS",
        false => "FAIL",
    }
}

fn nvm(s: &mut String, events: &[Event]) {
    let heads: Vec<String> = MISSION_YEARS.map(|y| format!("{y}-year")).to_vec();
    let _ = writeln!(
        s,
        "\n### Tier-2 NVM write endurance\n\nThe same on both sides: the frame and the rate set the wear.\n\n| App | Frame (bytes) | NVM | Rate (Hz) | Pages / event | Page writes / year | Years to wear-out | {} |\n|---|---|---|---|---|---|---|{}",
        heads.join(" | "),
        "---|".repeat(heads.len())
    );
    for e in apps(events) {
        for n in NVMS {
            for hz in DUTY_HZ {
                let f = e.frame_bytes;
                let checks: Vec<&str> = MISSION_YEARS.map(|y| pass(n.passes(f, hz, y))).to_vec();
                let _ = writeln!(
                    s,
                    "| {} | {f} | {} | {hz} | {} | {} | {} | {} |",
                    e.app,
                    n.name,
                    n.pages_per_event(f),
                    sig(n.writes_per_year(f, hz)),
                    sig(n.years_to_wearout(f, hz)),
                    checks.join(" | ")
                );
            }
        }
    }
}

/// App 4's markdown section for `events` in system `sys` (module docs).
pub fn markdown(sys: &System, events: &[Event]) -> String {
    let names: Vec<&str> = apps(events).iter().map(|e| e.app.as_str()).collect();
    let mut s = format!(
        "## App 4: system_battery_analyzer (#54)\n\nA CR2032 sensor node that wakes once per event, samples its ADC, runs one event of an app's compute and logs a frame to Tier-2 NVM, with or without an ambient harvester. Compute per event: the live runs of {}, Recant against Baseline A; Recant's figure is the envelope of every ledger row of the set plus each mode's burst tank (an UPPER BOUND of one wake's tank cost), Baseline A's its cheapest measured rows. Every energy carries its set's label below: CALIBRATED at `stage2-10MHz` (#23's gate closed at 10 MHz), UNCALIBRATED at `stage2-1MHz` (gate open at 1 MHz); every [I] input stays [I]. Not priced: {NOT_PRICED}.\n\n",
        names.join("; ")
    );
    system(&mut s, sys);
    compute(&mut s, sys, events);
    amdahl(&mut s, sys, events);
    lifetime(&mut s, sys, events);
    neutral(&mut s, sys, events);
    nvm(&mut s, events);
    radio::section(&mut s, sys, events);
    s
}
