//! `recant profile --core` (#1999): the cycle-accurate Recant-Core ledger
//! of one run of a program. The program is prepared and profiled as
//! `recant profile` does it ([`crate::profile::watched_input`]); its
//! compiled PISA-T program then runs from the same start store and input
//! on the core model at the set's clock pick, in lockstep with the
//! emulator there and back and traced forward to its `HALT`
//! ([`crate::core_lockstep::summarized`], App 2's path with the tank
//! summarized as the core runs).
//!
//! **Memory.** No figure keeps a row per cycle (#2137): the tank summary
//! is made in two passes over the forward run
//! (`recant_core_model::tank_stream`), and the lockstep check compares
//! each instruction as it retires, so the run's memory does not grow with
//! its length. `--steps` (default 1M instructions a leg) bounds its time.
//!
//! **Prices.** `recant_core_model::energy::Prices::at` the pick and corner
//! of the stage-2 set that `--params` gives (default the 10 MHz set), read
//! from its name (`recant_energy::calibrate::set_pick`, #2061): a clock
//! pick, and a corner the datapath runs hold at that pick. A set that is
//! not the one the measured tables compose there is refused.
//!
//! **Ledger.** `Ledger::of` the traced run, clocked, at each η of the set,
//! with all N contexts held and with released idle contexts stopped
//! (#301). Its parts:
//! - by stage, adding up to the restated core (#410): ID (its logic, the
//!   PC add and the control), the register file's ports (ID's operand
//!   reads and WB's uncomputes), EX (the datapath passes) and the held
//!   bits (the N contexts and the stage latches);
//! - by class, adding up to EX: the passes of each instruction class and
//!   the idle passes, the clocked datapath's cycles with no data operation
//!   (bubbles, and control instructions, which pass EX with no operation);
//! - apart, in neither figure: IF's IMEM reads, MEM's data-bank accesses
//!   and ROM reads at the set's memory class, the data banks' held words
//!   and the erased bits;
//! - beside the restated core on TT 25 °C picks only: the #419 SPICE-measured
//!   front end (`recant_core_model::front_measured::{FrontPrices, MeasuredLedger}`,
//!   `lal2_front.tsv`), omitted (`null` in JSON) on non-TT corner sets because
//!   `lal2_front.tsv` covers TT 25 °C only.
//!
//! **Erased words** are the `BURN`s the traced run retired on a register
//! that held a word other than 0 just before it retired. A `BURN` of a 0
//! word (the backend's second `BURN` of each `burn`, on a zero temporary)
//! erases nothing; its cycles stay in the ledger. So the count is the
//! R-MIR `burn` steps of `recant profile --energy` whenever each burned
//! variable holds a word other than 0. The figure is word-granular: 32
//! bits a word, an upper bound when a word holds fewer live bits. Each
//! word is priced at the set's `burn` class: K × E_CMOS on the cmos base,
//! K × one datapath pass on the rev base.
//!
//! **Exit.** A PISA-T run that does not finish has no ledger. Otherwise the
//! ledger prints, with both runs' outcomes, and the exit is the profile's:
//! an R-MIR run that stopped (say on `--fuel` or `--budget`) gives its 3
//! and a note on standard error. [`crate::profile_core_json`] states the
//! `--json` schema.

use crate::args::RunOpts;
use crate::core_lockstep::{self, Counted};
use crate::exit::Exit;
use crate::named_store::Set;
use crate::profile::{Level, Profile, watched_input};
use crate::profile_input::input_src;
use crate::stages::{self, fail};
use recant_core_model::energy::{Gating, Hold, Ledger, Prices, Tables};
use recant_core_model::front_measured::{FrontPrices, MeasuredLedger, MeasuredLines};
use recant_core_model::tank_stream::TankSummary;
use recant_core_model::timing::Timing;
use recant_core_model::uop::Class as Unit;
use recant_emu::machine::Dir;
use recant_energy::calibrate::{self, PICKS, Pair, TYPICAL};
use recant_energy::{Base, Cost, DEFAULT, DEFAULT_PATH, WORD_BITS};
use recant_syntax::manifest::Manifest;

pub(crate) const HOLDS: [(&str, &str, Hold); 2] = [
    ("all", "all contexts held", Hold::All),
    ("stopped", "idle contexts stopped (#301)", Hold::Stopped),
];

pub(crate) const UNITS: [(Unit, &str); 6] = [
    (Unit::Add, "add"),
    (Unit::Logic, "logic"),
    (Unit::Shift, "shift"),
    (Unit::Mul, "mul"),
    (Unit::Move, "move"),
    (Unit::Control, "control"),
];

pub(crate) struct CoreSet {
    pub(crate) prices: Prices,
    pub(crate) front: Option<FrontPrices>,
    pub(crate) file: String,
    pub(crate) burn: Cost,
}

pub(crate) struct CoreLedger {
    pub(crate) profile: Profile,
    pub(crate) set: CoreSet,
    pub(crate) timing: Timing,
    pub(crate) run: Counted,
    pub(crate) tank: TankSummary,
}

pub(crate) struct Row {
    pub(crate) hold: &'static str,
    pub(crate) text: &'static str,
    pub(crate) eta: f64,
    pub(crate) ledger: Ledger,
    pub(crate) measured: Option<MeasuredLedger>,
}

fn add(a: Pair, b: Pair) -> Pair {
    (a.0 + b.0, a.1 + b.1)
}

fn scale(x: Pair, n: f64) -> Pair {
    (x.0 * n, x.1 * n)
}

pub(crate) fn prices(params: Option<&str>) -> Result<CoreSet, Exit> {
    let (text, file) = match params {
        Some(f) => (stages::read(f)?, f.to_owned()),
        None => (DEFAULT.to_owned(), DEFAULT_PATH.to_owned()),
    };
    let usage = |m: String| fail(Exit::Usage, format!("{file}: {m}"));
    let set = recant_energy::parse(&text).map_err(&usage)?;
    let name = set.calibration.name.as_str();
    let Some((hz, pick, (c, t))) = calibrate::set_pick(name) else {
        let picks: Vec<&str> = PICKS.iter().map(|(_, n, _)| *n).collect();
        return Err(usage(format!(
            "`{name}` is not a stage-2 set of a clock pick ({}): the core is priced from the measured tables at a pick",
            picks.join(", ")
        )));
    };
    let internal = |e: String| fail(Exit::Internal, e);
    let tables = Tables::committed().map_err(internal)?;
    let held = calibrate::corners(&tables.datapath, hz).map_err(internal)?;
    if !held.contains(&(c.clone(), t.clone())) {
        let held: Vec<String> = held.iter().map(|(c, t)| format!("{c} {t} °C")).collect();
        return Err(usage(format!(
            "`{name}`: the measured tables hold no {c} {t} °C run at the {pick} pick ({}): the core is priced from the measured tables at a pick and corner",
            held.join(", ")
        )));
    }
    let prices = Prices::at(&tables, hz, (&c, &t), name).map_err(internal)?;
    if prices.params != set {
        return Err(usage(format!(
            "not the {name} set the measured tables compose (crates/recant-energy/src/calibrate.rs)"
        )));
    }
    let front = if (c.as_str(), t.as_str()) == TYPICAL {
        Some(FrontPrices::at(&tables, &prices).map_err(internal)?)
    } else {
        None
    };
    let burn = set.costs.into_iter().find(|c| c.class == "burn");
    let burn = burn.ok_or_else(|| internal(format!("{pick}: no burn class")))?;
    Ok(CoreSet {
        prices,
        front,
        file,
        burn,
    })
}

impl CoreLedger {
    pub(crate) fn rows(&self) -> Result<Vec<Row>, String> {
        let p = &self.set.prices;
        let mut out = Vec::with_capacity(HOLDS.len() * p.etas().len());
        for &(hold, text, h) in &HOLDS {
            for &eta in p.etas() {
                let (ledger, measured) = match &self.set.front {
                    Some(fp) => {
                        let m = MeasuredLedger::of(
                            &self.run.events,
                            &self.run.bits,
                            (p, fp),
                            eta,
                            Gating::Clocked,
                            h,
                        )?;
                        (m.base, Some(m))
                    }
                    None => (
                        Ledger::of(&self.run.events, &self.run.bits, p, eta, Gating::Clocked, h),
                        None,
                    ),
                };
                out.push(Row {
                    hold,
                    text,
                    eta,
                    ledger,
                    measured,
                });
            }
        }
        Ok(out)
    }

    pub(crate) fn erased_bits(&self) -> u64 {
        self.run.erased * WORD_BITS
    }

    pub(crate) fn erased(&self, eta: f64) -> Pair {
        let p = &self.set.prices;
        let each = match self.set.burn.base {
            Base::Cmos => p.cmos,
            Base::Rev => p.pass_at(eta),
        };
        let k = &self.set.burn.k;
        scale((k.lo * each.0, k.hi * each.1), self.run.erased as f64)
    }

    pub(crate) fn passes(&self) -> Vec<(&'static str, u64)> {
        let e = &self.run.events;
        let idle = (e.cycles * self.run.bits.lanes()).saturating_sub(e.data_passes());
        let units = UNITS.iter().map(|&(u, name)| (name, e.passes[u.index()]));
        units.chain([("idle", idle)]).collect()
    }

    pub(crate) fn by_class(&self, eta: f64) -> Vec<(&'static str, Pair)> {
        let pass = self.set.prices.pass_at(eta);
        let priced = |name: &str, n: u64| match name {
            "control" => (0.0, 0.0),
            _ => scale(pass, n as f64),
        };
        let passes = self.passes().into_iter();
        passes.map(|(name, n)| (name, priced(name, n))).collect()
    }
}

pub(crate) fn by_stage(l: &Ledger) -> [(&'static str, Pair); 4] {
    let f = &l.front;
    [
        ("id", add(add(f.id, f.pc_add), f.control)),
        ("rf", f.rf_ports),
        ("ex", l.datapath),
        ("held", l.hold_core),
    ]
}

pub(crate) fn apart(c: &CoreLedger, r: &Row) -> [(&'static str, Pair); 5] {
    let l = &r.ledger;
    [
        ("if", l.imem_reads),
        ("mem", l.memory),
        ("rom", l.rom_reads),
        ("banks", l.hold_mem),
        ("erased", c.erased(r.eta)),
    ]
}

pub(crate) fn measured_lines(f: &MeasuredLines) -> [(&'static str, Pair); 12] {
    [
        ("id", f.id),
        ("eq", f.eq),
        ("pc_add", f.pc_add),
        ("decoders", f.decoders),
        ("thread_select", f.thread_select),
        ("columns", f.columns),
        ("reads", f.reads),
        ("sense", f.sense),
        ("ring_delta", f.ring_delta),
        ("control", f.control),
        ("lane2", f.lane2),
        ("lane2_proxy", f.lane2_proxy),
    ]
}

pub(crate) fn command(
    (file, src): (&str, &str),
    lift: Option<&str>,
    manifest: Option<Option<Manifest>>,
    o: &RunOpts,
    (input, sets): (&[u32], &[Set]),
    (opt, json, zero_burn): ((crate::opt_pebble::Opt, Option<&str>), bool, bool),
    set: CoreSet,
) -> Result<Exit, Exit> {
    let (i, store) = input_src(file, src, lift, None, manifest, o, opt, sets)?;
    if zero_burn {
        let place = lift.map_or_else(|| file.to_owned(), |f| format!("{file}: {f}"));
        crate::zero_burn_gate::refuse(&place, &i.module)?;
    }
    let mut cache = None;
    let (profile, exit) =
        watched_input(file, lift, &i, (&store, input), &[], o, &mut (), &mut cache)?;
    if let Some(s) = profile.pisa.stopped {
        let why = format!(
            "{file}: no core ledger: the PISA-T run stopped ({}): {}",
            s.name(),
            profile.pisa.outcome
        );
        return Err(fail(exit, why));
    }
    let Some((_, b)) = cache else {
        return Err(fail(Exit::Internal, "no compiled program"));
    };
    let timing = Timing::at(set.prices.hz).map_err(|e| fail(Exit::Internal, e))?;
    let mut m = b.load(&store, Dir::Forward);
    m.input.extend(input);
    let (run, tank) = core_lockstep::summarized(m, timing, o.steps)
        .map_err(|e| fail(Exit::Internal, format!("{file}: the core: {e}")))?;
    let c = CoreLedger {
        profile,
        set,
        timing,
        run,
        tank,
    };
    let rows = c
        .rows()
        .map_err(|e| fail(Exit::Internal, format!("{file}: measured front: {e}")))?;
    let text = match json {
        true => crate::profile_core_json::json(&c, &rows),
        false => crate::profile_core_json::table(&c, &rows),
    };
    stages::say(&text)?;
    if exit == Exit::Ok {
        return Ok(exit);
    }
    let why = match c.profile.rmir.stopped {
        Some(s) => format!(
            "the R-MIR run stopped ({}: {}), so the exit is {}; the core ledger is of the PISA-T run, which finished",
            s.name(),
            outcome(&c.profile.rmir),
            exit as u8
        ),
        None => format!(
            "the PISA-T run ended {}, so the exit is {}",
            outcome(&c.profile.pisa),
            exit as u8
        ),
    };
    Ok(fail(exit, format!("{file}: {why}")))
}

pub(crate) fn outcome(l: &Level) -> String {
    format!("{}{}", l.outcome, stages::output_suffix(&l.output))
}
