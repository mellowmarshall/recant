//! The traps' own run (issue #426, items 3 to 5; the traps:
//! [`crate::bank_even::with_traps`]): one rail's bank with its traps, the
//! rest of the rail and the block copies' equivalent R–C, and the block's
//! measured even current as a source, over thousands of cycles, the traps
//! starting EMPTY.
//!
//! **Why.** #398's coupled 8-phase deck ran 7 cycles from the rail model's
//! even steady state; a trap's envelope at Q 3500 is 557 cycles at 2ω, so
//! that run read the model's start back and did not test the trap. This
//! deck has no transistors (the block is its current, measured on the
//! calibrated ASAP7 cards on the ideal target wave), so a cycle costs a
//! slow-loop segment's memory, and the run is long enough for a trap to
//! fill from zero.
//!
//! **The deck** ([`segment_deck`]). The rail's split folds the block
//! copies' equivalent capacitance into the R–C rest (both have the stage
//! time `τ`, so the two branches are one: `jωC/(1 + jωτ)` is linear in
//! `C`), as the rail model [`crate::bank_even::rail_y`] has them. The
//! drive is the locked drive of the odd target on the (drifted) plant with
//! no block current, so the odd wave sits on target; the even source
//! draws `R I_k` (k = 2, 4, 6) from the node, a piecewise-linear current
//! of [`PWL`] points per cycle. Its cycles are the block run's, in a fresh
//! random order per pass ([`order`]): the source's data-borne part is not
//! periodic. Each trap and the node start at the odd target only (no even
//! content). By superposition, the even content does not depend on the
//! odd drive (the deck is linear).
//!
//! **Results** (`tests/bank_trap_run.rs`, φ5, the worst rail of #398's
//! coupled deck, 10 MHz #290 pick; the steady state is cycles 2560–3071,
//! where the fill's 16-cycle mean is 0.08 mV from steady at its start).
//! Without traps the deck reads 8.84 / 5.23 / 2.24 mV at k = 2/4/6: the
//! rail model at the source's gain ([`pwl_gain`]) to 0.01 %; the coupled
//! deck reads 2.5 / 3.9 / 3.0 % below the deck's full-source value. With
//! the traps starting empty, the 2nd harmonic falls from 8.69 mV and
//! reaches 1/e of its way at cycle 560 (the model's envelope: 557
//! cycles); its steady mean is 1.20 / 0.63 / 0.25 mV, the rail model's at
//! the source's gain +0.4–0.5 / +0.7–0.9 / +1.2–1.3 %, for 3 source
//! orders. Cycle by cycle the 2nd harmonic runs 0.96–1.45 mV: that is the
//! spread of the 16 measured block cycles (the cycles of one block cycle
//! differ by 0.16 mV at most). Drifted with the bank, the traps leave
//! 1.96 / 1.02 / 0.40 mV at −143 ppm and 3.68 / 1.86 / 0.72 mV at
//! −286 ppm (one source order each; ×1.63 and ×3.06 at k = 2), the rail
//! model's at the source's gain within 0.2 % at k = 2 and +1.2–1.5 % /
//! +2.7–3.4 % at k = 4 / 6. The deck and the model are both linear with
//! the same ideal resonators, so this checks the deck and the model's
//! algebra, not a real resonator. The traps' trim from the temperature
//! reading ([`Trapped::trim`], #453): [`crate::bank_trap_trim`].
//!
//! **Segments.** As in [`crate::bank_slow_segment`]: [`SEGMENT`] cycles per
//! ngspice run, the next starting from the last's state by `.ic`, each
//! stored as it ends, keyed by its deck.

use crate::bank::{Cx, Design, Load, ORDER};
use crate::bank_cosim::{self as bc, Drive, Split, theta};
use crate::bank_cosim_deck::{self as deck, GYRATOR, Rail};
use crate::bank_cosim_wire as wire;
use crate::bank_even::EVENS;
use crate::bank_trap_trim::{Trim, retuned};
use crate::clocks::Timing;
use crate::deck::Tools;
use crate::s2lal_tran::{Run, col, steered};
use std::fmt::Write as _;
use std::path::Path;

/// Cycles per ngspice run.
pub const SEGMENT: usize = 16;

/// Largest steps per cycle: half the slow loop's
/// ([`crate::bank_cosim::STEPS`]). The trapezoid detunes a resonator by
/// `(ωh)²/12`: the 6ω trap by 7 ppm (0.05 of its half-bandwidth at
/// Q 3500: its |Z| at 6ω rises 0.12 %), the 9th's resonator by 16 ppm;
/// the even content does not depend on the odd wave (the deck is linear).
pub const STEPS: usize = 4096;

/// A segment's estimated peak memory per cycle, bytes (the slow loop's
/// 48 MiB at twice the steps, with the traps' and the source's share).
pub const SEGMENT_CYCLE: u64 = 40 << 20;

/// The even source's points per cycle (16 per period at 6ω).
pub const PWL: usize = 96;

/// The version of what a segment extracts from its run (the harmonics,
/// the traps' loss): part of a segment's store key. Version 1 segments
/// took the loss from the undrifted design's `R_m`; it now comes from the
/// plant's ([`loss_traps`], #453 review). Every stored segment has no
/// actuator resistance, and there the two differ by the drift's share of
/// `R_m` only (+0.029 % at −286 ppm untrimmed, within 0.008 % trimmed),
/// so the version is kept and no stored run is lost.
pub const EXTRACT: u32 = 1;

/// The gain of the piecewise-linear source at harmonic `k`: linear
/// interpolation of [`PWL`] samples per cycle passes `sinc²(πk/PWL)`
/// (0.14 / 0.57 / 1.28 % low at k = 2/4/6).
pub fn pwl_gain(k: usize) -> f64 {
    let x = std::f64::consts::PI * k as f64 / PWL as f64;
    (x.sin() / x).powi(2)
}

/// The loss in a motional resistance `rm` over the points `pts` (time,
/// the gyrator capacitor's voltage `v(x)`): `∫ R_m (g v(x))² dt`, the
/// branch current being `g v(x)` ([`GYRATOR`]), J.
pub fn motional_loss(rm: f64, pts: &[(f64, Vec<f64>)]) -> f64 {
    let p = |y: &[f64]| rm * (GYRATOR * y[0]).powi(2);
    pts.windows(2)
        .map(|w| 0.5 * (p(&w[0].1) + p(&w[1].1)) * (w[1].0 - w[0].0))
        .sum()
}

/// The store key of a segment with deck `text` at drift `ppm`: the deck,
/// the steps per cycle, the temperature and [`EXTRACT`].
pub fn key(text: &str, ppm: f64, temp: f64) -> String {
    let full = format!("{text}* steps {STEPS} temp {temp} extract {EXTRACT}\n");
    wire::key("trap", &format!("{ppm}"), &full)
}

/// [`key`] with the TT card at `models` when it is not a kept card
/// ([`crate::bank_card_key::keyed`], issue #494): the deck and the card.
pub fn card_key(text: &str, tools: &Tools, ppm: f64, temp: f64) -> Result<String, String> {
    let card = crate::bank_card_key::model_text(tools)?;
    Ok(card_key_with(text, &card, ppm, temp))
}

/// The model text of `r`'s tools that its segments' keys hold, read once
/// per run ([`card_key_with`]; issues #494, #502).
pub fn stored_card(r: &Trapped) -> Result<String, String> {
    crate::bank_card_key::model_text(r.tools)
}

/// [`card_key`] with the model text `card` read
/// ([`crate::bank_card_key::model_text`]).
pub fn card_key_with(text: &str, card: &str, ppm: f64, temp: f64) -> String {
    match crate::bank_card_key::keyed(card) {
        None => key(text, ppm, temp),
        Some(c) => key(&format!("{text}{c}"), ppm, temp),
    }
}

/// The rail as the reduced deck has it: the block copies' equivalent
/// capacitance folded into the rest, one copy.
pub fn reduced(s: &Split) -> Split {
    Split {
        c_block: 0.0,
        replicas: 1,
        rest: Load {
            c: s.rest.c + s.replicas as f64 * s.c_block,
            tau: s.rest.tau,
        },
    }
}

/// `cycles` block cycles in random orders (`seed`): each pass of `n`
/// cycles holds every one of the `n` once (a splitmix shuffle).
pub fn order(n: usize, cycles: usize, seed: u64) -> Vec<usize> {
    let mut z = seed;
    let mut next = move || {
        z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = z;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    };
    let mut out = Vec::with_capacity(cycles);
    while out.len() < cycles {
        let mut p: Vec<usize> = (0..n).collect();
        for i in (1..n).rev() {
            p.swap(i, (next() % (i as u64 + 1)) as usize);
        }
        out.extend(p);
    }
    out.truncate(cycles);
    out
}

/// What a run shares.
pub struct Trapped<'a> {
    /// The tools.
    pub tools: &'a Tools,
    /// °C.
    pub temp: f64,
    /// The bank with its traps, as trimmed.
    pub design: &'a Design,
    /// The timing.
    pub timing: &'a Timing,
    /// The phase.
    pub ph: usize,
    /// The rail ([`reduced`]).
    pub split: &'a Split,
    /// Per block cycle, the copies' even current drawn from the rail
    /// (k = 2, 4, 6; A, the phase's reference).
    pub source: &'a [[Cx; 3]],
    /// The traps' trim from the temperature reading (none: the traps
    /// drift with the bank).
    pub trim: Option<Trim>,
}

impl Trapped<'_> {
    /// The plant at drift `ppm`: the design drifted, its traps retuned by
    /// [`Trapped::trim`] ([`crate::bank_trap_trim::retuned`]).
    pub fn plant(&self, ppm: f64) -> Design {
        self.trim.map_or_else(
            || self.design.shifted(ppm),
            |t| retuned(self.design, ppm, t),
        )
    }
}

/// One cycle: the node's harmonics `0 ..= ORDER` and each trap's motional
/// loss, J.
#[derive(Debug, Clone, PartialEq)]
pub struct TrapCycle {
    /// Harmonics, V.
    pub v: Vec<Cx>,
    /// Per trap (the design's even resonators, in order), J.
    pub loss: Vec<f64>,
}

/// The source's value at time `x` of a cycle whose phasors are `i`.
fn source_at(t: &Timing, ph: usize, i: &[Cx; 3], x: f64) -> f64 {
    let th = theta(t, ph, x);
    EVENS
        .iter()
        .zip(i)
        .map(|(&k, c)| (*c * Cx::polar(1.0, k as f64 * th)).re)
        .sum()
}

/// The even source over the cycles `seq` of `r.source`, from time 0.
pub fn pwl(r: &Trapped, seq: &[usize]) -> String {
    let tc = r.timing.cycle();
    let mut pts = Vec::new();
    for (n, &c) in seq.iter().enumerate() {
        for q in 0..PWL {
            let x = (n as f64 + q as f64 / PWL as f64) * tc;
            pts.push((x, source_at(r.timing, r.ph, &r.source[c], x)));
        }
    }
    let end = seq.len() as f64 * tc;
    let last = seq
        .last()
        .map_or(0.0, |&c| source_at(r.timing, r.ph, &r.source[c], end));
    pts.push((end, last));
    let mut out = format!("Iev{0} bk{0} 0 PWL(", r.ph);
    for ch in pts.chunks(6) {
        let v: Vec<String> = ch.iter().map(|(x, y)| format!("{x:e} {y:e}")).collect();
        let _ = write!(out, "\n+ {}", v.join(" "));
    }
    out.push_str(")\n");
    out
}

/// The deck of the segment of cycles `seq` at drift `ppm`, from `state`
/// (none: the odd target, the traps empty).
pub fn segment_deck(
    r: &Trapped,
    ppm: f64,
    seq: &[usize],
    state: Option<&[(String, f64)]>,
) -> String {
    let plant = r.plant(ppm);
    let j = Drive::locked(&plant, r.split, &[Cx::default(); ORDER + 1]);
    let rail = Rail {
        ph: r.ph,
        split: r.split,
        drive: deck::sines(&plant, r.timing, r.ph, &j) + &pwl(r, seq),
        even: None,
    };
    let body = format!("Vph{0} ph{0} 0 0\n", r.ph);
    let text = deck::deck(&body, &plant, r.timing, &[rail]).expect("its own source");
    let Some(st) = state else { return text };
    let mut out: String = text
        .lines()
        .filter(|l| !l.starts_with(".ic "))
        .map(|l| format!("{l}\n"))
        .collect();
    for ch in st.chunks(8) {
        let v: Vec<String> = ch.iter().map(|(n, x)| format!("v({n})={x:e}")).collect();
        let _ = writeln!(out, ".ic {}", v.join(" "));
    }
    out
}

/// The state nodes of the rail.
fn states(d: &Design, ph: usize) -> Vec<String> {
    let mut v = vec![format!("bk{ph}")];
    for m in 0..d.res.len() {
        v.extend([format!("x{ph}_{m}"), format!("b{ph}_{m}")]);
    }
    v.push(format!("l{ph}"));
    v
}

/// The design's traps: (index, resonator's `R_m`).
fn trap_index(d: &Design) -> Vec<(usize, f64)> {
    d.res
        .iter()
        .enumerate()
        .filter(|(_, r)| r.k % 2 == 0)
        .map(|(m, r)| (m, r.rm))
        .collect()
}

/// The traps whose motional loss a segment at drift `ppm` reads: (index,
/// the plant's `R_m`, the trim's actuator included).
pub fn loss_traps(r: &Trapped, ppm: f64) -> Vec<(usize, f64)> {
    trap_index(&r.plant(ppm))
}

/// A segment's cycles and end state.
type Segment = (Vec<TrapCycle>, Vec<(String, f64)>);

/// A stored segment ([`segment`]).
fn parse(s: &str, names: &[String], traps: usize) -> Option<Segment> {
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
            "c" if x.len() == h + traps => cycles.push(TrapCycle {
                v: x[..h].chunks(2).map(|c| Cx::new(c[0], c[1])).collect(),
                loss: x[h..].to_vec(),
            }),
            "s" if x.len() == names.len() => end = Some(names.iter().cloned().zip(x).collect()),
            _ => return None,
        }
    }
    Some((cycles, end?))
}

/// One segment: run, or read from the store `dir`.
fn segment(
    r: &Trapped,
    ppm: f64,
    seq: &[usize],
    state: Option<&[(String, f64)]>,
    (card, dir): (&str, &Path),
) -> Result<Segment, String> {
    let d = r.design;
    let text = segment_deck(r, ppm, seq, state);
    let path = dir.join(format!("{}.txt", card_key_with(&text, card, ppm, r.temp)));
    let names = states(d, r.ph);
    let traps = loss_traps(r, ppm);
    if let Some(hit) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| parse(&s, &names, traps.len()))
        .filter(|h| h.0.len() == seq.len())
    {
        return Ok(hit);
    }
    let t = r.timing;
    let node = format!("v(bk{})", r.ph);
    let mut want = vec![node.clone()];
    want.extend(names.iter().map(|n| format!("v({n})")));
    let run = Run {
        title: &format!("trap run, {ppm} ppm"),
        temp: r.temp,
        vdd: t.vdd,
        tstop: seq.len() as f64 * t.cycle(),
        tmax: t.cycle() / STEPS as f64,
        saved: Some(&[]),
    };
    let tab = crate::ngspice::sized(seq.len() as u64 * SEGMENT_CYCLE, || {
        steered(r.tools, &run, &text, ("", ""), &want)
    })?
    .0;
    let time = col(&tab, "time")?;
    let v = col(&tab, &node)?;
    let xs: Vec<&[f64]> = traps
        .iter()
        .map(|(m, _)| col(&tab, &format!("v(x{}_{m})", r.ph)))
        .collect::<Result<_, _>>()?;
    let mut cycles = Vec::new();
    for n in 0..seq.len() {
        let (a, b) = (n as f64 * t.cycle(), (n + 1) as f64 * t.cycle());
        let h = bc::harmonics(&bc::span(time, &[v], a, b), t, r.ph, ORDER);
        let loss = traps
            .iter()
            .zip(&xs)
            .map(|((_, rm), x)| motional_loss(*rm, &bc::span(time, &[x], a, b)))
            .collect();
        cycles.push(TrapCycle { v: h, loss });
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
        let nums: Vec<String> =
            y.v.iter()
                .flat_map(|x| [x.re, x.im])
                .chain(y.loss.iter().copied())
                .map(|x| format!("{x:e}"))
                .collect();
        let _ = writeln!(out, "c {}", nums.join(" "));
    }
    let st: Vec<String> = end.iter().map(|x| format!("{:e}", x.1)).collect();
    let _ = writeln!(out, "s {}", st.join(" "));
    std::fs::write(&path, out).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((cycles, end))
}

/// The run of `seq`'s cycles at drift `ppm` (traps empty at cycle 0),
/// through the store `dir`.
pub fn run(r: &Trapped, ppm: f64, seq: &[usize], dir: &Path) -> Result<Vec<TrapCycle>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // the model text once per run (the binary is about 1.2 MB)
    let card = stored_card(r)?;
    let mut state: Option<Vec<(String, f64)>> = None;
    let mut all = Vec::with_capacity(seq.len());
    for s in seq.chunks(SEGMENT) {
        let (got, end) = segment(r, ppm, s, state.as_deref(), (&card, dir))?;
        all.extend(got);
        state = Some(end);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, PICKS, QModel};
    use crate::bank_cosim::timing;
    use crate::bank_even::with_traps;
    use crate::lal2_prefix as px;

    fn design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        with_traps(&Design::new(PICKS[0], (data, none), QModel::Equal), 1e-13)
    }

    fn tools() -> Tools {
        Tools {
            ngspice: "ngspice".into(),
            lib_dir: "".into(),
            osdi: "".into(),
            models: "".into(),
        }
    }

    #[test]
    fn the_reduced_rail_folds_the_copies_into_the_rest() {
        let s = Split {
            c_block: 2e-15,
            replicas: 10,
            rest: Load {
                c: 1e-12,
                tau: 1e-11,
            },
        };
        let r = reduced(&s);
        assert_eq!((r.c_block, r.replicas), (0.0, 1));
        assert!((r.rest.c - 1.02e-12).abs() < 1e-24);
        // the two R–C branches with one τ are the one branch, at any ω
        let blk = Load {
            c: 2e-14,
            tau: 1e-11,
        };
        let w = 2e9;
        let (a, b) = (s.rest.y(w) + blk.y(w), r.rest.y(w));
        assert!((a - b).abs() < 1e-12 * a.abs(), "{a:?} {b:?}");
    }

    #[test]
    fn each_pass_is_every_block_cycle_once() {
        let o = order(16, 40, 7);
        assert_eq!(o.len(), 40);
        for p in o.chunks(16).take(2) {
            let mut q = p.to_vec();
            q.sort_unstable();
            assert_eq!(q, (0..16).collect::<Vec<_>>());
        }
        assert_ne!(o[..16], o[16..32], "a fresh order per pass");
        assert_eq!(o, order(16, 40, 7));
        assert_ne!(o, order(16, 40, 8));
    }

    #[test]
    fn the_deck_draws_the_even_source_and_starts_the_traps_empty() {
        let d = design();
        let t = timing(&px::PICKS[0]);
        let s = reduced(&Split {
            c_block: 0.0,
            replicas: 1,
            rest: Load {
                c: C_REF,
                tau: 1e-11,
            },
        });
        let src = [[Cx::new(1e-5, 0.0), Cx::new(0.0, 2e-5), Cx::new(-3e-6, 1e-6)]; 2];
        let tl = tools();
        let r = Trapped {
            tools: &tl,
            temp: 25.0,
            design: &d,
            timing: &t,
            ph: 5,
            split: &s,
            source: &src,
            trim: None,
        };
        let text = segment_deck(&r, -286.0, &[1, 0], None);
        assert!(text.contains("Iev5 bk5 0 PWL("));
        // the source's points: PWL per cycle, and the end
        let line: String = text
            .lines()
            .skip_while(|l| !l.starts_with("Iev5"))
            .take_while(|l| l.starts_with("Iev5") || l.starts_with('+'))
            .collect();
        let nums: Vec<f64> = line
            .split_once("PWL(")
            .unwrap()
            .1
            .split(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == '+')
            .filter_map(|w| w.parse().ok())
            .collect();
        assert_eq!(nums.len(), 2 * (2 * PWL + 1));
        // a point is Σ_k Re{I_k e^{jkθ}} at its time, by hand
        let (x, y) = (nums[2 * 7], nums[2 * 7 + 1]);
        let th = theta(&t, 5, x);
        let want: f64 = [2.0, 4.0, 6.0]
            .iter()
            .zip(&src[1])
            .map(|(k, c)| c.re * (k * th).cos() - c.im * (k * th).sin())
            .sum();
        assert!((y - want).abs() < 1e-12, "{y} {want}");
        // the traps start empty: each trap's start current is the odd
        // target's only (the deck's own start with no even part)
        let plant = d.shifted(-286.0);
        let ic = |text: &str, n: &str| -> f64 {
            text.lines()
                .filter(|l| l.starts_with(".ic "))
                .flat_map(|l| l.split(' '))
                .find_map(|w| {
                    w.strip_prefix(&format!("v({n})="))
                        .and_then(|v| v.parse().ok())
                })
                .unwrap()
        };
        let plain = deck::deck(
            "Vph5 ph5 0 0\n",
            &plant,
            &t,
            &[Rail {
                ph: 5,
                split: &s,
                drive: String::new(),
                even: None,
            }],
        )
        .unwrap();
        for (m, res) in d.res.iter().enumerate() {
            if res.k % 2 == 0 {
                let n = format!("x5_{m}");
                assert_eq!(ic(&text, &n), ic(&plain, &n), "{n}");
            }
        }
        // the drift moves the traps with the bank
        assert!(text.contains(&format!("{:e}", plant.res[5].lm * GYRATOR * GYRATOR)));
        // a later segment starts from the state given
        let st: Vec<(String, f64)> = states(&d, 5).into_iter().map(|n| (n, 0.25)).collect();
        let next = segment_deck(&r, 0.0, &[0], Some(&st));
        assert_eq!(next.matches(".ic ").count(), st.len().div_ceil(8));
        assert!(next.contains("v(x5_6)=2.5e-1"));
    }

    #[test]
    fn the_pwl_source_passes_each_harmonic_at_its_sinc_squared() {
        // by hand: k = 2 at 96 points, x = π/48
        let x = std::f64::consts::PI / 48.0;
        assert!((pwl_gain(2) - (x.sin() / x).powi(2)).abs() < 1e-15);
        assert!((pwl_gain(6) - 0.98721).abs() < 1e-5, "{}", pwl_gain(6));
        // numerically: the k-th Fourier component of the linear
        // interpolation of PWL samples of cos kθ
        for k in [2usize, 4, 6] {
            let n = 64 * PWL;
            let at = |th: f64| {
                let u = th / (2.0 * std::f64::consts::PI) * PWL as f64;
                let (i, f) = (u.floor(), u - u.floor());
                let c = |j: f64| (k as f64 * 2.0 * std::f64::consts::PI * j / PWL as f64).cos();
                (1.0 - f) * c(i) + f * c(i + 1.0)
            };
            let a: f64 = (0..n)
                .map(|q| {
                    let th = 2.0 * std::f64::consts::PI * (q as f64 + 0.5) / n as f64;
                    at(th) * (k as f64 * th).cos()
                })
                .sum::<f64>()
                * 2.0
                / n as f64;
            assert!(
                (a / pwl_gain(k) - 1.0).abs() < 1e-4,
                "k={k}: {a} {}",
                pwl_gain(k)
            );
        }
    }

    #[test]
    fn a_traps_loss_is_its_resistance_times_the_square_of_g_v() {
        // a constant v(x) of 2 V over 3 ns in 1 kΩ: the branch current is
        // g·v = 2 mA, the loss 1e3 · 4e-6 · 3e-9 = 1.2e-11 J
        let pts: Vec<(f64, Vec<f64>)> = (0..4).map(|q| (q as f64 * 1e-9, vec![2.0])).collect();
        assert!((motional_loss(1e3, &pts) - 1.2e-11).abs() < 1e-24);
        // a ramp from 0 to 1 V over 1 s: ∫ R (g t)² dt by the trapezoid on
        // 2 points is R g² / 2
        let r = vec![(0.0, vec![0.0]), (1.0, vec![1.0])];
        assert!((motional_loss(2.0, &r) - GYRATOR * GYRATOR).abs() < 1e-18);
    }

    #[test]
    fn the_store_key_holds_the_deck_the_steps_and_the_temperature() {
        let k = key("deck", -286.0, 25.0);
        assert!(k.contains("-trap--286-"), "{k}");
        assert_ne!(k, key("deck", -286.0, 26.0));
        assert_ne!(k, key("deck2", -286.0, 25.0));
        assert_ne!(k, crate::bank_cosim_wire::key("trap", "-286", "deck"));
    }

    #[test]
    fn a_stored_segment_reads_back() {
        let d = design();
        let names = states(&d, 5);
        let traps = trap_index(&d);
        assert_eq!(
            traps.iter().map(|x| d.res[x.0].k).collect::<Vec<_>>(),
            EVENS
        );
        let c = format!("c {}", vec!["1e-3"; 2 * (ORDER + 1) + 3].join(" "));
        let s = format!("{c}\n{c}\ns {}\n", vec!["0.5"; names.len()].join(" "));
        let (got, end) = parse(&s, &names, 3).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].loss, vec![1e-3; 3]);
        assert_eq!(end[0], ("bk5".to_string(), 0.5));
        assert!(parse(&format!("{c}\n"), &names, 3).is_none());
        assert!(parse(&s, &names, 2).is_none());
    }
}
