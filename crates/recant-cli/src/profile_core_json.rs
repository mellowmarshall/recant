//! The two forms of `recant profile --core` ([`crate::profile_core`]
//! defines every part): a report for people, and JSON (`--json`). This is
//! the one statement of the JSON schema, `recant-core-ledger/3` (2:
//! `"omitted"` and `"assumed"`, #2061; 3: `"measured_front_assumed"` and
//! per-row `"measured"` for the #419 SPICE-measured front end on TT 25 °C
//! picks, #2235). Energies are joules and loads farads, in exponent form;
//! a RANGE is the low and the high end. Both forms state the set's
//! `omitted` line and every [I] input of the set with its source
//! (`recant_energy::set_assumed`): at a corner set these say which inputs
//! are TT 25 °C values.
//!
//! ```text
//! {
//!   "schema": "recant-core-ledger/3",
//!   "file": STRING, "lift": STRING | null, "opt": OPT | null,
//!   "set": STRING, "label": STRING,      the stage-2 set and its label
//!   "params": STRING, "hz": NUMBER,      the set's file and its clock pick
//!   "omitted": STRING | null,            the set's omitted line
//!   "assumed": [ { "name": STRING, "source": STRING }, ... ],
//!                                        every [I] input of the set
//!   "measured_front_assumed": [ { "name": STRING, "source": STRING }, ... ],
//!                                        #419 front-end assumptions on TT 25 °C picks; [] on corner sets
//!   "shape": { "ex": N, "mem": N, "threads": N, "depth": N },
//!   "rmir": { "outcome": STRING,         the R-MIR run's, as `recant run` prints it
//!             "stopped": STOPPED | null }, why it stopped (crate::profile_json's STOPPED)
//!   "pisa": { "outcome": STRING },       the PISA-T run's, which finished
//!   "cycles": N, "retired": N,
//!   "lockstep": N,                       instructions compared with the emulator, both legs
//!   "events": { "fetches": N, "decodes": N, "mem_accesses": N, "rom_reads": N,
//!               "id_reads": N, "wb_uncomputes": N, "rf_writes": N,
//!               "live_contexts": N, "released": N },
//!   "passes": { UNIT: N, ..., "idle": N },
//!   "bits": { "latches": N, "context": N, "contexts": N, "mem": N, "imem": N },
//!   "erased": { "words": N,              the BURNs of a word other than 0
//!               "bits": N,               32 a word
//!               "granularity": STRING,   word: an upper bound when a word holds fewer live bits
//!               "burns": N,              every BURN retired, a 0 word's too
//!               "class": { "base": "rev" | "cmos", "k": RANGE, "tag": TAG } },
//!   "tank": { "label": STRING, "cycles": N, "peak_f": NUMBER, "mean_f": NUMBER,
//!             "peak_to_mean": NUMBER, "active_peak_f": NUMBER,
//!             "ballast_bits": N, "enable_j": NUMBER },
//!   "ledgers": [ ROW, ... ]              every hold, then every η of the set
//! }
//! ROW = { "hold": "all" | "stopped", "eta": NUMBER,
//!         "core": RANGE, "restated": RANGE,
//!         "by_stage": { "id": RANGE, "rf": RANGE, "ex": RANGE, "held": RANGE },
//!         "by_class": { UNIT: RANGE, ..., "idle": RANGE },
//!         "apart": { "if": RANGE, "mem": RANGE, "rom": RANGE, "banks": RANGE,
//!                    "erased": RANGE },
//!         "stopped": { "stops": RANGE, "cycles": RANGE, "breakeven": RANGE } | null,
//!         "measured": { "core": RANGE, "added": RANGE,
//!                       "lines": { "id": RANGE, "eq": RANGE, "pc_add": RANGE,
//!                                  "decoders": RANGE, "thread_select": RANGE,
//!                                  "columns": RANGE, "reads": RANGE, "sense": RANGE,
//!                                  "ring_delta": RANGE, "control": RANGE,
//!                                  "lane2": RANGE, "lane2_proxy": RANGE } } | null }
//! UNIT = "add" | "logic" | "shift" | "mul" | "move" | "control"
//! OPT, STOPPED = crate::profile_json's; TAG = crate::profile_energy's
//! ```

use crate::profile_core::{CoreLedger, Row, apart, by_stage, measured_lines, outcome};
use recant_core_model::report_front::MEASURED_FRONT_ASSUMPTIONS;
use recant_energy::Base;
use recant_energy::calibrate::Pair;
use recant_syntax::render::string;

pub(crate) const SCHEMA: &str = "recant-core-ledger/3";

const GRANULARITY: &str =
    "word: 32 bits a word erased, an upper bound when a word holds fewer live bits";

fn range(x: Pair) -> String {
    format!("[{:e},{:e}]", x.0, x.1)
}

fn object<T>(items: &[(&str, T)], f: impl Fn(&T) -> String) -> String {
    let parts: Vec<String> = items
        .iter()
        .map(|(k, v)| format!("{}:{}", string(k), f(v)))
        .collect();
    format!("{{{}}}", parts.join(","))
}

fn row(c: &CoreLedger, r: &Row) -> String {
    let l = &r.ledger;
    let classes = c.by_class(r.eta);
    let stopped = l.stopped.map_or("null".to_owned(), |(lo, hi)| {
        format!(
            "{{\"stops\":[{},{}],\"cycles\":[{},{}],\"breakeven\":[{},{}]}}",
            lo.stops.stops,
            hi.stops.stops,
            lo.stops.cycles,
            hi.stops.cycles,
            lo.breakeven,
            hi.breakeven
        )
    });
    let measured = r.measured.as_ref().map_or("null".to_owned(), |m| {
        format!(
            "{{\"core\":{},\"added\":{},\"lines\":{}}}",
            range(m.core()),
            range(m.front.added()),
            object(&measured_lines(&m.front), |x| range(*x)),
        )
    });
    format!(
        "{{\"hold\":{},\"eta\":{},\"core\":{},\"restated\":{},\"by_stage\":{},\"by_class\":{},\"apart\":{},\"stopped\":{stopped},\"measured\":{measured}}}",
        string(r.hold),
        r.eta,
        range(l.core()),
        range(l.core_restated()),
        object(&by_stage(l), |x| range(*x)),
        object(&classes, |x| range(*x)),
        object(&apart(c, r), |x| range(*x)),
    )
}

fn assumed(c: &CoreLedger) -> String {
    let notes: Vec<String> = recant_energy::set_assumed(&c.set.prices.params)
        .iter()
        .map(|(name, source)| {
            format!(
                "{{\"name\":{},\"source\":{}}}",
                string(name),
                string(source)
            )
        })
        .collect();
    format!("[{}]", notes.join(","))
}

fn measured_front_assumed(c: &CoreLedger) -> String {
    if c.set.front.is_none() {
        return "[]".to_owned();
    }
    let notes: Vec<String> = MEASURED_FRONT_ASSUMPTIONS
        .iter()
        .map(|(name, source)| {
            format!(
                "{{\"name\":{},\"source\":{}}}",
                string(name),
                string(source)
            )
        })
        .collect();
    format!("[{}]", notes.join(","))
}

fn base(b: Base) -> &'static str {
    match b {
        Base::Rev => "rev",
        Base::Cmos => "cmos",
    }
}

pub(crate) fn json(c: &CoreLedger, rows: &[Row]) -> String {
    let (p, e, b, t) = (&c.profile, &c.run.events, &c.run.bits, &c.tank);
    let s = &c.timing;
    let passes = c.passes();
    let k = &c.set.burn.k;
    let rows: Vec<String> = rows.iter().map(|r| row(c, r)).collect();
    let released: u64 = e.released_intervals().sum();
    format!(
        "{{\"schema\":{},\"file\":{},\"lift\":{},\"opt\":{},\n\"set\":{},\"label\":{},\"params\":{},\"hz\":{},\n\"omitted\":{},\"assumed\":{},\"measured_front_assumed\":{},\n\"shape\":{{\"ex\":{},\"mem\":{},\"threads\":{},\"depth\":{}}},\n\"rmir\":{{\"outcome\":{},\"stopped\":{}}},\"pisa\":{{\"outcome\":{}}},\n\"cycles\":{},\"retired\":{},\"lockstep\":{},\n\"events\":{{\"fetches\":{},\"decodes\":{},\"mem_accesses\":{},\"rom_reads\":{},\"id_reads\":{},\"wb_uncomputes\":{},\"rf_writes\":{},\"live_contexts\":{},\"released\":{released}}},\n\"passes\":{},\n\"bits\":{{\"latches\":{},\"context\":{},\"contexts\":{},\"mem\":{},\"imem\":{}}},\n\"erased\":{{\"words\":{},\"bits\":{},\"granularity\":{},\"burns\":{},\"class\":{{\"base\":{},\"k\":[{},{}],\"tag\":{}}}}},\n\"tank\":{{\"label\":{},\"cycles\":{},\"peak_f\":{:e},\"mean_f\":{:e},\"peak_to_mean\":{},\"active_peak_f\":{:e},\"ballast_bits\":{},\"enable_j\":{:e}}},\n\"ledgers\":[\n{}]}}\n",
        string(SCHEMA),
        string(&p.file),
        p.lift.as_deref().map_or("null".to_owned(), string),
        crate::profile_opt::json(p.opt.as_ref()),
        string(&c.set.prices.name),
        string(&c.set.prices.label()),
        string(&c.set.file),
        c.set.prices.hz,
        c.set
            .prices
            .params
            .omitted
            .as_deref()
            .map_or("null".to_owned(), string),
        assumed(c),
        measured_front_assumed(c),
        s.ex,
        s.mem,
        s.threads,
        s.depth(),
        string(&outcome(&p.rmir)),
        p.rmir
            .stopped
            .map_or("null".to_owned(), |s| string(s.name())),
        string(&outcome(&p.pisa)),
        e.cycles,
        e.retired,
        c.run.lockstep,
        e.fetches,
        e.decodes,
        e.mem_accesses,
        e.rom_reads,
        e.id_reads,
        e.wb_uncomputes,
        e.rf_writes,
        e.live_contexts,
        object(&passes, u64::to_string),
        b.latches,
        b.context,
        b.contexts,
        b.mem,
        b.imem,
        c.run.erased,
        c.erased_bits(),
        string(GRANULARITY),
        c.run.burns,
        string(base(c.set.burn.base)),
        k.lo,
        k.hi,
        string(k.tag.name()),
        string(t.label),
        t.cycles,
        t.peak_f,
        t.mean_f,
        t.peak_to_mean(),
        t.active_peak_f,
        t.bits,
        t.enable_j,
        rows.join(",\n"),
    )
}

fn pj(x: Pair) -> String {
    format!("{:.3}..{:.3}", x.0 * 1e12, x.1 * 1e12)
}

fn line(items: &[(&str, Pair)]) -> String {
    let parts: Vec<String> = items
        .iter()
        .map(|(k, x)| format!("{k} {}", pj(*x)))
        .collect();
    parts.join(", ")
}

pub(crate) fn table(c: &CoreLedger, rows: &[Row]) -> String {
    let (e, b, t, s) = (&c.run.events, &c.run.bits, &c.tank, &c.timing);
    let set = &c.set.prices;
    let mut o = format!(
        "core ledger of {}: {}\nset: {} at {} Hz ({}); core: EX {}, MEM {}, {} threads, depth {}\n",
        crate::profile::heading(&c.profile),
        set.label(),
        set.name,
        set.hz,
        c.set.file,
        s.ex,
        s.mem,
        s.threads,
        s.depth()
    );
    if let Some(om) = &set.params.omitted {
        o += &format!("omitted from every figure: {om}\n");
    }
    o += "[I] inputs of the set:\n";
    for (name, source) in recant_energy::set_assumed(&set.params) {
        o += &format!("  {name:<22} [I]  {source}\n");
    }
    if c.set.front.is_some() {
        o += "measured front end (#419, TT 25 °C) assumptions:\n";
        for (name, source) in MEASURED_FRONT_ASSUMPTIONS {
            o += &format!("  {name:<22} {source}\n");
        }
    } else {
        o += "measured front end (#419): unavailable at this corner (lal2_front.tsv covers TT 25 °C only)\n";
    }
    let (rmir, pisa) = (&c.profile.rmir, &c.profile.pisa);
    o += &format!("R-MIR outcome: {}", outcome(rmir));
    if let Some(s) = rmir.stopped {
        o += &format!(" (stopped: {})", s.name());
    }
    o += &format!(
        "\nPISA-T outcome: {}\nrun: {} cycles, {} retired; {} instructions compared with the emulator there and back\n",
        outcome(pisa),
        e.cycles,
        e.retired,
        c.run.lockstep
    );
    let passes: Vec<String> = c.passes().iter().map(|(k, n)| format!("{k} {n}")).collect();
    o += &format!("passes: {}\n", passes.join(", "));
    o += &format!(
        "held bits: {} contexts of {} bits, {} latch bits, {} data-bank bits; {} live context-cycles\n",
        b.contexts, b.context, b.latches, b.mem, e.live_contexts
    );
    let k = &c.set.burn.k;
    o += &format!(
        "erased words: {}, {} bits ({GRANULARITY}); {} BURN retired, {} of a 0 word; burn class {} {}..{} [{}]\n",
        c.run.erased,
        c.erased_bits(),
        c.run.burns,
        c.run.burns - c.run.erased,
        base(c.set.burn.base),
        k.lo,
        k.hi,
        k.tag.name()
    );
    o += &format!(
        "tank ({}): {} cycles, peak {:.3} pF, mean {:.3} pF, peak/mean {:.3}, ballast {} bits, enables {:.3} pJ\n",
        t.label,
        t.cycles,
        t.peak_f * 1e12,
        t.mean_f * 1e12,
        t.peak_to_mean(),
        t.bits,
        t.enable_j * 1e12
    );
    o += "energy in pJ, low..high:\n";
    for r in rows {
        let l = &r.ledger;
        let classes = c.by_class(r.eta);
        let head = match &r.measured {
            Some(m) => format!(
                "{}, eta {}: core {}, restated {}, measured #419 {}\n",
                r.text,
                r.eta,
                pj(l.core()),
                pj(l.core_restated()),
                pj(m.core()),
            ),
            None => format!(
                "{}, eta {}: core {}, restated {}\n",
                r.text,
                r.eta,
                pj(l.core()),
                pj(l.core_restated()),
            ),
        };
        o += &head;
        o += &format!(
            "  by stage: {}\n  by class: {}\n  apart: {}\n",
            line(&by_stage(l)),
            line(&classes),
            line(&apart(c, r)),
        );
        if let Some(m) = &r.measured {
            o += &format!(
                "  measured front (#419): added {}, {}\n",
                pj(m.front.added()),
                line(&measured_lines(&m.front)),
            );
        }
        if let Some((lo, hi)) = l.stopped {
            o += &format!(
                "  stopped: {}..{} intervals, {}..{} context-cycles, break-even {:.0}..{:.0} cycles\n",
                lo.stops.stops,
                hi.stops.stops,
                lo.stops.cycles,
                hi.stops.cycles,
                lo.breakeven,
                hi.breakeven
            );
        }
    }
    o
}
