//! The ngspice runs of the bank co-simulation (issue #295) on the ideal
//! clocks: what every run at a pick shares ([`Ctx`]) and the block runs on
//! the target wave ([`Block`]), all through the run store
//! ([`crate::bank_cosim_wire`]) by the scheduler
//! ([`crate::bank_cosim_sched`]): each run stored as it ends, the analysis
//! run on what the store holds. The coupled runs with banked rails are in
//! [`crate::bank_cosim_coupled`].

use crate::bank::Design;
use crate::bank_cosim::{self as bc, BlockCycle, Pattern};
use crate::bank_cosim_run::{BLOCK_WAVES, design};
use crate::bank_cosim_sched as sched;
pub(crate) use crate::bank_cosim_sched::{Job, through, through_with};
use crate::bank_cosim_wire as wire;
use crate::bank_trace::Stage;
use crate::clocks::{TICKS, Timing};
use crate::deck::Tools;
use crate::lal2_chain::Wiring;
use crate::lal2_chain_jobs::wiring;
use crate::lal2_chain_run::{self as cr, Outcome};
use crate::lal2_prefix as px;
use crate::lal2_wire::Quantile;
use crate::s2lal_cache::Cache;
use crate::s2lal_checks;
use crate::s2lal_sweep::Bench;
use crate::s2lal_tran::{NGSPICE_THREADS, Run, steered_threads};
use crate::vdd_flavor::{self as vf, Cond};
use std::path::{Path, PathBuf};

/// The block on the target wave.
#[derive(Debug, Clone)]
pub struct Block {
    /// The pattern.
    pub pattern: Pattern,
    /// The chain checks.
    pub outcome: Outcome,
    /// Per cycle from cycle 1, on [`bc::PHASE`]'s rail.
    pub cycles: Vec<BlockCycle>,
    /// Per cycle from cycle 1, on every phase's rail (phase order).
    pub rails: Vec<Vec<BlockCycle>>,
}

/// The store-key text of `deck` at `cond`: the deck itself at
/// [`Cond::TYPICAL`] with a kept card (so the runs stored before #494 still
/// replay), else the deck with the temperature and the model card appended
/// (a corner, or a refit `TT` card or another BSIM-CMG binary:
/// [`crate::bank_card_key::at`]).
pub fn cond_deck(tools: &Tools, cond: Cond, deck: &str) -> Result<String, String> {
    Ok(match crate::bank_card_key::at(tools, cond)? {
        None => deck.to_string(),
        // the corner is in the card's text; the format is the stored runs' key
        Some(card) => format!("{deck}\n* temp {}\n{card}", cond.temp),
    })
}

/// Peak memory per simulated cycle of a corner-only [`crate::clocks::Shape::Trapezoid`]
/// block run at the default `ramp/40` step (`4 MiB/cycle`; calibrated from
/// MSIGaming #586 live `VmHWM` over 18 cycles: `57.82 MiB` = `3.21 MiB/cycle`
/// -> `72.0 MiB` estimate, `1.245x`).
///
/// Sampled shapes (`Shape::Harmonic`, `Shape::Even`, `Shape::Evens`) add
/// `sched::BLOCK_CYCLE - BLOCK_TRAP_CYCLE` (`6.5 MiB/cycle` at
/// [`crate::clocks::HARMONIC_SAMPLES_PER_TICK`] = 40 knots/tick; measured
/// `+102.2–108.0 MiB` over 18 cycles = `+5.68–6.00 MiB/cycle` across
/// `ramp/40..640`), matching [`sched::block_peak`] (`10.5 MiB/cycle`) at `ramp/40`.
pub const BLOCK_TRAP_CYCLE: u64 = 4 << 20;

/// Extra peak memory per simulated cycle per additional `ramp/40` step
/// multiple: a cycle is `8 ticks * 1.25 ramp = 10 ramps`, so each extra
/// `ramp/40` multiple adds `400` `tmax` steps/cycle (`2 MiB / 400 = 5.12 KiB/step`,
/// calibrated from MSIGaming #586 live `VmHWM` marginal growth of
/// `1.63–1.65 MiB/cycle` = `4.18–4.23 KiB/step` across `ramp/40..640`).
pub const BLOCK_STEP_CYCLE: u64 = 2 << 20;

/// Estimated peak memory for a block run over `cycles` simulated cycles on
/// PWL grid `shape` at `steps_per_ramp` (`None` uses the default `ramp/40`).
pub fn block_bytes(
    cycles: usize,
    shape: &crate::clocks::Shape,
    steps_per_ramp: Option<f64>,
) -> u64 {
    let trap_base = (cycles as u64).saturating_mul(BLOCK_TRAP_CYCLE);
    let knot_add = match shape.samples_per_tick() {
        None => 0,
        Some(per) => {
            let full = (sched::BLOCK_CYCLE - BLOCK_TRAP_CYCLE) as u128;
            let num = (cycles as u128) * full * (per as u128);
            num.div_ceil(crate::clocks::HARMONIC_SAMPLES_PER_TICK as u128)
                .min(u64::MAX as u128) as u64
        }
    };
    let extra = steps_per_ramp
        .filter(|s| s.is_finite())
        .map_or(0.0, |s| (s / 40.0 - 1.0).max(0.0));
    let step_add = (cycles as f64 * extra * BLOCK_STEP_CYCLE as f64).ceil() as u64;
    trap_base.saturating_add(knot_add).saturating_add(step_add)
}

/// The block job of pattern `p` at `cond`, its cells from `cx`
/// ([`Ctx::apply_cells`]: `balanced`, the data-balanced cells,
/// [`crate::lal2_chain::Chain::balanced`]; `symtree`, the shared trees).
pub(crate) fn block_job<'a>(cx: &'a Ctx, t: &'a Timing, p: Pattern) -> Result<Job<'a>, String> {
    let (b, w) = (&cx.bench, &cx.wiring);
    let mut chain = px::chain(&p.waves(cx.block_waves + cx.after_waves));
    cx.apply_cells(&mut chain);
    let body = cx.body(&chain, t);
    let key_deck = cond_deck(b.tools(), cx.cond, &body)?;
    // Match `deck_gates` / `cr::deck`: a sampled gate-drive grid puts every
    // source on the dense knots even when `t` is trapezoid.
    let grid = cx
        .gates
        .as_ref()
        .filter(|g| g.shape != crate::clocks::Shape::Trapezoid)
        .unwrap_or(t);
    let threads = cx.threads.max(1);
    Ok(Job {
        key: wire::key("block", p.name(), &key_deck),
        names: cr::unit_names(&chain),
        bytes: block_bytes(chain.waves(), &grid.shape, cx.steps_per_ramp),
        threads,
        cols: std::iter::once("time".to_string())
            .chain((0..TICKS).flat_map(|p| [format!("v(ph{p})"), format!("i(vph{p})")]))
            .collect(),
        run: Box::new(move || {
            chain.check()?;
            let pair = &b.setup.pair;
            let built = chain.build(pair, Some(w));
            let n = chain.waves();
            let v = cr::vectors(&chain, t, &built.taps);
            let r = Run {
                title: &format!("bank co-sim block, {}", p.name()),
                temp: b.setup.temp,
                vdd: t.vdd,
                tstop: n as f64 * t.cycle(),
                tmax: cx.tmax(t),
                saved: Some(&[]),
            };
            let tab = steered_threads(b.tools(), &r, threads, &body, ("", ""), &v)?.0;
            s2lal_checks::rails(&tab, t, n)?;
            Ok((cr::check(&tab, t, &chain, &built)?, tab))
        }),
    })
}

/// Set `chain`'s cells: data-balanced or shared trees, never both
/// ([`Ctx::apply_cells`]).
pub fn set_cells(chain: &mut crate::lal2_chain::Chain, balanced: bool, symtree: bool) {
    assert!(!(balanced && symtree), "balanced and symtree cells at once");
    chain.balanced = balanced;
    chain.symtree = symtree;
}

/// What every run at one pick shares.
pub struct Ctx {
    /// Corner and temperature condition of `bench`.
    pub cond: Cond,
    /// The cell bench.
    pub bench: Bench,
    /// The wires.
    pub wiring: Wiring,
    /// The timing on the bank's target wave.
    pub timing: Timing,
    /// #18's stage.
    pub stage: Stage,
    /// The bank.
    pub design: Design,
    /// The block's cells data-balanced (issue #370).
    pub balanced: bool,
    /// The gate drives (helper clamps, driven inputs, extra sources) on
    /// this wave in place of the clocks' (issue #514); `None`: the clocks'.
    pub gates: Option<Timing>,
    /// The largest step `ramp / n` in place of [`cr::tmax`] (issue #514);
    /// `None`: the code's step.
    pub steps_per_ramp: Option<f64>,
    /// Waves run after the measured cycles (issue #514's review: `1` puts
    /// the run's last cycle, whose helper clamps and inputs lack the next
    /// cycle's pulse, outside the window); `0`: the code's run.
    pub after_waves: usize,
    /// Coupled co-simulation steps per cycle in place of [`bc::STEPS`]
    /// (issue #524: `None` keeps the stored keys and `bc::STEPS`).
    pub cosim_steps: Option<usize>,
    /// The OpenMP threads of every run (issue #520: `1` on a shared host;
    /// the waveform is the same at every count, and the count is not in the
    /// deck text that the store key holds); [`NGSPICE_THREADS`] by default.
    pub threads: usize,
    /// Optional read-only fallback store checked after the writable store dir
    /// before simulating; new `.bin` files are written only to the writable
    /// store dir (issue #586).
    pub ro_store: Option<PathBuf>,
    /// The block's cells built as shared trees (issue #752,
    /// [`crate::lal2_chain::Chain::symtree`]).
    pub symtree: bool,
    /// Measured pattern waves of a block run ([`BLOCK_WAVES`] by default;
    /// issue #752 runs 256).
    pub block_waves: usize,
    /// Check the block's logic in every slow-loop segment (issue #754,
    /// [`crate::bank_slow_block_seg`]; `false` keeps the stored keys).
    pub check_logic: bool,
    /// Restart slow-loop segments with complete-OP `.ic` + `tran ... uic`
    /// (issue #803; `false` keeps the stored non-`uic` keys).
    pub uic_restart: bool,
    /// Run each slow-loop segment on Gate 3's 4-way rotated block (issue
    /// #774, [`crate::bank_cosim_rot`]); `false` keeps the stored keys.
    pub rot4: bool,
    /// A Gate 3b leg's streams and cycles on the rotated block (issue
    /// #774, [`crate::bank_cosim_rot::Leg`]); `None` keeps the keys.
    pub leg: Option<crate::bank_cosim_rot::Leg>,
}

impl Ctx {
    /// Pick `i` (0: 10 MHz, 1: 1 MHz) at [`Cond::TYPICAL`] with the tools at
    /// `tools`, the bench cached in the run store `dir`.
    pub fn new(tools: &Path, dir: &Path, i: usize) -> Result<Ctx, String> {
        Self::new_at(tools, dir, i, Cond::TYPICAL)
    }

    /// Pick `i` at process/temperature condition `cond`.
    pub fn new_at(tools: &Path, dir: &Path, i: usize, cond: Cond) -> Result<Ctx, String> {
        let pk = px::PICKS[i];
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut cache = Cache::open(Some(dir.join("bench.tsv")))?;
        let bench = vf::bench(tools, &mut cache, pk.flavor, cond)?;
        let stage = Stage::of_data()?;
        let design = design(i, &stage);
        if (design.pick.f - pk.hz).abs() > 1e-6 * pk.hz || (design.pick.vdd - pk.vdd).abs() > 1e-9 {
            return Err("the bank's pick is not the chain's".into());
        }
        Ok(Ctx {
            cond,
            bench,
            wiring: wiring(Quantile::Median)?,
            timing: bc::timing(&pk),
            stage,
            design,
            balanced: false,
            gates: None,
            steps_per_ramp: None,
            after_waves: 0,
            cosim_steps: None,
            threads: NGSPICE_THREADS,
            ro_store: None,
            symtree: false,
            block_waves: BLOCK_WAVES,
            check_logic: false,
            uic_restart: false,
            rot4: false,
            leg: None,
        })
    }

    /// The deck body of `chain` with the clocks on `t` ([`block_body`] with
    /// [`Ctx::gates`] and [`Ctx::steps_per_ramp`]).
    pub fn body(&self, chain: &crate::lal2_chain::Chain, t: &Timing) -> String {
        let (pair, w) = (&self.bench.setup.pair, Some(&self.wiring));
        block_body(
            (chain, pair, w),
            (t, self.gates.as_ref()),
            self.steps_per_ramp,
        )
    }

    /// Build `chain`'s cells as this context's block has them: data-balanced
    /// ([`Ctx::balanced`]) or shared trees ([`Ctx::symtree`], issue #754),
    /// never both.
    pub fn apply_cells(&self, chain: &mut crate::lal2_chain::Chain) {
        set_cells(chain, self.balanced, self.symtree);
    }

    /// The largest step at `t` ([`block_tmax`]).
    pub fn tmax(&self, t: &Timing) -> f64 {
        block_tmax(t, self.steps_per_ramp)
    }

    /// The same runs with the data-balanced block
    /// ([`crate::lal2_chain::Chain::balanced`]).
    pub fn balanced(self) -> Ctx {
        Ctx {
            balanced: true,
            ..self
        }
    }

    fn read_blocks(
        &self,
        dir: &Path,
        specs: Vec<(Pattern, &Timing)>,
    ) -> Result<Vec<Block>, String> {
        let jobs = specs
            .iter()
            .map(|&(p, t)| block_job(self, t, p))
            .collect::<Result<Vec<_>, _>>()?;
        specs
            .into_iter()
            .zip(through_with(dir, self.ro_store.as_deref(), jobs)?)
            .map(|((pattern, t), (outcome, tab))| {
                let rails = (0..TICKS)
                    .map(|ph| bc::block_cycles(&tab, t, ph, self.block_waves + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(Block {
                    pattern,
                    outcome,
                    cycles: rails[bc::PHASE].clone(),
                    rails,
                })
            })
            .collect()
    }

    /// Selected `patterns` on the target wave, through the run store `dir`.
    pub fn blocks_for(&self, dir: &Path, patterns: &[Pattern]) -> Result<Vec<Block>, String> {
        self.read_blocks(dir, patterns.iter().map(|&p| (p, &self.timing)).collect())
    }

    /// Every pattern on the target wave, through the run store `dir`.
    pub fn blocks(&self, dir: &Path) -> Result<Vec<Block>, String> {
        self.blocks_for(dir, &Pattern::ALL)
    }

    /// Pattern `p` measured across custom `timings` (e.g. [`crate::clocks::Shape::Evens`]),
    /// through the run store `dir`.
    pub fn blocks_at(
        &self,
        dir: &Path,
        p: Pattern,
        timings: &[Timing],
    ) -> Result<Vec<Block>, String> {
        self.read_blocks(dir, timings.iter().map(|t| (p, t)).collect())
    }
}

/// The deck body of `chain` with `pair` and `wiring`, the clocks on `t`:
/// the gate drives on `gates` when set (issue #514, [`deck_gates`]); with `steps` a comment line that holds the step, so
/// its runs never meet the runs at the code's step in the store (the key is
/// the deck).
pub fn block_body(
    (chain, pair, wiring): (
        &crate::lal2_chain::Chain,
        &crate::devices::Pair,
        Option<&Wiring>,
    ),
    (t, gates): (&Timing, Option<&Timing>),
    steps: Option<f64>,
) -> String {
    let mut s = match gates {
        None => cr::deck(chain, pair, t, wiring),
        Some(g) => deck_gates(chain, pair, (t, g), wiring),
    };
    if let Some(n) = steps {
        s += &format!("* step ramp/{n}\n");
    }
    s
}

/// [`cr::deck`] with the clocks on `t`'s wave and the gate drives (the
/// helper clamps, the driven inputs and the extra sources) on `gates`'
/// wave, every source written at the knots of the sampled wave of the two
/// (a trapezoid is exact on the harmonic knots). Here, not in
/// [`crate::lal2_chain_run`]: that file's text is in every block's store
/// key ([`wire::key`]).
pub fn deck_gates(
    chain: &crate::lal2_chain::Chain,
    pair: &crate::devices::Pair,
    (t, gates): (&Timing, &Timing),
    wiring: Option<&Wiring>,
) -> String {
    let b = chain.build(pair, wiring);
    let grid = if gates.shape == crate::clocks::Shape::Trapezoid {
        t
    } else {
        gates
    };
    let knots = grid.knots(chain.waves());
    let mut out = crate::clocks::sources(&knots, &|i, x| t.hat_at(i, x));
    for (name, f) in chain.sources(gates, chain.waves()) {
        out += &format!("V{name} {name} 0 {}\n", crate::clocks::pwl(&knots, f));
    }
    out += &format!("{}{}", b.netlist.text(), b.wires);
    for chunk in chain.nodeset(t, &b).chunks(16) {
        let v: Vec<String> = chunk.iter().map(|(n, x)| format!("v({n})={x}")).collect();
        out += &format!(".nodeset {}\n", v.join(" "));
    }
    out
}

/// The block's chain of pattern `p` (`balanced`: the data-balanced cells),
/// run `after` waves past the measured cycles (issue #514's review: `0` is
/// the code's run, whose last cycle is measured).
pub fn block_chain(p: Pattern, balanced: bool, after: usize) -> crate::lal2_chain::Chain {
    let mut chain = px::chain(&p.waves(BLOCK_WAVES + after));
    chain.balanced = balanced;
    chain
}

/// The largest step at `t`: [`cr::tmax`], or `ramp / n` with `steps`.
pub fn block_tmax(t: &Timing, steps: Option<f64>) -> f64 {
    steps.map_or(cr::tmax(t), |n| t.ramp / n)
}

/// The block run of pattern `p` in `blocks`.
pub fn block_of(blocks: &[Block], p: Pattern) -> &Block {
    blocks
        .iter()
        .find(|x| x.pattern == p)
        .expect("every pattern")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_body_takes_its_gate_drives_and_its_step_apart() {
        use crate::clocks::Shape;
        let pair = sram_pair();
        let chain = px::chain(&Pattern::Random.waves(2));
        let bank =
            Timing::new(0.6, 1e-7).with_shape(Shape::Harmonic(crate::harmonic::Bank::ideal(9)));
        let trap = bank.with_shape(Shape::Trapezoid);
        let at = |g: Option<&Timing>, n| block_body((&chain, &pair, None), (&bank, g), n);
        // no option: the stored runs' deck, word for word
        assert_eq!(at(None, None), cr::deck(&chain, &pair, &bank, None));
        // the gate drives on the clocks' own wave: the same deck
        assert_eq!(at(Some(&bank), None), at(None, None));
        // on the trapezoid: the clocks stay, the helper clamps move
        let (plain, moved) = (at(None, None), at(Some(&trap), None));
        let lines = |t: &str, p: &str| -> Vec<String> {
            t.lines()
                .filter(|l| l.starts_with(p))
                .map(String::from)
                .collect()
        };
        assert_eq!(lines(&plain, "Vph"), lines(&moved, "Vph"));
        assert!(!lines(&plain, "Vcl").is_empty());
        assert_ne!(lines(&plain, "Vcl"), lines(&moved, "Vcl"));
        // the step: a comment line, and the step itself
        assert_eq!(at(None, Some(80.0)), format!("{plain}* step ramp/80\n"));
        assert_eq!(block_tmax(&bank, None), cr::tmax(&bank));
        assert!((block_tmax(&bank, Some(80.0)) - 1e-7 / 80.0).abs() < 1e-24);
    }

    #[test]
    fn a_trapezoid_rail_samples_harmonic_gate_drives_on_their_own_knots() {
        use crate::clocks::Shape;
        let pair = sram_pair();
        let chain = px::chain(&Pattern::Random.waves(2));
        let bank =
            Timing::new(0.6, 1e-7).with_shape(Shape::Harmonic(crate::harmonic::Bank::ideal(9)));
        let trap = bank.with_shape(Shape::Trapezoid);
        let points = |t: &str, p: &str| {
            t.lines()
                .find(|l| l.starts_with(p))
                .unwrap()
                .matches(' ')
                .count()
        };
        // rails on the trapezoid, gate drives on the bank: every source on
        // the bank's knots (the trapezoid's own corners would miss the wave)
        let c = deck_gates(&chain, &pair, (&trap, &bank), None);
        let own = cr::deck(&chain, &pair, &trap, None);
        let n = bank.knots(chain.waves()).len();
        assert!(points(&c, "Vcl0 ") > n && points(&c, "Vph0 ") > n);
        assert!(points(&own, "Vph0 ") < n);
        // the rails are the trapezoid's on those knots, the clamps the bank's
        let b = cr::deck(&chain, &pair, &bank, None);
        let line = |t: &str, p: &str| t.lines().find(|l| l.starts_with(p)).unwrap().to_string();
        assert_eq!(line(&c, "Vcl0 "), line(&b, "Vcl0 "));
        assert_ne!(line(&c, "Vph0 "), line(&b, "Vph0 "));
        // both on one wave: the code's own deck, word for word
        assert_eq!(deck_gates(&chain, &pair, (&bank, &bank), None), b);
    }

    fn check_block_window_steady(waves: usize) {
        use crate::bank_steady::{pwl_at, pwl_points};
        use crate::clocks::Shape;
        let pair = sram_pair();
        let bank =
            Timing::new(0.6, 1e-7).with_shape(Shape::Harmonic(crate::harmonic::Bank::ideal(9)));
        let c = bank.cycle();
        let at = |after: usize| {
            let chain = px::chain(&Pattern::Random.waves(waves + after));
            (chain.waves(), cr::deck(&chain, &pair, &bank, None))
        };
        assert!(block_chain(Pattern::Random, true, 0).balanced);
        let ((n0, d0), (n1, d1)) = (at(0), at(1));
        // the measured cycles are 1 ..= BLOCK_WAVES (bank_cosim::block_cycles):
        // the code's run ends with them, the longer run one cycle later
        assert_eq!((n0, n1), (waves + 1, waves + 2));
        // over the window's last cycle, the helper clamps and every other
        // source are the same in both runs (to the PWL's 7-digit times):
        // `Chain::sources` builds the clamps one pulse past the run; two
        // driven inputs lack the next wave's pulse and move by 29.2 mV
        let w = (waves as f64 * c, (waves + 1) as f64 * c);
        let lines = |d: &str| -> Vec<(String, Vec<(f64, f64)>)> {
            d.lines()
                .filter_map(|l| Some((l.split(' ').next()?.to_string(), pwl_points(l)?)))
                .collect()
        };
        let (l0, l1) = (lines(&d0), lines(&d1));
        assert_eq!(l0.len(), l1.len());
        let mut moved = Vec::new();
        for ((a, p), (b, q)) in l0.iter().zip(&l1) {
            assert_eq!(a, b);
            let d = (0..=400)
                .map(|k| w.0 + (w.1 - w.0) * k as f64 / 400.0)
                .map(|t| (pwl_at(p, t) - pwl_at(q, t)).abs())
                .fold(0.0, f64::max);
            if d > 1e-4 {
                moved.push((a.clone(), (1e4 * d).round() / 1e4));
            }
        }
        assert!(!moved.is_empty());
        if waves == BLOCK_WAVES {
            assert_eq!(
                moved,
                [("Va_0h".to_string(), 0.0292), ("Vb_1h".to_string(), 0.0292)]
            );
        }
        // the data of the measured waves do not change with the longer run
        let (a, b) = (
            Pattern::Random.waves(waves),
            Pattern::Random.waves(waves + 1),
        );
        assert_eq!(a[..], b[..a.len()]);
    }

    /// Issue #754: [`Ctx::symtree`] builds shared trees; never with
    /// [`Ctx::balanced`].
    #[test]
    fn set_cells_takes_one_cell_kind() {
        let mut c = px::chain(&Pattern::Random.waves(4));
        for (b, s) in [(false, false), (true, false), (false, true)] {
            set_cells(&mut c, b, s);
            assert_eq!((c.balanced, c.symtree), (b, s));
        }
        let both = std::panic::catch_unwind(move || set_cells(&mut c, true, true));
        assert!(both.is_err());
    }

    #[test]
    fn the_block_window_ends_steady_sample() {
        check_block_window_steady(2);
    }

    #[cfg(feature = "opt-in")]
    #[test]
    #[ignore = "audit: periodic SPICE deck/bank sweep"]
    fn the_block_window_ends_steady_because_its_sources_run_one_wave_past_it() {
        check_block_window_steady(BLOCK_WAVES);
    }

    fn sram_pair() -> crate::devices::Pair {
        let d = |m: &str| crate::devices::Device {
            model: m.into(),
            l: 2.1e-8,
            nfin: 1,
        };
        crate::devices::Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        }
    }

    #[test]
    fn block_bytes_scales_with_shape_and_steps_per_ramp() {
        use crate::clocks::Shape;
        use crate::ngspice_budget::{Budget, Ledger, Peak};
        let bank = Shape::Harmonic(crate::harmonic::Bank::ideal(9));
        let trap = Shape::Trapezoid;
        let sine = Shape::FlatTopSine;
        let base_bank = sched::block_peak(18);
        let mib = 1u64 << 20;
        assert_eq!(base_bank, 189 * mib);
        assert_eq!(block_bytes(18, &bank, None), base_bank);
        assert_eq!(block_bytes(18, &bank, Some(40.0)), base_bank);
        assert_eq!(block_bytes(18, &bank, Some(20.0)), base_bank);
        assert_eq!(block_bytes(18, &bank, Some(0.0)), base_bank);
        assert_eq!(block_bytes(18, &bank, Some(-10.0)), base_bank);
        assert_eq!(block_bytes(18, &bank, Some(f64::NAN)), base_bank);
        assert_eq!(block_bytes(18, &bank, Some(f64::INFINITY)), base_bank);
        assert_eq!(block_bytes(18, &bank, Some(60.0)), 207 * mib);
        assert_eq!(block_bytes(18, &bank, Some(80.0)), 225 * mib);
        assert_eq!(block_bytes(18, &bank, Some(160.0)), 297 * mib);
        assert_eq!(block_bytes(18, &bank, Some(320.0)), 441 * mib);
        assert_eq!(block_bytes(18, &bank, Some(640.0)), 729 * mib);

        assert_eq!(block_bytes(18, &trap, None), 72 * mib);
        assert_eq!(block_bytes(18, &trap, Some(40.0)), 72 * mib);
        assert_eq!(block_bytes(18, &trap, Some(80.0)), 108 * mib);
        assert_eq!(block_bytes(18, &trap, Some(160.0)), 180 * mib);
        assert_eq!(block_bytes(18, &trap, Some(320.0)), 324 * mib);
        assert_eq!(block_bytes(18, &trap, Some(640.0)), 612 * mib);
        assert!(
            block_bytes(18, &sine, None) > 72 * mib && block_bytes(18, &sine, None) < 189 * mib
        );

        // Actual measured MSIGaming #586 VmHWM peaks (exact bytes where logged):
        // every run across ramp/40..640 (both trap and bank, 10 MHz & 1 MHz,
        // Random & Seeded(1..=3)) must pass `ngspice_budget::Budget::check`
        // (`measured <= estimate <= 2 * measured`).
        let measured: [(&str, usize, &Shape, Option<f64>, u64); 16] = [
            ("17c-bank-40-max", 17, &bank, None, 161_376 * 1024),
            ("10m-trap-40", 18, &trap, None, 60_628_992),
            ("10m-bank-40", 18, &bank, None, 172_986_368),
            ("10m-trap-80", 18, &trap, Some(80.0), 91_156_480),
            ("10m-bank-80", 18, &bank, Some(80.0), 204_427_264),
            ("10m-trap-160", 18, &trap, Some(160.0), 153_653_248),
            ("10m-bank-160", 18, &bank, Some(160.0), 262_737_920),
            (
                "320-trap-seed-min",
                18,
                &trap,
                Some(320.0),
                256 * mib + 7 * mib / 10,
            ),
            ("320-trap-rand-10m", 18, &trap, Some(320.0), 279_396_352),
            ("320-trap-rand-1m", 18, &trap, Some(320.0), 279_576_576),
            (
                "320-bank-seed-min",
                18,
                &bank,
                Some(320.0),
                330 * mib + 2 * mib / 10,
            ),
            ("320-bank-rand-1m", 18, &bank, Some(320.0), 387_014_656),
            ("10m-trap-640", 18, &trap, Some(640.0), 527_958_016),
            ("10m-bank-640", 18, &bank, Some(640.0), 635_412_480),
            ("1m-trap-640", 18, &trap, Some(640.0), 526_708_736),
            ("1m-bank-640", 18, &bank, Some(640.0), 633_888_768),
        ];
        let budget = Budget::new(|| 8, || None);
        let ledger = Ledger::default();
        for (key, cycles, shape, steps, peak) in measured {
            let estimate = block_bytes(cycles, shape, steps);
            ledger.add(key);
            budget.record(Peak {
                key: key.to_string(),
                measured: peak,
                estimate,
            });
        }
        let (peaks, bad) = budget.check(&ledger);
        assert_eq!(peaks.len(), measured.len());
        assert!(bad.is_empty(), "budget check failed: {bad:?}");
    }
}
