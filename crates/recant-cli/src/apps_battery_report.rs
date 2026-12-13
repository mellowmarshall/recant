//! Renders spec/engine/BATTERY.md, App 4 (`system_battery_analyzer`, #54)
//! on the engine apps: App 1, App 2's native stream on the array and App 3
//! on `qcnn`, the committed ONNX CNNs and the residual CNN, each from the
//! live runs of [`crate::apps_battery::engine`] at the committed tables,
//! then the EXCH-RAM standing hold ([`crate::apps_battery_hold`]).
//! App 2's `PidQ15::step` on Recant-Core is rendered by its Tier 2 test
//! ([`crate::apps_battery::render_auv`]): its tick needs the RV32IM IR of
//! `recant-workloads`, a cross build of its own, not a generator's.

use std::fmt::Write;

use recant_engine::prices::{Prices, Tables};

use crate::apps_auv::pair;
use crate::apps_battery::{Event, STREAM_APP, engine};
use crate::apps_battery_ekf::{STREAM_FILE, STREAM_PES, STREAM_STEPS};
use crate::apps_battery_hold;
use crate::apps_battery_md::markdown as section;
use crate::apps_battery_power::SYSTEM;

const HEADER: &str =
    "<!-- GENERATED from crates/recant-cli by recant-battery-report; do not edit -->\n";

/// BATTERY.md, or why it cannot be rendered (see [`engine`]).
pub fn render() -> Result<String, String> {
    let prices = Prices::all(&Tables::committed()?)?;
    Ok(markdown(&prices, &engine(&prices)?))
}

fn per_step(s: &mut String, events: &[Event]) {
    let n = STREAM_STEPS as f64;
    let _ = writeln!(
        s,
        "\n## App 2 on the engine: per stream and per step\n\nOne event is one {STREAM_STEPS}-step stream of `{STREAM_FILE}` on {STREAM_PES} PEs, each `// run:` line of the file one checked record (bit-exact with the run line and the interpreter, registers and latches clean, the backward run back to the start). Per stream = the ledger plus one wake's burst tank (an UPPER BOUND); per step = per stream / {STREAM_STEPS}. Baseline A's `ekf_q16` runs the 4-state range-bearing `EkfQ16`, another filter [I]: the ratio compares two filters, not one filter on two machines [I]. That filter as the Recant source `std/ekf_q16.rc` (#2022), bit-exact with `EkfQ16`, does not map onto the engine array (its store words pass the registers of the mapper's 12 PEs) [I]; App 2's control tick prices it on Recant-Core (`recant_cli::apps_auv`).\n\n| Set | Label | Ledger rows | Recant per stream (nJ) | Recant per step (nJ) | Baseline A | Baseline A per stream (nJ) | Baseline A per step (nJ) | Compute ratio |\n|---|---|---|---|---|---|---|---|---|"
    );
    for e in events.iter().filter(|e| e.app == STREAM_APP) {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} | {:.3} | {:.3} | {} |",
            e.set,
            e.label,
            e.rows,
            pair(e.recant_j, 1e9, 3),
            pair(e.recant_j, 1e9 / n, 3),
            e.baseline,
            e.baseline_j * 1e9,
            e.baseline_j * 1e9 / n,
            pair(e.ratio(), 1.0, 4)
        );
    }
}

/// BATTERY.md of `events` at the price sets `prices`: the header, the
/// sets' labels, App 2's stream per step, App 4's section, then the
/// standing hold.
pub fn markdown(prices: &[Prices], events: &[Event]) -> String {
    let mut s = String::from(HEADER);
    let _ = writeln!(
        s,
        "# App 4 on the engine apps: generated numbers\n\nApp 4 (`system_battery_analyzer`, #54) on the live runs of App 1, App 2's native Kalman stream and App 3 (`crates/recant-cli/src/apps_battery.rs`) at the committed tables, against Baseline A's measured rows. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale. App 2's `PidQ15::step` on Recant-Core is not in this file: its Tier 2 test renders it, as its tick needs the RV32IM IR of `recant-workloads` [I]. Every energy carries its price set's label: CALIBRATED where #23's gate is closed at the set's pick (`stage2-10MHz`), UNCALIBRATED where it is open (`stage2-1MHz`); a CALIBRATED set keeps every [I] input, each set's listed below; [I] marks an input or assumption, `not priced [I]` work outside the ledger.\n\nPrice sets:\n"
    );
    for p in prices {
        let _ = writeln!(
            s,
            "- `{}`: {}; [I]: {}",
            p.name,
            p.label(),
            p.assumed().join(", ")
        );
    }
    per_step(&mut s, events);
    s.push('\n');
    s.push_str(section(&SYSTEM, events).trim_end());
    s.push('\n');
    s.push_str(apps_battery_hold::section(prices, events).trim_end());
    s.push('\n');
    s
}
