//! App 4's radio (#54, #1001): each event's log frame sent over the air,
//! the same for Recant and Baseline A [I]. Every other App 4 table leaves
//! the radio out; this section adds it to the whole event.
//!
//! **The radio** [I]: an nRF52-class BLE transmitter at 1 Mbps and 0 dBm
//! with its DC/DC converter on, [`RADIO`] nJ per payload bit. Only the
//! payload's bits are priced: the BLE preamble, access address, header,
//! MIC and CRC, the connection events, the receive windows and the
//! radio's own start are not, so each radio figure is a LOWER BOUND [I].
//!
//! **What is sent** ([`Tx`]): the logged frame (an app's result: App 3's
//! frame is its verdict, the logits), or the raw frame, the header and
//! every ADC sample of the event in Q15 ([`RAW_SAMPLE_BYTES`] each) [I].
//!
//! **The system with the radio**: [`crate::apps_battery_power`]'s load with
//! the radio's energy added to each side's event, so the system ratio is
//! `(R + O + X) / (B + O + X)` at the rate, each band the envelope of the
//! compute's ends and the radio's ends.

use std::fmt::Write;

use recant_energy::calibrate::Pair;

use crate::apps_auv::pair;
use crate::apps_battery::Event;
use crate::apps_battery_md::{apps, band, life};
use crate::apps_battery_nvm::FRAME_HEADER_BYTES;
use crate::apps_battery_power::{DUTY_HZ, HARVESTERS, Harvester, System};

/// A radio transmitter class [I].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Radio {
    /// Its name and conditions.
    pub name: &'static str,
    /// Energy per payload bit on the air, J (low..high) [I].
    pub j_per_bit: Pair,
}

/// The radio of every table [I]: nRF52-class BLE, 14..32 nJ per bit.
pub const RADIO: Radio = Radio {
    name: "nRF52-class BLE at 1 Mbps and 0 dBm, DC/DC on",
    j_per_bit: (14e-9, 32e-9),
};

/// One raw ADC sample on the air, Q15, bytes [I].
pub const RAW_SAMPLE_BYTES: u32 = 2;

/// The rates of the contrast table, Hz: the top two of [`DUTY_HZ`].
pub const CONTRAST_HZ: [f64; 2] = [DUTY_HZ[2], DUTY_HZ[3]];

impl Radio {
    /// The energy of sending `bytes`, J (low..high).
    pub fn energy_j(&self, bytes: u32) -> Pair {
        let bits = f64::from(bytes) * 8.0;
        (bits * self.j_per_bit.0, bits * self.j_per_bit.1)
    }
}

/// What one event sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tx {
    /// Its name in the tables.
    pub name: &'static str,
    /// Bytes on the air.
    pub bytes: u32,
}

/// The two transmissions of `e`: its logged frame, then its raw frame.
pub fn txs(e: &Event) -> [Tx; 2] {
    [
        Tx {
            name: "logged frame",
            bytes: e.frame_bytes,
        },
        Tx {
            name: "raw frame",
            bytes: FRAME_HEADER_BYTES + e.adc_samples * RAW_SAMPLE_BYTES,
        },
    ]
}

/// The harvester of the energy-neutral column: the strongest, piezo.
pub fn piezo() -> Harvester {
    HARVESTERS[HARVESTERS.len() - 1]
}

/// The lowest and highest of `xs`.
fn ends(xs: impl IntoIterator<Item = f64>) -> Pair {
    xs.into_iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        })
}

/// The system ratio of `e` at `hz` with radio energy `x` per event, J;
/// `(0, 0)` gives the ratio without the radio.
pub fn ratio(sys: &System, e: &Event, x: Pair, hz: f64) -> Pair {
    let r = |j: f64, x: f64| sys.ratio(j + x, e.baseline_j + x, e.adc_samples, hz);
    ends(
        [e.recant_j.0, e.recant_j.1]
            .into_iter()
            .flat_map(|j| [r(j, x.0), r(j, x.1)]),
    )
}

/// The energy-neutral rate of compute `j` with radio `x` at harvest `w`,
/// Hz (low..high).
fn neutral(sys: &System, e: &Event, j: Pair, x: Pair, w: f64) -> Pair {
    let f = |c: f64| sys.neutral_hz(c, e.adc_samples, w);
    (f(j.1 + x.1), f(j.0 + x.0))
}

fn per_event(s: &mut String, sys: &System, events: &[Event]) {
    let h = piezo();
    let _ = writeln!(
        s,
        "\n#### Per event\n\nCompute + sensor = compute plus the wake, ADC and IO overhead. Neutral = the {} harvest's ({} µW) energy-neutral rate with the radio in the event.\n\n| App | Set | TX | Bytes on air | Radio (nJ) [I] | Recant compute + sensor (nJ) | Baseline A compute + sensor (nJ) | Radio / Recant compute + sensor | Recant neutral with radio (Hz) | Baseline A neutral with radio (Hz) |\n|---|---|---|---|---|---|---|---|---|---|",
        h.name,
        h.watts * 1e6
    );
    for e in events {
        let o = sys.overhead_j(e.adc_samples);
        let r = (e.recant_j.0 + o, e.recant_j.1 + o);
        for t in txs(e) {
            let x = RADIO.energy_j(t.bytes);
            let b = (e.baseline_j, e.baseline_j);
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {:.3} | {} | {} | {} |",
                e.app,
                e.set,
                t.name,
                t.bytes,
                pair(x, 1e9, 1),
                pair(r, 1e9, 3),
                (e.baseline_j + o) * 1e9,
                band((x.0 / r.1, x.1 / r.0)),
                band(neutral(sys, e, e.recant_j, x, h.watts)),
                band(neutral(sys, e, b, x, h.watts)),
            );
        }
    }
}

fn contrast(s: &mut String, sys: &System, events: &[Event]) {
    let cols = |what: &str| {
        CONTRAST_HZ
            .map(|hz| format!("{what} at {hz} Hz"))
            .join(" | ")
    };
    let _ = writeln!(
        s,
        "\n#### Frame size against the advantage\n\nEach app at its first set: the system ratio without and with the radio at the top rates. A frame whose radio energy is far above Baseline A's compute takes the ratio to 1 (no system advantage); a short verdict keeps it.\n\n| App | Set | TX | Bytes on air | Compute ratio | {} | {} |\n|---|---|---|---|---|{}",
        cols("no radio"),
        cols("with radio"),
        "---|".repeat(2 * CONTRAST_HZ.len())
    );
    for e in apps(events) {
        for t in txs(e) {
            let x = RADIO.energy_j(t.bytes);
            let bare = CONTRAST_HZ.map(|hz| pair(ratio(sys, e, (0.0, 0.0), hz), 1.0, 4));
            let with = CONTRAST_HZ.map(|hz| pair(ratio(sys, e, x, hz), 1.0, 4));
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {} | {} |",
                e.app,
                e.set,
                t.name,
                t.bytes,
                pair(e.ratio(), 1.0, 4),
                bare.join(" | "),
                with.join(" | ")
            );
        }
    }
}

fn by_rate(s: &mut String, sys: &System, events: &[Event]) {
    let _ = writeln!(
        s,
        "\n#### Radio-inclusive system by rate\n\nBattery only (no harvester): the CR2032 lifetime with the radio in each side's event.\n\n| App | Set | TX | Rate (Hz) | System ratio, no radio | System ratio, with radio | Recant with radio (years) | Recant | Baseline A with radio (years) | Baseline A |\n|---|---|---|---|---|---|---|---|---|---|"
    );
    for e in events {
        for t in txs(e) {
            let x = RADIO.energy_j(t.bytes);
            for hz in DUTY_HZ {
                let r = (e.recant_j.0 + x.0, e.recant_j.1 + x.1);
                let b = (e.baseline_j + x.0, e.baseline_j + x.1);
                let [_, ry, rs] = life(sys, e, r, e.recant_s, hz, 0.0);
                let [_, by, bs] = life(sys, e, b, e.baseline_s, hz, 0.0);
                let _ = writeln!(
                    s,
                    "| {} | {} | {} | {hz} | {} | {} | {ry} | {rs} | {by} | {bs} |",
                    e.app,
                    e.set,
                    t.name,
                    pair(ratio(sys, e, (0.0, 0.0), hz), 1.0, 4),
                    pair(ratio(sys, e, x, hz), 1.0, 4),
                );
            }
        }
    }
}

/// App 4's radio section for `events` in system `sys` (module docs).
pub fn section(s: &mut String, sys: &System, events: &[Event]) {
    let _ = writeln!(
        s,
        "\n### Radio TX [I]\n\nEach event sends one frame: {}, {:.0}..{:.0} nJ per payload bit [I], the same for Recant and Baseline A. Only the payload's bits are priced (BLE preamble, access address, header, MIC and CRC, connection events, receive windows and the radio's start not priced [I]), so each radio figure is a LOWER BOUND. TX: the logged frame (App 3's is its verdict) or the raw frame, the {FRAME_HEADER_BYTES}-byte header and every ADC sample of the event at {RAW_SAMPLE_BYTES} bytes (Q15) [I]. With the radio the system ratio is (Recant + overhead + radio) / (Baseline A + overhead + radio) at the rate; each band spans the compute's ends and the radio's ends.",
        RADIO.name,
        RADIO.j_per_bit.0 * 1e9,
        RADIO.j_per_bit.1 * 1e9,
    );
    contrast(s, sys, events);
    per_event(s, sys, events);
    by_rate(s, sys, events);
}
