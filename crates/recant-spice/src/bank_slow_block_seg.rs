//! The segments of the slow loop on the real 8-phase block (issue #716; the
//! loop: [`crate::bank_slow_block`]): one ngspice run of [`SEGMENT`] cycles
//! of #295's 8-phase co-simulation deck ([`crate::bank_phases`]: every
//! phase's rail is #18's bank, the real prefix-slice cells on the median
//! wire draw from and return to their own phases), its restart, its store
//! key and its store.
//!
//! **The chain of a segment.** The run's data are one stream,
//! [`Pattern::waves`] of the run's cycles; the segment from cycle `first`
//! takes the waves `first − 1 … first + SEGMENT` of it, so every cycle sees
//! the data it sees in one long run, and the sources run one wave past the
//! segment's end (issue #520) while ngspice stops at it.
//!
//! **The restart** (`.ic`). A segment ends on a cycle boundary, where every
//! clock and helper source restarts in phase (they are periodic from one
//! cycle before the run). Its end state is read in ngspice after the run
//! (`print v(n)[n_end]`, kept vectors only): every bank state of the eight
//! rails ([`bank_states`]: the node, each resonator's gyrator and motional
//! capacitors, the rest's capacitor) and every node of the block's devices
//! less the nodes of ideal sources ([`block_states`]). The next segment's deck drops the start (`.ic`,
//! `.nodeset`) for `.ic` of that state ([`restart`]). Each segment's first
//! point is read too, so a restart's continuity error is measured.
//!
//! **The store key** ([`key`], #603/#606) holds the deck (its drives, its
//! data and its `.ic`) and, beside it, the steps per cycle, the largest
//! step, the clocks' ramp and flat time, the segment's first cycle (the
//! strobes' phases follow it), the corner and its temperature (finite, or
//! no key), the bench's fingerprint, the model card with the BSIM-CMG
//! binary's fingerprint ([`crate::bank_card_key::model_text`]), and the
//! reduced-output extraction spec (`SEGMENT`, `STROBES`, `ROTATIONS`,
//! `strobe` angles, plus literal tags `+1T` and `cosim v1` that must be
//! bumped manually if the time shift or `cosim_cycles` extraction changes):
//! always, in a store of its own (no kept card at an older key).
//!
//! **The block's logic** (issue #754, [`Ctx::check_logic`],
//! [`crate::bank_slow_block_logic`]): each segment's stage outputs checked
//! over its cycles (from cycle 1 in the first, whose cycle 0 settles the
//! start; from cycle 0 after a restart) and kept as its `l` lines, under
//! the tag `cosim v2 logic` in place of `cosim v1` ([`key_with`]); a stored
//! segment without them is not a hit. A failed check is a result, not an
//! error.
//!
//! **A switched ballast** (issue #724, [`crate::bank_ballast_deck`]): its
//! branches, gates and start are in the deck (so in the key), its `blm` and
//! `bls` nodes in the state, and each cycle's ballast meters in the stored
//! segment's `b` lines.
//!
//! **Complete-OP `uic` restarts** (issue #803, [`Ctx::uic_restart`],
//! [`crate::bank_slow_block_uic`]): opt-in on restart segments (`state` is
//! `Some`); captures the exact `t = 0` operating point across all voltage nodes
//! and runs `tran <UIC_TSTEP> ... uic` under the store-key tag [`uic::KEY_TAG`] so
//! Sparse 1.3 keeps the sparse pivot order while segment 0 stays untouched.

use crate::bank::{Cx, Design, ORDER};
use crate::bank_ballast::FinBallast;
use crate::bank_ballast_deck::{self as bbd, BalCycle};
use crate::bank_cosim::{self as bc, CoCycle, Pattern};
use crate::bank_cosim_coupled::{Banked, cosim_tmax, coupled_deck, trapped_peak};
use crate::bank_cosim_deck as deck;
use crate::bank_cosim_jobs::Ctx;
use crate::bank_slow::{ROTATIONS, STROBES, strobe};
use crate::bank_slow_block_logic as sbl;
use crate::bank_slow_block_uic as uic;
use crate::bank_slow_run::{Cycle, strobe_time};
use crate::clocks::Timing;
use crate::lal2_chain::Chain;
use crate::lal2_chain_jobs::fingerprint;
use crate::lal2_chain_logic::{Logic, check_logic};
use crate::lal2_prefix as px;
use crate::s2lal_tran::{Run, col, steered_threads, steered_uic};
use crate::vdd_flavor::Cond;
use std::path::Path;

/// The store format's version (in every key).
pub const VERSION: u32 = 1;

/// Cycles per ngspice run (divides every `M`).
pub const SEGMENT: usize = 16;

/// A kept node's share of a segment's peak per step, bytes (a double per
/// point, with ngspice's own vector overhead and the steps refined at the
/// edges).
pub const NODE_POINT: u64 = 12;

/// Node voltages by name, V.
pub type State = Vec<(String, f64)>;

/// One phase's cycle of a segment: the co-simulated cycle and the node at
/// the cycle's strobes (V).
#[derive(Debug, Clone, PartialEq)]
pub struct PhaseCycle {
    /// The cycle.
    pub co: CoCycle,
    /// The node at the strobes.
    pub strobed: Vec<f64>,
}

impl PhaseCycle {
    /// The cycle as the slow loop's margins read it.
    pub fn cycle(&self) -> Cycle {
        Cycle {
            v: self.co.v.clone(),
            band: self.co.band,
            strobed: self.strobed.clone(),
        }
    }
}

/// What a segment's run cost: wall time (s), peak memory (bytes, ngspice's
/// `VmHWM`), time points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meta {
    /// Wall time, s.
    pub wall: f64,
    /// Peak memory, bytes.
    pub peak: u64,
    /// Time points.
    pub points: usize,
}

/// A segment: per phase its cycles, its first and its end state.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    /// Per phase (phase order), per cycle.
    pub cycles: Vec<Vec<PhaseCycle>>,
    /// The state at the first point.
    pub start: State,
    /// The state at the end.
    pub end: State,
    /// The run's cost.
    pub meta: Meta,
}

/// The chain of the segment of `len` cycles from cycle `first` of a run of
/// `total` cycles of pattern `p` (module notes).
pub fn chain(
    p: Pattern,
    balanced: bool,
    (first, len, total): (usize, usize, usize),
) -> Result<Chain, String> {
    if first + len > total {
        return Err(format!("cycles {first} + {len} past {total}"));
    }
    let w = p.waves(total);
    let mut c = px::chain(&w[first..first + len + 2]);
    c.balanced = balanced;
    Ok(c)
}

/// The bank states of `rails` (module notes).
pub fn bank_states(d: &Design, rails: &[Banked]) -> Vec<String> {
    let mut v = Vec::new();
    for r in rails {
        let ph = r.ph;
        v.push(format!("bk{ph}"));
        for m in 0..d.res.len() {
            v.extend([format!("x{ph}_{m}"), format!("b{ph}_{m}")]);
        }
        if r.split.rest.c > 0.0 {
            v.push(format!("l{ph}"));
        }
    }
    v
}

/// The block nodes of the deck body `text`: every node of its devices
/// (`R`, `C`, `L`: two; `N`, `M`: four), less ground and every node an
/// ideal source sets, once each in order of first use.
pub fn block_states(text: &str) -> Vec<String> {
    let lines = || text.lines().map(str::trim_start);
    let driven: Vec<String> = lines()
        .filter(|l| l.starts_with(['V', 'v']))
        .filter_map(|l| l.split_whitespace().nth(1))
        .map(str::to_ascii_lowercase)
        .collect();
    let mut out: Vec<String> = Vec::new();
    for l in lines() {
        let n = match l.chars().next().map(|c| c.to_ascii_uppercase()) {
            Some('R' | 'C' | 'L') => 2,
            Some('N' | 'M') => 4,
            _ => continue,
        };
        for w in l.split_whitespace().skip(1).take(n) {
            let low = w.to_ascii_lowercase();
            if low != "0" && low != "gnd" && !driven.contains(&low) && !out.contains(&low) {
                out.push(low);
            }
        }
    }
    out
}

/// The deck `text` restarted from `state`: its `.ic` and `.nodeset` start
/// dropped for `.ic` of every node of `state`.
pub fn restart(text: &str, state: &[(String, f64)]) -> String {
    let mut out: String = text
        .lines()
        .filter(|l| !l.starts_with(".ic ") && !l.starts_with(".nodeset "))
        .map(|l| format!("{l}\n"))
        .collect();
    for ch in state.chunks(8) {
        let v: Vec<String> = ch.iter().map(|(n, x)| format!("v({n})={x:e}")).collect();
        out.push_str(&format!(".ic {}\n", v.join(" ")));
    }
    out
}

/// The `.control` lines after `tran` that print each node of `names` at
/// the first and the last point.
pub fn prints(names: &[String]) -> String {
    let mut s = String::from("set numdgt=15\nlet n_end = length(time) - 1\n");
    for n in names {
        s.push_str(&format!("print v({n})[0]\nprint v({n})[n_end]\n"));
    }
    s
}

/// The first and the last state of `names` from ngspice's output `out` of
/// [`prints`].
pub fn read_prints(out: &str, names: &[String]) -> Result<(State, State), String> {
    let mut got = std::collections::BTreeMap::new();
    for l in out.lines() {
        if let Some((a, b)) = l.split_once(" = ")
            && let Ok(x) = b.trim().parse::<f64>()
        {
            got.insert(a.trim().to_ascii_lowercase(), x);
        }
    }
    let at = |n: &str, i: &str| {
        let k = format!("v({})[{i}]", n.to_ascii_lowercase());
        got.get(&k)
            .map(|x| (n.to_string(), *x))
            .ok_or(format!("no {k} in ngspice's output"))
    };
    let first = names.iter().map(|n| at(n, "0")).collect::<Result<_, _>>()?;
    let last = names
        .iter()
        .map(|n| at(n, "n_end"))
        .collect::<Result<_, _>>()?;
    Ok((first, last))
}

/// What a segment's store key holds beside its deck (module notes).
#[derive(Debug, Clone, Copy)]
pub struct KeySpec<'a> {
    /// The pattern.
    pub pattern: Pattern,
    /// The deck.
    pub deck: &'a str,
    /// Steps per cycle.
    pub steps: usize,
    /// The largest step, s.
    pub tmax: f64,
    /// The clocks.
    pub timing: &'a Timing,
    /// The segment's first cycle.
    pub first: usize,
    /// Corner and temperature.
    pub cond: Cond,
    /// The bench's fingerprint ([`crate::bank_card_key::bench_fingerprint`]).
    pub bench: u64,
    /// The model text (card and binary, [`crate::bank_card_key::model_text`]).
    pub model: &'a str,
    /// Complete-OP `.ic` + `tran ... uic` restart mode (issue #803).
    pub uic: bool,
}

/// The store key of a segment (module notes); none at a non-finite
/// temperature, step, ramp or flat time.
pub fn key(k: &KeySpec) -> Result<String, String> {
    key_with(k, false)
}

/// [`key`] of a segment that also checks its block's logic (`logic`: the
/// tag `cosim v2 logic` in place of `cosim v1`).
pub fn key_with(k: &KeySpec, logic: bool) -> Result<String, String> {
    let t = k.timing;
    for (what, x) in [
        ("temperature", k.cond.temp),
        ("tmax", k.tmax),
        ("ramp", t.ramp),
        ("flat", t.flat),
    ] {
        if !x.is_finite() {
            return Err(format!("no store key at {what} {x}"));
        }
    }
    let angles: String = (0..ROTATIONS)
        .flat_map(|n| (0..STROBES).map(move |j| format!("{:.12e},", strobe(n, j))))
        .collect();
    let mut text = format!(
        "{}* steps {} tmax {:e}\n* ramp {:e} flat {:e} vdd {:e}\n* first {}\n* corner {} temp {:e}\n* bench {:016x}\n* model {:016x}\n* extract seg {} strobes {} rot {} shift +1T {} angles {:016x}\n",
        k.deck,
        k.steps,
        k.tmax,
        t.ramp,
        t.flat,
        t.vdd,
        k.first,
        k.cond.corner,
        k.cond.temp,
        k.bench,
        fingerprint(k.model),
        SEGMENT,
        STROBES,
        ROTATIONS,
        if logic { "cosim v2 logic" } else { "cosim v1" },
        fingerprint(&angles)
    );
    if k.uic {
        text.push_str(&format!(
            "* restart {} tstep {:e}\n",
            uic::KEY_TAG,
            uic::UIC_TSTEP
        ));
    }
    let label = format!("{:?}", k.pattern).replace([' ', '(', ')'], "_");
    Ok(format!(
        "{VERSION}-slowblk-{label}-{:016x}",
        fingerprint(&text)
    ))
}

/// A segment's estimated peak: [`trapped_peak`] of its rails and cycles
/// and `nodes` kept node vectors at `steps` per cycle.
pub fn bytes((rails, cycles, traps): (usize, usize, usize), (nodes, steps): (usize, usize)) -> u64 {
    trapped_peak(rails, cycles, traps) + (nodes * steps * cycles) as u64 * NODE_POINT
}

/// The text of a stored segment.
pub fn encode(s: &Segment) -> String {
    let m = s.meta;
    let mut out = format!("m {:e} {} {}\n", m.wall, m.peak, m.points);
    for (tag, st) in [("f", &s.start), ("e", &s.end)] {
        for (n, x) in st {
            out.push_str(&format!("{tag} {n} {x:e}\n"));
        }
    }
    for (ph, cs) in s.cycles.iter().enumerate() {
        for y in cs {
            let c = &y.co;
            let nums: Vec<String> =
                c.v.iter()
                    .flat_map(|x| [x.re, x.im])
                    .chain([c.wave, c.band, c.res, c.delivered, c.recovered])
                    .chain([c.block.0, c.block.1, c.sustained, c.stored.0, c.stored.1])
                    .chain(y.strobed.iter().copied())
                    .map(|x| format!("{x:e}"))
                    .collect();
            out.push_str(&format!("c {ph} {}\n", nums.join(" ")));
        }
    }
    out
}

/// A stored segment of `phases` phases of `len` cycles over the state
/// nodes `names` (none if any of it is missing).
pub fn parse(s: &str, (phases, len): (usize, usize), names: &[String]) -> Option<Segment> {
    let h = 2 * (ORDER + 1);
    let mut meta = None;
    let (mut start, mut end) = (Vec::new(), Vec::new());
    let mut cycles = vec![Vec::new(); phases];
    for line in s.lines() {
        let mut w = line.split(' ');
        match w.next()? {
            "m" => {
                meta = Some(Meta {
                    wall: w.next()?.parse().ok()?,
                    peak: w.next()?.parse().ok()?,
                    points: w.next()?.parse().ok()?,
                });
            }
            t @ ("f" | "e") => {
                let n = w.next()?.to_string();
                let x: f64 = w.next()?.parse().ok()?;
                if t == "f" { &mut start } else { &mut end }.push((n, x));
            }
            "c" => {
                let ph: usize = w.next()?.parse().ok()?;
                let x: Vec<f64> = w.map(|v| v.parse().ok()).collect::<Option<_>>()?;
                (x.len() == h + 10 + STROBES).then_some(())?;
                let co = CoCycle {
                    v: x[..h].chunks(2).map(|c| Cx::new(c[0], c[1])).collect(),
                    wave: x[h],
                    band: x[h + 1],
                    res: x[h + 2],
                    delivered: x[h + 3],
                    recovered: x[h + 4],
                    block: (x[h + 5], x[h + 6]),
                    sustained: x[h + 7],
                    stored: (x[h + 8], x[h + 9]),
                };
                let strobed = x[h + 10..].to_vec();
                cycles.get_mut(ph)?.push(PhaseCycle { co, strobed });
            }
            // a ballast's ([`bbd::parse`]), the logic's
            // ([`sbl::parse_lines`])
            "b" | "l" => {}
            _ => return None,
        }
    }
    let same = |st: &State| st.len() == names.len() && st.iter().zip(names).all(|(a, n)| &a.0 == n);
    (cycles.iter().all(|c| c.len() == len) && same(&start) && same(&end)).then_some(())?;
    Some(Segment {
        cycles,
        start,
        end,
        meta: meta?,
    })
}

/// The largest peak ngspice runs recorded after the first `before` peaks.
fn peak_since(before: usize) -> u64 {
    let p = crate::ngspice_budget::BUDGET.peaks();
    p.iter().skip(before).map(|x| x.measured).max().unwrap_or(0)
}

/// One segment of pattern `p` from cycle `first` of a run of `total`
/// cycles, with the rails `rails` (each with its drive for the segment),
/// from `state` (none: the deck's own start), through the store `dir`
/// (`model`: [`crate::bank_card_key::model_text`] of the bench's tools),
/// with the switched ballast `bal` if any (`rails`' rests reduced for it).
/// Also its ballast cycles (per phase; none without), whether it was read
/// from the store, and its block's logic with [`Ctx::check_logic`].
#[allow(clippy::type_complexity)]
pub(crate) fn segment(
    cx: &Ctx,
    rails: &[Banked],
    (p, first, total): (Pattern, usize, usize),
    state: Option<&State>,
    (model, dir): (&str, &Path),
    bal: Option<&FinBallast>,
) -> Result<(Segment, Vec<Vec<BalCycle>>, bool, Option<Logic>), String> {
    let (t, d, b) = (&cx.timing, &cx.design, &cx.bench);
    // a Gate 3b leg runs its own cycles (marked in the deck, so the key)
    let len = cx.leg.map_or(SEGMENT, |l| l.cycles);
    let mut chain = crate::bank_cosim_rot::ctx_segment_chain(cx, p, (first, total))?;
    cx.apply_cells(&mut chain);
    if cx.symtree {
        chain.check()?;
    }
    let body = cx.body(&chain, t);
    let mut own = coupled_deck(&body, d, t, rails)?;
    let mut names = bank_states(d, rails);
    names.extend(block_states(&body));
    if let Some(fb) = bal {
        own = bbd::patch(&own, (d, t), rails, fb, (first, len));
        names.extend(bbd::ballast_states(rails, fb));
    }
    if let Some(l) = cx.leg {
        own.push_str(&format!("* leg {} cycles {:?}\n", l.cycles, l.streams));
    }
    let text = match state {
        None => own,
        Some(st) if st.iter().map(|x| &x.0).eq(names.iter()) => {
            let mut next = restart(&own, st);
            if bal.is_some() {
                next.push_str(&bbd::meter_ic(rails));
            }
            next
        }
        Some(_) => return Err("the state is not this deck's".into()),
    };
    let use_uic = uic::active(cx.uic_restart, state.is_some());
    let steps = cx.cosim_steps.unwrap_or(bc::STEPS);
    let tmax = cosim_tmax(t.cycle(), cx.tmax(t), cx.cosim_steps);
    let bench = crate::bank_card_key::bench_fingerprint(&b.setup, b.tg.shift);
    let spec = KeySpec {
        pattern: p,
        deck: &text,
        steps,
        tmax,
        timing: t,
        first,
        cond: cx.cond,
        bench,
        model,
        uic: use_uic,
    };
    let path = dir.join(format!("{}.txt", key_with(&spec, cx.check_logic)?));
    let shape = (rails.len(), len);
    let read = |s: &str| {
        let bals = if bal.is_some() {
            bbd::parse(s, shape)?
        } else {
            Vec::new()
        };
        let logic = match cx.check_logic {
            true => Some(
                sbl::parse_lines(s)
                    .ok()
                    .flatten()
                    .filter(|g| sbl::fits(g, &chain))?,
            ),
            false => None,
        };
        Some((parse(s, shape, &names)?, bals, logic))
    };
    if let Some((hit, bals, logic)) = std::fs::read_to_string(&path).ok().and_then(|s| read(&s)) {
        return Ok((hit, bals, true, logic));
    }
    let mut cols = vec!["time".to_string()];
    for r in rails {
        cols.extend(deck::vectors(d, r.ph, &r.split));
        if bal.is_some() {
            cols.extend(bbd::vectors(r.ph));
        }
    }
    if cx.check_logic {
        for c in sbl::RAILS.iter().map(|r| format!("v({r})")) {
            if !cols.contains(&c) {
                return Err(format!("the logic check's clock {c} is not read"));
            }
        }
        for c in sbl::logic_cols(&chain) {
            if !names.iter().any(|n| format!("v({n})") == c) {
                return Err(format!("the stage output {c} is not a kept block node"));
            }
            if !cols.contains(&c) {
                cols.push(c);
            }
        }
    }
    let kept: Vec<String> = names.iter().map(|n| format!("v({n})")).collect();
    let r = Run {
        title: &format!("slow loop on the 8-phase block, {} from {first}", p.name()),
        temp: b.setup.temp,
        vdd: t.vdd,
        tstop: len as f64 * t.cycle(),
        tmax,
        saved: Some(&kept),
    };
    let traps = d.res.len() - d.bank.harmonics().count();
    // the kept nodes (a ballast's `blm`/`bls` among them) and its meters
    let meters = bal.map_or(0, |_| 3 * rails.len());
    let est = bytes((rails.len(), len, traps), (names.len() + meters, steps));
    let before = crate::ngspice_budget::BUDGET.peaks().len();
    let clock = std::time::Instant::now();
    let steer = prints(&names);
    let threads = cx.threads.max(1);
    let (mut tab, out) = crate::ngspice::sized(est, || {
        if use_uic {
            let given = uic::given_state(state.expect("uic requires state"), rails, bal.is_some());
            let (full, _) = uic::complete_deck(b.tools(), &r, threads, &text, &given)?;
            steered_uic(
                b.tools(),
                &r,
                (threads, uic::UIC_TSTEP),
                &full,
                ("", &steer),
                &cols,
            )
        } else {
            steered_threads(b.tools(), &r, threads, &text, ("", &steer), &cols)
        }
    })?;
    let wall = clock.elapsed().as_secs_f64();
    let (start, end) = read_prints(&out, &names)?;
    let time = col(&tab, "time")?.to_vec();
    let points = time.len();
    let strobed = |ph: usize, n: usize| -> Result<Vec<f64>, String> {
        let v = col(&tab, &format!("v(bk{ph})"))?;
        Ok((0..STROBES)
            .map(|j| {
                let x = strobe_time(t, ph, first + n, j) - first as f64 * t.cycle();
                crate::energy::interp(&time, v, x)
            })
            .collect())
    };
    let strobes: Vec<Vec<Vec<f64>>> = rails
        .iter()
        .map(|r| (0..len).map(|n| strobed(r.ph, n)).collect())
        .collect::<Result<_, _>>()?;
    // the logic on the run's own time (the chain's), before the shift
    let logic = match cx.check_logic {
        true => {
            let gates = cx.gates.as_ref().unwrap_or(t);
            let range = if first == 0 { 1..len } else { 0..len };
            Some(check_logic(&tab, t, gates, &chain, &sbl::RAILS, range)?)
        }
        false => None,
    };
    // one cycle later, cycle 0 is the co-simulation's first read cycle (the
    // clocks are periodic, so the phases stay)
    if let Some(x) = tab.get_mut("time") {
        x.iter_mut().for_each(|y| *y += t.cycle());
    }
    let mut cycles = Vec::new();
    let mut bals = Vec::new();
    for (r, st) in rails.iter().zip(strobes) {
        if bal.is_some() {
            bals.push(bbd::cycles(&tab, t, r.ph, len + 1)?);
        }
        let co = bc::cosim_cycles(&tab, t, d, (r.ph, &r.split), len + 1)?;
        cycles.push(
            co.into_iter()
                .zip(st)
                .map(|(co, strobed)| PhaseCycle { co, strobed })
                .collect(),
        );
    }
    let meta = Meta {
        wall,
        peak: peak_since(before),
        points,
    };
    let seg = Segment {
        cycles,
        start,
        end,
        meta,
    };
    let mut text = encode(&seg) + &bbd::encode(&bals);
    if let Some(g) = &logic {
        text.push_str(&sbl::encode(g));
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((seg, bals, false, logic))
}
