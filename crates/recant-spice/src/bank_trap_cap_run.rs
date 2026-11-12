//! Segmented ASAP7 SPICE trap-deck runner with the physical switched series
//! capacitance (`C_L`) actuator and calibrated BSIM-CMG OSDI NMOS switches
//! (issue #478; model: [`crate::bank_trap_cap`], ideal-`L_m` deck:
//! [`crate::bank_trap_run`]).
//!
//! Segments run single-threaded (`set num_threads=1`) with trapezoidal
//! integration at `option abstol=1e-12` (`< 1e-19 J/cycle` error across the
//! 33,750 BSIM-CMG OSDI switch fins on `vdd`, falling back to `method=gear`
//! only on `Timestep too small` or a [`SEG_WALL`] trapezoidal chatter stall).
//!
//! Each of the rail's 3 even-harmonic BVD traps (`k = 2, 4, 6`) sits between
//! `bk<ph>` and its own actuator node `tp<ph>_<i>` behind a `0 V` current
//! meter `Vtp<ph>_<i>`, loaded to ground by `C_base`, the bypass BSIM-CMG
//! NMOS (`Nbp`, `nfin_bypass` fins), the engaged binary capacitor array (`Con`
//! in series with BSIM-CMG `Non`), and the off capacitor array (`Coff` in
//! series with BSIM-CMG `Noff`). Over each cycle the analysis records the rail
//! harmonics `0..=ORDER`, each trap's motional loss `∫ R_m (g v(tx))² dt`, and
//! each actuator's instantaneous power integral `∫ v(tp) i(Vtp) dt` (whose
//! steady-window mean is the exact BSIM-CMG + contact switch loss per cycle).

use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use crate::bank::{Cx, Design, ORDER, Resonator};
use crate::bank_cosim::{self as bc, Split, theta};
use crate::bank_cosim_deck::{self as deck, GYRATOR, Rail};
use crate::bank_cosim_wire as wire;
use crate::bank_even::trap_y;
use crate::bank_trap_cap::{
    CapAct, CapBank, CapCode, CapTrim, SwitchUnit, act_y, drifted_plant, locked_cap, pick_code,
    switch_y,
};
use crate::bank_trap_run::{PWL, SEGMENT, STEPS, TrapCycle, motional_loss};
use crate::clocks::Timing;
use crate::deck::Tools;
use crate::devices::Device;
use crate::energy;
use crate::s2lal_tran::{Run, col, steered_threads};
use crate::vdd_flavor::Cond;

/// Format version of stored switched-`C_L` segments.
pub const EXTRACT_CAP: u32 = 1;

/// Estimated peak memory per cycle of a single-rail `num_threads=1` switched-`C_L`
/// segment, bytes (`192 MiB` per 16-cycle segment vs `~70 MiB` measured `VmHWM`).
pub const CAP_SEGMENT_CYCLE: u64 = 12 << 20;

/// Wall-time limit of one trapezoidal segment before `method=gear` fallback
/// ([`crate::ngspice::with_wall_limit`]): segments normally take 1.5–4 s,
/// while rare `V_DS ≈ 0` trapezoidal LTE chatter stalls above `delmin`.
pub const SEG_WALL: Duration = Duration::from_secs(30);

/// Whether a trapezoidal segment failed or stalled and should retry on Gear.
pub fn stalled(err: &str) -> bool {
    err.contains("Timestep too small") || err.contains(crate::ngspice::TIMED_OUT)
}

/// Shared parameters of a switched-`C_L` trap-deck run.
pub struct CapTrapped<'a> {
    /// SPICE tools (calibrated ASAP7 model card and OSDI).
    pub tools: &'a Tools,
    /// Calibrated 1-fin NMOS device of the pick's flavor.
    pub nmos: &'a Device,
    /// Measured small-signal parameters of 1 fin of `nmos`.
    pub sw: &'a SwitchUnit,
    /// Temperature, °C.
    pub temp: f64,
    /// Trapped bank design at `0 ppm`.
    pub design: &'a Design,
    /// Clock timing.
    pub timing: &'a Timing,
    /// Rail phase `0..8`.
    pub ph: usize,
    /// Reduced rail load ([`crate::bank_trap_run::reduced`]).
    pub split: &'a Split,
    /// Per block cycle, the copies' even current phasors (`k = 2, 4, 6`), A.
    pub source: &'a [[Cx; 3]],
    /// Capacitor + switch bank geometry.
    pub bank: &'a CapBank,
    /// Temperature-reading trim policy.
    pub trim: CapTrim,
}

/// One simulated cycle of [`run`]: node harmonics, trap motional losses, and
/// actuator switch energy integrals, J.
#[derive(Debug, Clone, PartialEq)]
pub struct TrapCapCycle {
    /// Rail harmonics `0 ..= ORDER`, V.
    pub v: Vec<Cx>,
    /// Per even trap, motional `R_m` loss, J.
    pub loss: Vec<f64>,
    /// Per even trap, `∫ v(tp) i(Vtp) dt` into the actuator over the cycle, J.
    pub sw_loss: Vec<f64>,
}

impl TrapCapCycle {
    /// View as a [`TrapCycle`] (for [`crate::bank_trap_rails::steady`]).
    pub fn as_trap_cycle(&self) -> TrapCycle {
        TrapCycle {
            v: self.v.clone(),
            loss: self.loss.clone(),
        }
    }
}

impl CapTrapped<'_> {
    /// Drifted (and optionally pre-biased) plant at `ppm`.
    pub fn plant(&self, ppm: f64) -> Design {
        drifted_plant(self.design, ppm, self.trim.prebias_ppm)
    }

    /// Chosen digital [`CapCode`] at `ppm`.
    pub fn code(&self, ppm: f64) -> CapCode {
        pick_code(self.design, self.bank, self.sw, ppm, self.trim)
    }

    /// Configured [`CapAct`] at `ppm`.
    pub fn act(&self, ppm: f64) -> CapAct<'_> {
        CapAct::new(self.bank, self.sw, self.code(ppm))
    }
}

/// Design keeping only the odd-harmonic resonators of `plant`.
fn odd_only(plant: &Design) -> Design {
    let mut o = plant.clone();
    o.res.retain(|r| r.k % 2 == 1);
    o
}

/// Even traps of `plant` in order (`k = 2, 4, 6`).
fn even_traps(plant: &Design) -> Vec<Resonator> {
    plant.res.iter().filter(|r| r.k % 2 == 0).copied().collect()
}

/// Active `(c_on_cnt, c_off_cnt, bp_on)` counts of `code` on `bank`.
fn branch_counts(bank: &CapBank, code: CapCode) -> (u32, u32, bool) {
    let max_c = bank.max_code();
    match code {
        CapCode::Bypass => (0, max_c, true),
        CapCode::Code(c) => {
            let on = c.min(max_c);
            (on, max_c - on, false)
        }
    }
}

/// PWL even current source over cycles `seq` of `r.source`.
fn even_pwl(r: &CapTrapped, seq: &[usize]) -> String {
    let tc = r.timing.cycle();
    let at = |c: usize, x: f64| -> f64 {
        let th = theta(r.timing, r.ph, x);
        crate::bank_even::EVENS
            .iter()
            .zip(&r.source[c])
            .map(|(&k, z)| (*z * Cx::polar(1.0, k as f64 * th)).re)
            .sum()
    };
    let mut pts = Vec::with_capacity(seq.len() * PWL + 1);
    for (n, &c) in seq.iter().enumerate() {
        for q in 0..PWL {
            let x = (n as f64 + q as f64 / PWL as f64) * tc;
            pts.push((x, at(c, x)));
        }
    }
    let end = seq.len() as f64 * tc;
    pts.push((end, seq.last().map_or(0.0, |&c| at(c, end))));
    let mut out = format!("Iev{p} bk{p} 0 PWL(", p = r.ph);
    for ch in pts.chunks(6) {
        let v: Vec<String> = ch.iter().map(|(x, y)| format!("{x:e} {y:e}")).collect();
        let _ = write!(out, "\n+ {}", v.join(" "));
    }
    out.push_str(")\n");
    out
}

/// State node names saved across 16-cycle segment boundaries.
pub fn states(r: &CapTrapped, code: CapCode) -> Vec<String> {
    let (p, odd) = (r.ph, odd_only(r.design));
    let (c_on, c_off, _) = branch_counts(r.bank, code);
    let mut v = vec![format!("bk{p}")];
    for m in 0..odd.res.len() {
        v.extend([format!("x{p}_{m}"), format!("b{p}_{m}")]);
    }
    let n_traps = r.design.res.iter().filter(|x| x.k % 2 == 0).count();
    for i in 0..n_traps {
        v.extend([
            format!("tx{p}_{i}"),
            format!("tbm{p}_{i}"),
            format!("tp{p}_{i}"),
            format!("dbp{p}_{i}"),
        ]);
        for (tag, cnt) in [("on", c_on), ("off", c_off)] {
            if cnt > 0 {
                v.extend([format!("{tag}{p}_{i}"), format!("d{tag}{p}_{i}")]);
            }
        }
    }
    v.push(format!("l{p}"));
    v
}

/// Odd-harmonic start `.ic` values of trap `i` + actuator (traps empty at even harmonics).
fn trap_odd_ic(r: &CapTrapped, t: &Resonator, code: CapCode, i: usize) -> Vec<(String, f64)> {
    let (p, d, act) = (r.ph, r.design, CapAct::new(r.bank, r.sw, code));
    let (th0, dc) = (theta(r.timing, p, 0.0), 0.5 * d.pick.vdd);
    let (c_on, c_off, _) = branch_counts(r.bank, code);
    let wave = |f: &dyn Fn(usize) -> Cx| -> f64 {
        d.bank
            .harmonics()
            .map(|k| (f(k) * Cx::polar(1.0, k as f64 * th0)).re)
            .sum()
    };
    let v_tp = |k: usize| -> Cx {
        let (yb, ya) = (trap_y(t, d.w(k)), act_y(act, d.w(k)));
        d.target(k) * yb / (yb + ya)
    };
    let i_m = |k: usize| -> Cx { (d.target(k) - v_tp(k)) / t.z(d.w(k)) };
    let v_tbm = |k: usize| -> Cx { v_tp(k) + i_m(k) / Cx::new(0.0, d.w(k) * t.cm) };
    let mut ic = vec![
        (format!("tx{p}_{i}"), wave(&i_m) / GYRATOR),
        (format!("tbm{p}_{i}"), dc + wave(&v_tbm)),
        (format!("tp{p}_{i}"), wave(&v_tp)),
        (format!("dbp{p}_{i}"), 0.0),
    ];
    for (tag, cnt, on) in [("on", c_on, true), ("off", c_off, false)] {
        if cnt > 0 {
            let v_br = |k: usize| -> Cx {
                let yc = Cx::new(0.0, d.w(k) * cnt as f64 * r.bank.c_lsb);
                v_tp(k) * yc / (yc + switch_y(r.sw, cnt * r.bank.nfin_lsb, on, d.w(k)))
            };
            ic.extend([
                (format!("{tag}{p}_{i}"), wave(&v_br)),
                (format!("d{tag}{p}_{i}"), 0.0),
            ]);
        }
    }
    ic
}

/// SPICE deck of one segment (`seq` cycles) at `ppm` from `state` (`None`: odd steady state, traps empty at even harmonics).
pub fn segment_deck(
    r: &CapTrapped,
    ppm: f64,
    seq: &[usize],
    state: Option<&[(String, f64)]>,
) -> String {
    let (p, plant, code, act) = (r.ph, r.plant(ppm), r.code(ppm), r.act(ppm));
    let (odd, traps) = (odd_only(&plant), even_traps(&plant));
    let j = locked_cap(r.design, &plant, r.split, act, &[Cx::default(); ORDER + 1]);
    let rail = Rail {
        ph: p,
        split: r.split,
        drive: deck::sines(&odd, r.timing, p, &j) + &even_pwl(r, seq),
        even: None,
    };
    let body = format!("Vph{p} ph{p} 0 0\n");
    let base = deck::deck(&body, &odd, r.timing, &[rail]).expect("its own source");
    let (c_on, c_off, bp_on) = branch_counts(r.bank, code);
    let (mut sub, mut start_ic) = (String::new(), Vec::new());
    for (i, t) in traps.iter().enumerate() {
        let (g, lm_g2) = (GYRATOR, t.lm * GYRATOR * GYRATOR);
        let (c0, rm, cm, c_base) = (t.c0, t.rm, t.cm, r.bank.c_base);
        let r_bp = r.sw.r_contact_fin / r.bank.nfin_bypass as f64;
        let _ = writeln!(
            sub,
            "CT0{p}_{i} bk{p} tb{p}_{i} {c0:e}\nRT{p}_{i} bk{p} ta{p}_{i} {rm:e}\n\
             GLT{p}_{i} ta{p}_{i} tbm{p}_{i} tx{p}_{i} 0 {g:e}\nGXT{p}_{i} 0 tx{p}_{i} ta{p}_{i} tbm{p}_{i} {g:e}\n\
             CXT{p}_{i} tx{p}_{i} 0 {lm_g2:e}\nCMT{p}_{i} tbm{p}_{i} tb{p}_{i} {cm:e}\n\
             Vtp{p}_{i} tb{p}_{i} tp{p}_{i} 0\nCB{p}_{i} tp{p}_{i} 0 {c_base:e}\nRbp{p}_{i} tp{p}_{i} dbp{p}_{i} {r_bp:e}"
        );
        sub.push_str(&r.nmos.with_nfin(r.bank.nfin_bypass).instance(
            &format!("bp{p}_{i}"),
            &format!("dbp{p}_{i}"),
            if bp_on { "vdd" } else { "0" },
            "0",
            "0",
        ));
        for (cap_nm, tag, cnt, gate) in [("Con", "on", c_on, "vdd"), ("Coff", "off", c_off, "0")] {
            if cnt > 0 {
                let (nf, cap) = (cnt * r.bank.nfin_lsb, cnt as f64 * r.bank.c_lsb);
                let rc = r.sw.r_contact_fin / nf as f64;
                let _ = writeln!(
                    sub,
                    "{cap_nm}{p}_{i} tp{p}_{i} {tag}{p}_{i} {cap:e}\nR{tag}{p}_{i} {tag}{p}_{i} d{tag}{p}_{i} {rc:e}"
                );
                sub.push_str(&r.nmos.with_nfin(nf).instance(
                    &format!("{tag}{p}_{i}"),
                    &format!("d{tag}{p}_{i}"),
                    gate,
                    "0",
                    "0",
                ));
            }
        }
        start_ic.extend(trap_odd_ic(r, t, code, i));
    }
    let mut out = String::new();
    for l in base.lines() {
        if state.is_some() && l.starts_with(".ic ") {
            continue;
        }
        let _ = writeln!(out, "{l}");
    }
    out.push_str(&sub);
    let ic_list = state.unwrap_or(&start_ic);
    for ch in ic_list.chunks(8) {
        let v: Vec<String> = ch.iter().map(|(n, x)| format!("v({n})={x:e}")).collect();
        let _ = writeln!(out, ".ic {}", v.join(" "));
    }
    out
}

/// Store key of a switched-`C_L` segment.
pub fn key(text: &str, ppm: f64, temp: f64) -> String {
    let full = format!("{text}* steps {STEPS} temp {temp} extract_cap {EXTRACT_CAP}\n");
    wire::key("trapcap", &format!("{ppm}"), &full)
}

/// Model-card-aware store key of a switched-`C_L` segment across PDK corners.
pub fn key_with_models(text: &str, models: &str, ppm: f64, temp: f64) -> String {
    let full = format!("{text}* steps {STEPS} temp {temp} extract_cap {EXTRACT_CAP}\n{models}");
    wire::key("trapcap-m", &format!("{ppm}"), &full)
}

/// The store key of a segment of deck `text`: [`key`] with no card (`TT
/// 25 °C`, [`corner_card`]), else [`key_with_models`] with the corner's card.
pub fn segment_key(text: &str, card: Option<&str>, ppm: f64, temp: f64) -> String {
    match card {
        Some(m) => key_with_models(text, m, ppm, temp),
        None => key(text, ppm, temp),
    }
}

/// Stored segment cycles and end-of-segment node states.
pub type Segment = (Vec<TrapCapCycle>, Vec<(String, f64)>);

/// Parse stored segment cycles and end-of-segment node states.
pub fn parse_segment(s: &str, names: &[String], traps: usize) -> Option<Segment> {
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
            "c" if x.len() == h + 2 * traps => cycles.push(TrapCapCycle {
                v: x[..h].chunks(2).map(|c| Cx::new(c[0], c[1])).collect(),
                loss: x[h..h + traps].to_vec(),
                sw_loss: x[h + traps..].to_vec(),
            }),
            "s" if x.len() == names.len() => end = Some(names.iter().cloned().zip(x).collect()),
            _ => return None,
        }
    }
    Some((cycles, end?))
}

fn segment(
    r: &CapTrapped,
    models: Option<&str>,
    ppm: f64,
    seq: &[usize],
    state: Option<&[(String, f64)]>,
    dir: &Path,
) -> Result<Segment, String> {
    let code = r.code(ppm);
    let text = segment_deck(r, ppm, seq, state);
    let path = dir.join(format!("{}.txt", segment_key(&text, models, ppm, r.temp)));
    let names = states(r, code);
    let traps = even_traps(&r.plant(ppm));
    if let Some(hit) = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| parse_segment(&s, &names, traps.len()))
        .filter(|h| h.0.len() == seq.len())
    {
        return Ok(hit);
    }
    let t = r.timing;
    let p = r.ph;
    let node = format!("v(bk{p})");
    let mut want = vec![node.clone()];
    want.extend(names.iter().map(|n| format!("v({n})")));
    want.extend((0..traps.len()).map(|i| format!("i(vtp{p}_{i})")));
    let run = Run {
        title: &format!("trap cap run, {ppm} ppm, {code:?}"),
        temp: r.temp,
        vdd: t.vdd,
        tstop: seq.len() as f64 * t.cycle(),
        tmax: t.cycle() / STEPS as f64,
        saved: Some(&[]),
    };
    let tab = crate::ngspice::sized(seq.len() as u64 * CAP_SEGMENT_CYCLE, || {
        crate::ngspice::with_wall_limit(SEG_WALL, || {
            steered_threads(
                r.tools,
                &run,
                1,
                &text,
                ("option abstol=1e-12\n", ""),
                &want,
            )
        })
        .or_else(|e| {
            if stalled(&e) {
                crate::ngspice::with_wall_limit(SEG_WALL * 2, || {
                    steered_threads(
                        r.tools,
                        &run,
                        1,
                        &text,
                        ("option method=gear abstol=1e-12\n", ""),
                        &want,
                    )
                })
            } else {
                Err(e)
            }
        })
    })?
    .0;
    let time = col(&tab, "time")?;
    let v = col(&tab, &node)?;
    let txs: Vec<&[f64]> = (0..traps.len())
        .map(|i| col(&tab, &format!("v(tx{p}_{i})")))
        .collect::<Result<_, _>>()?;
    let tps: Vec<&[f64]> = (0..traps.len())
        .map(|i| col(&tab, &format!("v(tp{p}_{i})")))
        .collect::<Result<_, _>>()?;
    let itps: Vec<&[f64]> = (0..traps.len())
        .map(|i| col(&tab, &format!("i(vtp{p}_{i})")))
        .collect::<Result<_, _>>()?;
    let mut cycles = Vec::new();
    for n in 0..seq.len() {
        let (a, b) = (n as f64 * t.cycle(), (n + 1) as f64 * t.cycle());
        let h = bc::harmonics(&bc::span(time, &[v], a, b), t, p, ORDER);
        let loss = traps
            .iter()
            .zip(&txs)
            .map(|(tr, tx)| motional_loss(tr.rm, &bc::span(time, &[tx], a, b)))
            .collect();
        let sw_loss = tps
            .iter()
            .zip(&itps)
            .map(|(vp, ip)| energy::integrate(time, vp, ip, 1.0, a, b).net())
            .collect();
        cycles.push(TrapCapCycle {
            v: h,
            loss,
            sw_loss,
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
        let nums: Vec<String> =
            y.v.iter()
                .flat_map(|x| [x.re, x.im])
                .chain(y.loss.iter().copied())
                .chain(y.sw_loss.iter().copied())
                .map(|x| format!("{x:e}"))
                .collect();
        let _ = writeln!(out, "c {}", nums.join(" "));
    }
    let st: Vec<String> = end.iter().map(|x| format!("{:e}", x.1)).collect();
    let _ = writeln!(out, "s {}", st.join(" "));
    std::fs::write(&path, out).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((cycles, end))
}

/// The model card a segment key holds at `cond`: none at [`Cond::TYPICAL`]
/// (the key of the runs stored before #491, whose card is the `TT` card),
/// else the converted card at `models`, so a corner run never replays
/// another corner's run at the same temperature and code.
pub fn corner_card(models: &Path, cond: Cond) -> Result<Option<String>, String> {
    if cond == Cond::TYPICAL {
        return Ok(None);
    }
    std::fs::read_to_string(models)
        .map(Some)
        .map_err(|e| format!("{}: {e}", models.display()))
}

/// Run `seq` cycles of `r` at `ppm` (traps empty at cycle 0) on corner
/// `cond`, cached in `dir`. `cond.temp` must be `r.temp`; off `TT 25 °C`
/// every segment key holds the corner's model card ([`corner_card`]).
pub fn run(
    r: &CapTrapped,
    cond: Cond,
    ppm: f64,
    seq: &[usize],
    dir: &Path,
) -> Result<Vec<TrapCapCycle>, String> {
    if cond.temp != r.temp {
        return Err(format!("corner {cond:?} at {} °C", r.temp));
    }
    let card = corner_card(&r.tools.models, cond)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut state: Option<Vec<(String, f64)>> = None;
    let mut all = Vec::with_capacity(seq.len());
    for s in seq.chunks(SEGMENT) {
        let (got, end) = segment(r, card.as_deref(), ppm, s, state.as_deref(), dir)?;
        all.extend(got);
        state = Some(end);
    }
    Ok(all)
}
