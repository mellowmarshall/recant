//! ASAP7 `SS` / `TT` / `FF` process and temperature corner characterization,
//! corner-safe `nmos_sram` switch sizing, `0 V` FEOL MOS + BEOL MOM stack
//! drift, and `1 MHz` / `10 MHz` directional positive-drift trim (issue #491).

use std::path::Path;
use std::sync::Mutex;

use crate::bank::{Cx, Design};
use crate::bank_cosim::{Pattern, Split, mean_current};
use crate::bank_cosim_jobs::{Banked, Ctx, block_of};
use crate::bank_cosim_wire as wire;
use crate::bank_even::EVENS;
use crate::bank_even::{self as be, voltage, with_traps};
use crate::bank_phases as ph;
use crate::bank_trap_cap::{
    BEOL_MOM_F_PER_M2, CapAct, CapBank, CapCode, CapTrim, SwitchUnit, act_series_r, rail_y_cap,
    residual_detune_ppm,
};
use crate::bank_trap_cap_run::{self as tcr, CapTrapped, TrapCapCycle};
use crate::bank_trap_feol::{MosCapPoint, MosCapSpec, check_dc_op, mos_cap_deck, portable_deck};
use crate::bank_trap_rails as rl;
use crate::bank_trap_run as tr;
use crate::clocks::TICKS;
use crate::deck::Tools;
use crate::devices::{self, Device};
use crate::harmonic::Even;
use crate::{ngspice, tgate_cap};

/// Directional reading-bias trim: applies `neg_bias` (e.g. `+12 %`, #478's
/// guard against `−25 %` under-reading) only when `ppm < 0`, leaving positive
/// drift (`ppm >= 0`) un-biased, so a `+25 %` over-reading of `+286 ppm` with
/// the `500 ppm` pre-bias stops at `Code(169)`, not #486's clamped `Code(255)`.
pub fn directional_trim(ppm: f64, err: f64, neg_bias: f64, prebias_ppm: f64) -> CapTrim {
    let bias = if ppm < 0.0 { neg_bias } else { 0.0 };
    CapTrim::new(err, bias, prebias_ppm)
}

/// The 8-bit switched-`C_L` bank sized to the `2 Ω` [I] limit at `SS 125 °C`,
/// `0.70 V, 10 MHz` (`55 .. 501.25 pF`; `nfin_bypass = 4779` = `1593 × 3`-fin
/// fingers, `nfin_lsb = 39`; `14,724` fins/trap = `0.00172 mm²` across 24
/// traps [I]): the smallest sizing whose largest `Re Z_act` over the 9
/// `(SS, TT, FF) × (−40, 25, 125 °C)` corners is under `2 Ω`, reached at
/// `SS 125 °C` in `Bypass` (`1.999 Ω`, a `0.03 %` margin: `9555 Ω·fin / 4779`).
/// The contact resistance is held at its `25 °C` value [I] on every corner
/// and the array's wiring resistance is left out, so the sizing has no
/// margin for either. At `0.60 V` (the `1 MHz` pick) it stays under `2 Ω` on
/// `TT` and `FF` at `−40` and `25 °C` only: `SS` reaches `2.03–17.4 Ω` and
/// `125 °C` `17.4–39.9 Ω` (off-switch leakage at `Code(0)`).
pub const CORNER_SAFE_BANK: CapBank = CapBank {
    c_base: 55e-12,
    c_lsb: 1.75e-12,
    bits: 8,
    nfin_bypass: 4779,
    nfin_lsb: 39,
};

/// Portable store specification combining [`portable_deck`] with the converted
/// BSIM-CMG `.model` card text (`tools.models`), independent of host paths.
pub fn portable_spec(tools: &Tools, deck: &str) -> Result<String, String> {
    let models = std::fs::read_to_string(&tools.models)
        .map_err(|e| format!("{}: {e}", tools.models.display()))?;
    Ok(format!("{}\n{models}", portable_deck(deck)))
}

fn cached_corner_floats<const N: usize>(
    dir: Option<&Path>,
    kind: &str,
    tag: &str,
    spec: &str,
    valid: impl Fn(&[f64; N]) -> bool,
    compute: impl FnOnce() -> Result<[f64; N], String>,
) -> Result<[f64; N], String> {
    let cp = dir.map(|d| d.join(format!("{}.txt", wire::key(kind, tag, spec))));
    if let Some(p) = cp.as_deref()
        && let Ok(s) = std::fs::read_to_string(p)
        && let Some(v) = s
            .split_whitespace()
            .map(|w| w.parse::<f64>().ok())
            .collect::<Option<Vec<_>>>()
        && let Ok(arr) = <[f64; N]>::try_from(v)
        && arr.iter().all(|x| x.is_finite())
        && valid(&arr)
    {
        return Ok(arr);
    }
    let arr = compute()?;
    if let Some(p) = cp.as_deref() {
        if let Some(par) = p.parent() {
            std::fs::create_dir_all(par).map_err(|e| e.to_string())?;
        }
        let s = arr.map(|x| format!("{x:e}")).join(" ") + "\n";
        std::fs::write(p, s).map_err(|e| e.to_string())?;
    }
    Ok(arr)
}

/// Corner `.op` + `.ac` extraction of 1 calibrated NMOS switch fin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerSwitch {
    /// Small-signal 1-fin switch model at `V_ds = 0`, `V_s = V_b = 0`.
    pub sw: SwitchUnit,
    /// DC subthreshold off-state drain leakage at `V_ds = V_dd, V_gs = 0` (`.op`), A/fin.
    pub i_off_vdd_fin: f64,
}

/// `.op` + `.ac` deck of 1 ON fin (`V_g = V_dd, V_d = 0`), 1 OFF fin (`V_g = 0,
/// V_d = 0`), and 1 OFF fin at `V_d = V_dd` (`i_off_vdd`) of `nmos`.
pub fn corner_switch_deck(tools: &Tools, nmos: &Device, rc: f64, vdd: f64, temp: f64) -> String {
    let (f, one) = (tgate_cap::FREQ, nmos.with_nfin(1));
    let c = format!(
        "op\nlet i_off_vdd = abs(i(vleak))\nprint i_off_vdd\n\
         ac lin 1 {f} {f}\nlet g_on = -real(i(von))\nlet c_on = -imag(i(von))/(2*pi*{f})\n\
         let g_off = -real(i(voff))\nlet c_off = -imag(i(voff))/(2*pi*{f})\n\
         print g_on\nprint c_on\nprint g_off\nprint c_off\n"
    );
    let (hdr, on, off, lk, ctl) = (
        devices::header(tools, "ASAP7 corner trap-trim switch", temp, vdd),
        one.instance("on", "d_on", "vdd", "0", "0"),
        one.instance("off", "d_off", "0", "0", "0"),
        one.instance("lk", "d_lk", "0", "0", "0"),
        devices::control(tools, &c),
    );
    format!(
        "{hdr}Von o_on 0 dc 0 ac 1\nRon o_on d_on {rc:e}\n{on}\
         Voff o_off 0 dc 0 ac 1\nRoff o_off d_off {rc:e}\n{off}\
         Vleak o_lk 0 dc {vdd}\nRlk o_lk d_lk {rc:e}\n{lk}{ctl}"
    )
}

/// Measure [`CornerSwitch`] with `check_dc_op` (`0` `Transient op`) and
/// model-card-aware portable caching in `dir`.
pub fn measure_corner_switch(
    tools: &Tools,
    nmos: &Device,
    rc: f64,
    vdd: f64,
    temp: f64,
    dir: Option<&Path>,
) -> Result<CornerSwitch, String> {
    let deck = corner_switch_deck(tools, nmos, rc, vdd, temp);
    let spec = portable_spec(tools, &deck)?;
    let xs = cached_corner_floats(
        dir,
        "corner-sw",
        &nmos.model,
        &spec,
        |a| a[0] > 0.0 && a[1] > 0.0 && a[2] > 0.0 && a[3] >= 0.0 && a[4] >= 0.0,
        || {
            let out =
                ngspice::run(&tools.ngspice, &tools.lib_dir, &deck).map_err(|e| e.to_string())?;
            check_dc_op(&out)?;
            let v = ngspice::values(&out);
            let g = |k: &str| v.get(k).copied().filter(|x| x.is_finite());
            let (Some(gon), Some(con), Some(coff), Some(goff), Some(ioff)) =
                (g("g_on"), g("c_on"), g("c_off"), g("g_off"), g("i_off_vdd"))
            else {
                return Err(format!("corner switch missing values:\n{out}"));
            };
            if !(gon > 0.0 && con > 0.0 && coff > 0.0 && goff >= 0.0 && ioff >= 0.0) {
                return Err(format!("corner switch out of range:\n{out}"));
            }
            Ok([1.0 / gon, con, coff, goff, ioff])
        },
    )?;
    Ok(CornerSwitch {
        sw: SwitchUnit {
            r_on_fin: xs[0],
            c_on_fin: xs[1],
            c_off_fin: xs[2],
            g_off_fin: xs[3],
            r_contact_fin: rc,
        },
        i_off_vdd_fin: xs[4],
    })
}

/// Measure 1-fin [`MosCapPoint`] across corners with `check_dc_op` and
/// model-card-aware portable caching in `dir`.
pub fn measure_corner_mos_cap(
    tools: &Tools,
    s: MosCapSpec<'_>,
    dir: Option<&Path>,
) -> Result<MosCapPoint, String> {
    let deck = mos_cap_deck(tools, s);
    let spec = portable_spec(tools, &deck)?;
    let xs = cached_corner_floats(
        dir,
        "corner-mos",
        &s.dev.model,
        &spec,
        |a| a[..6].iter().all(|&x| x > 0.0) && a[6] >= 0.0,
        || {
            let out =
                ngspice::run(&tools.ngspice, &tools.lib_dir, &deck).map_err(|e| e.to_string())?;
            check_dc_op(&out)?;
            let v = ngspice::values(&out);
            let keys = ["c0", "c1", "c2", "r0", "r1", "r2", "i_dc"];
            let mut res = [0.0; 7];
            for (dst, k) in res.iter_mut().zip(keys) {
                *dst = v
                    .get(k)
                    .copied()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| format!("corner MOS cap missing {k}:\n{out}"))?;
            }
            if !(res[..6].iter().all(|&x| x > 0.0) && res[6] >= 0.0) {
                return Err(format!("corner MOS cap out of range:\n{out}"));
            }
            Ok(res)
        },
    )?;
    Ok(MosCapPoint {
        c_f: [xs[0], xs[1], xs[2]],
        r_esr_ohm: [xs[3], xs[4], xs[5]],
        i_leak_a: xs[6].max(0.0),
    })
}

/// Worst `(code, k, Re Z_act)` across all `257` codes (`Bypass` and `0..=max_code`)
/// and `k in [2, 4, 6]` of `d`.
pub fn max_act_series_r(bank: &CapBank, sw: &SwitchUnit, d: &Design) -> (CapCode, usize, f64) {
    let mut best = (CapCode::Bypass, EVENS[0], 0.0_f64);
    for &k in &EVENS {
        let w = d.w(k);
        for code in std::iter::once(CapCode::Bypass).chain((0..=bank.max_code()).map(CapCode::Code))
        {
            let r = act_series_r(CapAct::new(bank, sw, code), w);
            if r > best.2 {
                best = (code, k, r);
            }
        }
    }
    best
}

/// Smallest `(nfin_bypass, nfin_lsb)` (with `nfin_bypass` a 3-fin finger multiple)
/// holding `Re Z_act <= r_max` across every `(sw, d)` in `points`.
pub fn size_corner_bank(
    base: &CapBank,
    points: &[(&SwitchUnit, &Design)],
    r_max: f64,
) -> Option<CapBank> {
    if points.is_empty() || r_max <= 0.0 {
        return None;
    }
    let mut nfin_bp = None;
    for fingers in 1..=8000u32 {
        let bp = fingers * 3;
        let cand = CapBank {
            nfin_bypass: bp,
            ..*base
        };
        let ok = points.iter().all(|&(sw, d)| {
            EVENS
                .iter()
                .all(|&k| act_series_r(CapAct::new(&cand, sw, CapCode::Bypass), d.w(k)) <= r_max)
        });
        if ok {
            nfin_bp = Some(bp);
            break;
        }
    }
    let nfin_bypass = nfin_bp?;
    for nfin_lsb in 1..=240u32 {
        let cand = CapBank {
            nfin_bypass,
            nfin_lsb,
            ..*base
        };
        if points
            .iter()
            .all(|&(sw, d)| max_act_series_r(&cand, sw, d).2 <= r_max)
        {
            return Some(cand);
        }
    }
    None
}

/// Corner capacitance and resonance shift of the `0 V` FEOL MOS + BEOL MOM stack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StackCornerShift {
    /// Corner `0 V` FEOL MOS density (`F/m²`) `[I]`.
    pub feol_f_per_m2: f64,
    /// Corner stacked `0 V` FEOL MOS + BEOL MOM density (`F/m²`) `[I]`.
    pub stacked_f_per_m2: f64,
    /// Relative shift of the `0 V` FEOL MOS component vs reference, `%`.
    pub feol_delta_pct: f64,
    /// Relative shift of the `0 V` FEOL + BEOL hybrid stack vs reference, `ppm`.
    pub stack_delta_ppm: f64,
    /// Unattenuated tank-capacitor shift `−0.5 * stack_delta_ppm`, `ppm`.
    pub tank_f_shift_ppm: f64,
    /// Exact pulled `2ω` BVD series-resonance shift when `C_act` scales by
    /// `1 + stack_delta_ppm * 1e-6` at `code`, `ppm`.
    pub pulled_f2_shift_ppm: f64,
}

/// Compute [`StackCornerShift`] relative to `ref_feol_f_per_m2` (`TT 25 °C`).
pub fn stack_corner_shift(
    d: &Design,
    plant: &Design,
    bank: &CapBank,
    sw: &SwitchUnit,
    code: CapCode,
    ref_feol_f_per_m2: f64,
    corner_feol_f_per_m2: f64,
) -> StackCornerShift {
    let ref_stack = BEOL_MOM_F_PER_M2 + ref_feol_f_per_m2;
    let stacked = BEOL_MOM_F_PER_M2 + corner_feol_f_per_m2;
    let feol_delta_pct = 100.0 * (corner_feol_f_per_m2 / ref_feol_f_per_m2 - 1.0);
    let scale = stacked / ref_stack;
    let stack_delta_ppm = 1e6 * (scale - 1.0);
    let scaled_bank = CapBank {
        c_base: bank.c_base * scale,
        c_lsb: bank.c_lsb * scale,
        ..*bank
    };
    let f0 = residual_detune_ppm(d, plant, CapAct::new(bank, sw, code), 2);
    let f1 = residual_detune_ppm(d, plant, CapAct::new(&scaled_bank, sw, code), 2);
    StackCornerShift {
        feol_f_per_m2: corner_feol_f_per_m2,
        stacked_f_per_m2: stacked,
        feol_delta_pct,
        stack_delta_ppm,
        tank_f_shift_ppm: -0.5 * stack_delta_ppm,
        pulled_f2_shift_ppm: f1 - f0,
    }
}

/// Prepared single-pick / single-condition environment for switched-`C_L` sweeps.
pub struct TrappedEnv<'a> {
    /// Underlying co-simulation context.
    pub ctx: &'a Ctx,
    /// Bank design with even-harmonic traps of motional capacitance `cm`.
    pub trapped: Design,
    /// Extracted 1-fin NMOS switch unit at `ctx.cond`.
    pub sw: SwitchUnit,
    /// Capacitor + switch bank geometry.
    pub bank: &'a CapBank,
    /// Per-phase banked rail splits.
    pub rails_t: Vec<Banked>,
    /// Per-phase reduced linear R-C splits.
    pub reduced: Vec<Split>,
    /// Per-phase, per-cycle block even current phasors (`k = 2, 4, 6`), A.
    pub sources: Vec<Vec<[Cx; 3]>>,
    /// Per-phase mean harmonic currents, A.
    pub mi: Vec<Vec<Cx>>,
    /// Base `Pattern::Random` delivered energy per cycle across 8 rails, J.
    pub del0: f64,
    /// Base `Pattern::Random` kept energy per cycle across 8 rails, J.
    pub kept0: f64,
}

impl<'a> TrappedEnv<'a> {
    /// Build [`TrappedEnv`] from `ctx` (`only_random`: load only `Pattern::Random`).
    pub fn build(
        ctx: &'a Ctx,
        cosim_dir: &Path,
        cm: f64,
        sw: SwitchUnit,
        bank: &'a CapBank,
        only_random: bool,
    ) -> Result<Self, String> {
        let trapped = with_traps(&ctx.design, cm);
        let blocks = if only_random {
            ctx.blocks_for(cosim_dir, &[Pattern::Random])?
        } else {
            ctx.blocks(cosim_dir)?
        };
        let bb = block_of(&blocks, Pattern::Random);
        let (del0, kept0) = rl::block_energy(bb);
        let rails_t = ph::rails(&trapped, &blocks, Pattern::Random, ctx.stage.tau)?;
        let reduced = rails_t.iter().map(|r| tr::reduced(&r.split)).collect();
        let sources = rails_t
            .iter()
            .map(|r| {
                bb.rails[r.ph]
                    .iter()
                    .map(|c| EVENS.map(|k| c.i[k].scale(r.split.replicas as f64)))
                    .collect()
            })
            .collect();
        let mi = rails_t
            .iter()
            .map(|r| mean_current(&bb.rails[r.ph]))
            .collect();
        Ok(Self {
            ctx,
            trapped,
            sw,
            bank,
            rails_t,
            reduced,
            sources,
            mi,
            del0,
            kept0,
        })
    }

    /// Analytical PWL-scaled `[v_2, v_4, v_6]` model voltage phasors on phase `ph`, V.
    pub fn model_phasors(&self, plant: &Design, act: CapAct<'_>, ph: usize) -> ([Cx; 3], [Cx; 3]) {
        let s = &self.rails_t[ph].split;
        let raw = EVENS.map(|k| {
            voltage(
                rail_y_cap(plant, s, self.ctx.stage.tau, act, k),
                s.replicas,
                self.mi[ph][k],
            )
        });
        let scaled = [0, 1, 2].map(|q| raw[q].scale(tr::pwl_gain(EVENS[q])));
        (raw, scaled)
    }

    /// Analytical 8-rail [`Even`] vector for `(plant, act)`.
    pub fn model_evens(&self, plant: &Design, act: CapAct<'_>) -> [Even; TICKS] {
        std::array::from_fn(|p| {
            be::even_of(self.model_phasors(plant, act, p).1, self.trapped.pick.vdd)
        })
    }
}

/// Single transient switched-`C_L` sweep job specification.
#[derive(Debug, Clone, Copy)]
pub struct CapJobSpec {
    /// Index into the [`TrappedEnv`] slice.
    pub env_idx: usize,
    /// Human-readable label.
    pub tag: &'static str,
    /// Rail phase `0..8`.
    pub ph: usize,
    /// True resonator drift, ppm.
    pub ppm: f64,
    /// Trim policy.
    pub trim: CapTrim,
    /// Seed offset added to `seed_base`.
    pub seed: u64,
}

type JobGot = Result<Vec<TrapCapCycle>, String>;

/// Execute `specs` concurrently across `workers` threads against `store_dir`.
pub fn run_cap_jobs(
    envs: &[TrappedEnv<'_>],
    specs: &[CapJobSpec],
    cycles: usize,
    seed_base: u64,
    workers: usize,
    store_dir: &Path,
) -> Result<Vec<Vec<TrapCapCycle>>, String> {
    let next = Mutex::new(0usize);
    let done: Mutex<Vec<Option<JobGot>>> = Mutex::new(specs.iter().map(|_| None).collect());
    std::thread::scope(|sc| {
        for _ in 0..workers {
            let (specs, next, done) = (specs, &next, &done);
            sc.spawn(recant_meter::carry(move || {
                loop {
                    let idx = {
                        let mut n = next.lock().unwrap();
                        *n += 1;
                        *n - 1
                    };
                    let Some(&sp) = specs.get(idx) else { break };
                    let e = &envs[sp.env_idx];
                    let r = CapTrapped {
                        tools: e.ctx.bench.tools(),
                        nmos: &e.ctx.bench.setup.pair.nmos,
                        sw: &e.sw,
                        temp: e.ctx.bench.setup.temp,
                        design: &e.trapped,
                        timing: &e.ctx.timing,
                        ph: sp.ph,
                        split: &e.reduced[sp.ph],
                        source: &e.sources[sp.ph],
                        bank: e.bank,
                        trim: sp.trim,
                    };
                    let seq = tr::order(e.sources[sp.ph].len(), cycles, seed_base + sp.seed);
                    let got = tcr::run(&r, e.ctx.cond, sp.ppm, &seq, store_dir);
                    let how = if got.is_ok() { "done" } else { "FAILED" };
                    eprintln!(
                        "    {how} [{}/{}]: {} φ{} s{}",
                        idx + 1,
                        specs.len(),
                        sp.tag,
                        sp.ph,
                        sp.seed
                    );
                    done.lock().unwrap()[idx] = Some(got);
                }
            }));
        }
    });
    done.into_inner()
        .unwrap()
        .into_iter()
        .map(|r| r.unwrap())
        .collect()
}
