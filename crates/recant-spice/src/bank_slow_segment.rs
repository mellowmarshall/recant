//! The slow loop's segments (issue #370, item 3; the runs:
//! [`crate::bank_slow_run`]): one ngspice run of [`SEGMENT`] cycles, its
//! deck, and its store.
//!
//! **Segments.** The run is cut into ngspice runs of [`SEGMENT`] cycles
//! (a run's memory grows with its time points; see
//! [`crate::bank_cosim_sched`]). Every bank state is a capacitor voltage
//! ([`crate::bank_cosim_deck`]), so a segment starts from the last one's
//! end by `.ic`; the drive's sines restart in phase, because a segment
//! starts on a cycle boundary. The first segment starts at the plant's
//! steady state on the target wave, so the wave starts on target and the
//! drive, set for the nominal plant, does not hold it there. Each segment
//! is stored as it ends (`<key>.txt` in the store, keyed by its deck, its
//! steps per cycle and its temperature: [`key`], #465): a stopped run
//! resumes from there, and a longer run reuses a shorter one.

use crate::bank::{Cx, Design, ORDER};
use crate::bank_cosim::{self as bc, Drive, theta};
use crate::bank_cosim_deck::{self as deck, Rail};
use crate::bank_cosim_wire as wire;
use crate::bank_slow::STROBES;
use crate::bank_slow_run::{Case, Cycle, Plant, split, strobe_time};
use crate::energy;
use crate::s2lal_tran::{Run, col, steered};
use std::path::Path;

/// Cycles per ngspice run (divides every `M`).
pub const SEGMENT: usize = 16;

/// A segment's estimated peak memory per cycle, bytes.
pub const SEGMENT_CYCLE: u64 = 48 << 20;

/// Largest steps per cycle (the trapezoid detunes the 9th harmonic's
/// resonator by `(ωh)²/12`: 4 ppm here, against drifts of 143 ppm).
pub const STEPS: usize = crate::bank_cosim::STEPS;

/// The steps per cycle and the temperature (°C) of every segment stored
/// before the store's key held them (#370 to #453; #465): at these two
/// the key is the deck's alone, as it was, so those segments stay valid.
pub const STORED: (usize, f64) = (8192, 25.0);

/// The store key of a segment of case `name` with deck `text`, run at
/// `steps` per cycle and `temp` °C: the deck holds neither, and both
/// change the run (#426 review). At [`STORED`] it is the old key.
pub fn key(name: &str, text: &str, steps: usize, temp: f64) -> String {
    if (steps, temp) == STORED {
        return wire::key("slow", name, text);
    }
    wire::key(
        "slow",
        name,
        &format!("{text}* steps {steps} temp {temp}\n"),
    )
}

/// The deck of one segment of case `c` with drive `j`, starting from
/// `state` (none: the plant's steady state on the target).
fn segment_deck(p: &Plant, c: &Case, j: &Drive, state: Option<&[(String, f64)]>) -> String {
    let plant = p.design.shifted(c.drift_ppm);
    let s = split(p.tau, c.offset);
    let rail = Rail {
        ph: p.ph,
        split: &s,
        drive: deck::sines(&plant, p.timing, p.ph, j),
        even: None,
    };
    let body = format!("Vph{0} ph{0} 0 0\n", p.ph);
    let text = deck::deck(&body, &plant, p.timing, &[rail]).expect("its own source");
    match state {
        None => text,
        Some(st) => {
            let mut out: String = text
                .lines()
                .filter(|l| !l.starts_with(".ic "))
                .map(|l| format!("{l}\n"))
                .collect();
            for ch in st.chunks(8) {
                let v: Vec<String> = ch.iter().map(|(n, x)| format!("v({n})={x:e}")).collect();
                out.push_str(&format!(".ic {}\n", v.join(" ")));
            }
            out
        }
    }
}

/// The state nodes of the rail (`.ic`): the node, each resonator's
/// gyrator and motional capacitors, the rest's capacitor.
fn states(d: &Design, ph: usize) -> Vec<String> {
    let mut v = vec![format!("bk{ph}")];
    for m in 0..d.res.len() {
        v.extend([format!("x{ph}_{m}"), format!("b{ph}_{m}")]);
    }
    v.push(format!("l{ph}"));
    v
}

/// A segment's cycles and its end state (each state node's voltage).
type Segment = (Vec<Cycle>, Vec<(String, f64)>);

/// The file of the segment with deck `text` of case `c` in the store
/// `dir`: [`key`] at [`STEPS`] and the plant's temperature.
fn stored(p: &Plant, c: &Case, text: &str, dir: &Path) -> std::path::PathBuf {
    dir.join(format!("{}.txt", key(c.name, text, STEPS, p.temp)))
}

/// [`stored`] with the card `card` in the key when it is not a kept card
/// ([`crate::bank_card_key::keyed`], issue #494).
pub fn card_stored(p: &Plant, c: &Case, text: &str, card: &str, dir: &Path) -> std::path::PathBuf {
    match crate::bank_card_key::keyed(card) {
        None => stored(p, c, text, dir),
        Some(card) => stored(p, c, &format!("{text}{card}"), dir),
    }
}

/// The model text of `p`'s tools that its segments' keys hold, read once
/// per run ([`card_stored`]; issues #494, #502).
pub fn stored_card(p: &Plant) -> Result<String, String> {
    crate::bank_card_key::model_text(p.tools)
}

/// One segment's cycles (absolute cycle `first` on) and end state: run, or
/// read from the store `dir`.
pub(crate) fn segment(
    p: &Plant,
    c: &Case,
    j: &Drive,
    (first, state): (usize, Option<&[(String, f64)]>),
    (card, dir): (&str, &Path),
) -> Result<Segment, String> {
    let text = segment_deck(p, c, j, state);
    // the TT card when it is not a kept card (issue #494), and the binary
    // when it is not the kept one (#502)
    let path = card_stored(p, c, &text, card, dir);
    let names = states(p.design, p.ph);
    if let Some(hit) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| parse(&s, &names))
    {
        return Ok(hit);
    }
    let t = p.timing;
    let v = vec![format!("v(bk{})", p.ph)];
    let mut want = v.clone();
    want.extend(names.iter().map(|n| format!("v({n})")));
    let r = Run {
        title: &format!("slow loop, {}", c.name),
        temp: p.temp,
        vdd: t.vdd,
        tstop: SEGMENT as f64 * t.cycle(),
        tmax: t.cycle() / STEPS as f64,
        saved: Some(&[]),
    };
    let tab = crate::ngspice::sized(SEGMENT as u64 * SEGMENT_CYCLE, || {
        steered(p.tools, &r, &text, ("", ""), &want)
    })?
    .0;
    let time = col(&tab, "time")?;
    let node = col(&tab, &v[0])?;
    let d = p.design;
    let mut cycles = Vec::new();
    for n in 0..SEGMENT {
        let (a, b) = (n as f64 * t.cycle(), (n + 1) as f64 * t.cycle());
        let pts = bc::span(time, &[node], a, b);
        let h = bc::harmonics(&pts, t, p.ph, ORDER);
        let band = pts
            .iter()
            .map(|(x, _)| {
                let th = theta(t, p.ph, *x);
                let y: f64 = h
                    .iter()
                    .enumerate()
                    .skip(1)
                    .map(|(k, v)| (*v * Cx::polar(1.0, k as f64 * th)).re)
                    .sum();
                (h[0].re + y - d.target_at(th)).abs()
            })
            .fold(0.0, f64::max)
            / d.pick.vdd;
        // the strobe phases follow the absolute cycle
        let strobed = (0..STROBES)
            .map(|s| {
                let x = strobe_time(t, p.ph, first + n, s) - first as f64 * t.cycle();
                energy::interp(time, node, x)
            })
            .collect();
        cycles.push(Cycle {
            v: h,
            band,
            strobed,
        });
    }
    let end = names
        .iter()
        .map(|n| {
            Ok((
                n.clone(),
                *col(&tab, &format!("v({n})"))?.last().unwrap_or(&0.0),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut out = String::new();
    for y in &cycles {
        let nums: Vec<String> = std::iter::once(y.band)
            .chain(y.v.iter().flat_map(|x| [x.re, x.im]))
            .chain(y.strobed.iter().copied())
            .map(|x| format!("{x:e}"))
            .collect();
        out.push_str(&format!("c {}\n", nums.join(" ")));
    }
    let st: Vec<String> = end.iter().map(|x| format!("{:e}", x.1)).collect();
    out.push_str(&format!("s {}\n", st.join(" ")));
    std::fs::write(&path, out).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((cycles, end))
}

/// A stored segment (see [`segment`]).
fn parse(s: &str, names: &[String]) -> Option<Segment> {
    let mut cycles = Vec::new();
    let mut end = None;
    let h = 2 * (ORDER + 1);
    for line in s.lines() {
        let (tag, rest) = line.split_once(' ')?;
        let x: Vec<f64> = rest
            .split(' ')
            .map(|w| w.parse().ok())
            .collect::<Option<_>>()?;
        match tag {
            "c" if x.len() == 1 + h + STROBES => cycles.push(Cycle {
                band: x[0],
                v: x[1..=h].chunks(2).map(|c| Cx::new(c[0], c[1])).collect(),
                strobed: x[1 + h..].to_vec(),
            }),
            "s" if x.len() == names.len() => {
                end = Some(names.iter().cloned().zip(x).collect());
            }
            _ => return None,
        }
    }
    (cycles.len() == SEGMENT).then_some(())?;
    Some((cycles, end?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Design, Load, PICKS, QModel};
    use crate::bank_cosim::timing;
    use crate::bank_slow_run::{CASES, nominal};
    use crate::deck::Tools;
    use crate::lal2_prefix as px;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn a_segment_restarts_from_the_last_state_and_reads_back() {
        let (d, t) = (design(), timing(&px::PICKS[0]));
        let tools = Tools {
            ngspice: "ngspice".into(),
            lib_dir: "".into(),
            osdi: "".into(),
            models: "".into(),
        };
        let p = Plant {
            tools: &tools,
            temp: 25.0,
            design: &d,
            timing: &t,
            ph: 3,
            tau: 1e-11,
        };
        let c = CASES[1];
        let j = nominal(&d, p.tau);
        let first = segment_deck(&p, &c, &j, None);
        // the plant is drifted: its motional inductors are not the trim's
        let lm = |text: &str| {
            text.lines()
                .find(|l| l.starts_with("CX3_0 "))
                .unwrap()
                .to_string()
        };
        assert_ne!(
            lm(&first),
            lm(&deck::deck(
                "Vph3 ph3 0 0\n",
                &d,
                &t,
                &[Rail {
                    ph: 3,
                    split: &split(p.tau, 0.0),
                    drive: String::new(),
                    even: None,
                }]
            )
            .unwrap())
        );
        let names = states(&d, 3);
        let st: Vec<(String, f64)> = names.iter().map(|n| (n.clone(), 0.125)).collect();
        let next = segment_deck(&p, &c, &j, Some(&st));
        assert_eq!(next.matches(".ic ").count(), names.len().div_ceil(8));
        assert!(next.contains("v(bk3)=1.25e-1") && next.contains("v(l3)=1.25e-1"));
        // a stored segment reads back
        let cyc: Vec<String> = (0..SEGMENT)
            .map(|_| {
                let x = vec!["1e-3"; 1 + 2 * (ORDER + 1) + STROBES];
                format!("c {}", x.join(" "))
            })
            .collect();
        let s = format!(
            "{}\ns {}\n",
            cyc.join("\n"),
            vec!["0.5"; names.len()].join(" ")
        );
        let (got, end) = parse(&s, &names).unwrap();
        assert_eq!(got.len(), SEGMENT);
        assert_eq!(got[0].v.len(), ORDER + 1);
        assert_eq!(end[0], ("bk3".to_string(), 0.5));
        assert!(parse("c 1\n", &names).is_none());
    }

    #[test]
    fn the_store_key_holds_the_steps_and_the_temperature() {
        let at = |steps, temp| key("drift -286 ppm", "deck\n", steps, temp);
        // two runs that differ only in the steps or only in the temperature,
        // from the stored pair and from any other
        assert_ne!(at(8192, 25.0), at(4096, 25.0));
        assert_ne!(at(8192, 25.0), at(8192, 85.0));
        assert_ne!(at(4096, 85.0), at(2048, 85.0));
        assert_ne!(at(4096, 85.0), at(4096, 0.0));
        // the deck and the case still count
        assert_ne!(at(4096, 85.0), key("drift -286 ppm", "deck2\n", 4096, 85.0));
        assert_ne!(at(4096, 85.0), key("drift -143 ppm", "deck\n", 4096, 85.0));
        // the stored segments (8192 steps, 25 °C) keep the old key
        assert_eq!(STORED, (8192, 25.0));
        assert_eq!(
            at(8192, 25.0),
            wire::key("slow", "drift -286 ppm", "deck\n")
        );
        assert!(at(4096, 85.0).contains("-slow-drift_-286_ppm-"));
        // a segment's file: its plant's temperature and STEPS
        let (d, t) = (design(), timing(&px::PICKS[0]));
        let tools = Tools {
            ngspice: "ngspice".into(),
            lib_dir: "".into(),
            osdi: "".into(),
            models: "".into(),
        };
        let p = Plant {
            tools: &tools,
            temp: 85.0,
            design: &d,
            timing: &t,
            ph: 3,
            tau: 1e-11,
        };
        let dir = Path::new("store");
        let got = stored(&p, &CASES[2], "deck\n", dir);
        let want = key(CASES[2].name, "deck\n", STEPS, 85.0);
        assert_eq!(got, dir.join(format!("{want}.txt")));
        let cold = Plant { temp: 25.0, ..p };
        let old = wire::key("slow", CASES[2].name, "deck\n");
        assert_eq!(
            stored(&cold, &CASES[2], "deck\n", dir),
            dir.join(format!("{old}.txt"))
        );
    }
}
