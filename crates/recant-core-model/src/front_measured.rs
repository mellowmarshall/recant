//! The measured front end (#419 on #36): the register file's ports and the
//! ID compares priced from the committed front-end SPICE rows
//! (`recant_energy::FRONT_TSV`, [`Tables::front`]) in place of #410's [I]
//! SE counts, beside the restated core, never in it: [`Prices::at`],
//! [`Ledger`] and [`crate::front::Lines`] are unchanged, and every #410
//! figure stays as pinned.
//!
//! **A row's price** at η: own + copies + (1 − η)·r·delivered, where the
//! row's delivered energy already includes its copies' clocks
//! ([`Unit::price`]). Wire ends: `dec5_31` and `eq5` have median and p90
//! rows (low end median with r's low end, high end p90 with r's high end);
//! `rf_hold_*`, `ts_row_*` and `bl_*` are median only, priced median at
//! both ends with r's low and high end ([`FrontPrices::at`] refuses a p90
//! row of those units, so a later p90 run cannot be left unread).
//!
//! **The lines** ([`MeasuredLines`]), each by lane (`n1` first-lane, `n2`
//! second-lane cycles as #410's [`Gating`] counts them):
//! - the ring hold, a delta on the contexts' read bits: held context-cycles
//!   × read bits × (`rf_hold_p{P}_ring` − hold), P the read-type ports per
//!   stored bit (5 single issue, 10 dual); PC, BR, DIR, latches and
//!   control bits stay at hold. It may be negative at high η;
//! - the idle sense stages [I]: one per column per read port per context,
//!   each `rf_hold_p{P}_sense` over its stages;
//! - the thread select: `ts_row_sel_a31` per row an operand read, an
//!   uncompute or a write selects, `ts_row_unsel_a31` per other row-cycle of
//!   every port (the write ports' word line [I]);
//! - the columns: `bl_column_idle_a31` per column per read port-cycle per
//!   context, `bl_read_a31` per bit read; no bit-line term for write ports;
//! - `dec5_31` per port per lane-cycle; `eq5` per alias pair per lane-cycle
//!   and per bundle compare in lane 2;
//! - the rest of #410's SE (opcode decode, the trap checks' other parts,
//!   re-decodes, the bundle flags and tree) and the PC add at #410's prices.
//!
//! **Shape guards** ([`Shape::of`]): measured for 31-row segments of 34
//! read bits, 5 contexts and 5 or 10 read ports per bit; any other core is
//! refused, never priced at the SE.

use recant_energy::calibrate::Pair;
use recant_energy::measured::Table;

use crate::energy::{Gating, Hold, Ledger, Prices, Tables};
use crate::events::{BUNDLE_COMPARES, Bits, Events};
use crate::front::{Isa, READ_SE, equality, port_decoder, thread_select};

/// One measured unit's row: joules and counts as the table writes them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Unit {
    /// Its own energy per `per`.
    pub own: f64,
    /// Its copies' energy per `per`.
    pub copies: f64,
    /// Its clocks' delivered energy per `per`, copies included.
    pub dlv: f64,
    /// Its stages.
    pub stages: f64,
    /// The SE it stands for.
    pub se_count: u64,
}

impl Unit {
    /// Its price at `eta` with r = `r`: own + copies + (1 − η)·r·delivered.
    pub fn price(&self, eta: f64, r: f64) -> f64 {
        self.own + self.copies + (1.0 - eta) * r * self.dlv
    }
}

/// A unit's rows at the low and the high end.
pub type Ends = (Unit, Unit);

/// The seven key columns of a front-table row.
#[derive(Clone, Copy, Debug)]
pub struct Key<'a> {
    /// `unit`.
    pub unit: &'a str,
    /// `clock_hz`.
    pub hz: f64,
    /// `flavor`.
    pub flavor: &'a str,
    /// `vdd_v`, as written.
    pub vdd: &'a str,
    /// `wire`: median or p90.
    pub wire: &'a str,
    /// `corner`.
    pub corner: &'a str,
    /// `temp_c`, as written.
    pub temp: &'a str,
}

impl Key<'_> {
    fn cells(&self) -> [(&str, String); 7] {
        [
            ("unit", self.unit.to_string()),
            ("clock_hz", format!("{}", self.hz)),
            ("flavor", self.flavor.to_string()),
            ("vdd_v", self.vdd.to_string()),
            ("wire", self.wire.to_string()),
            ("corner", self.corner.to_string()),
            ("temp_c", self.temp.to_string()),
        ]
    }
}

/// The one row of `t` at `k`, refused unless it is functional and its
/// energy is not negative.
pub fn unit_row(t: &Table, k: &Key) -> Result<Unit, String> {
    let cells = k.cells();
    let want: Vec<(&str, &str)> = cells.iter().map(|(c, v)| (*c, v.as_str())).collect();
    let r = t.one(&want)?;
    if r.cell("functional")? != "yes" {
        return Err(format!("{k:?}: not functional"));
    }
    if r.cell("negative")? != "no" {
        return Err(format!("{k:?}: a negative energy"));
    }
    let se = r.num("se_count")?;
    Ok(Unit {
        own: r.num("own_j")?,
        copies: r.num("copies_j")?,
        dlv: r.num("clocks_delivered_j")?,
        stages: r.num("stages")?,
        se_count: se as u64,
    })
}

/// The measured units at one stage-2 pick.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontPrices {
    /// The pick's clock, Hz.
    pub hz: f64,
    /// `rf_hold_p5_ring`, `rf_hold_p10_ring` (per bit-cycle).
    pub ring: [Ends; 2],
    /// `rf_hold_p5_sense`, `rf_hold_p10_sense` (per bit-cycle, all stages).
    pub sense: [Ends; 2],
    /// `ts_row_sel_a31` (per row-cycle selected).
    pub ts_sel: Ends,
    /// `ts_row_unsel_a31` (per row-cycle not selected).
    pub ts_unsel: Ends,
    /// `bl_column_idle_a31` (per column-cycle).
    pub bl_idle: Ends,
    /// `bl_read_a31` (per bit read).
    pub bl_read: Ends,
    /// `dec5_31` (per decoder-cycle).
    pub dec: Ends,
    /// `eq5` (per compare-cycle).
    pub eq: Ends,
}

/// The units priced median at both ends.
pub const MEDIAN_ONLY: [&str; 8] = [
    "rf_hold_p5_ring",
    "rf_hold_p10_ring",
    "rf_hold_p5_sense",
    "rf_hold_p10_sense",
    "ts_row_sel_a31",
    "ts_row_unsel_a31",
    "bl_column_idle_a31",
    "bl_read_a31",
];

/// The ports per stored bit each measured ring deck has: index into
/// [`FrontPrices::ring`] and [`FrontPrices::sense`].
pub const RING_PORTS: [u64; 2] = [5, 10];

impl FrontPrices {
    /// The measured units at `p`'s pick, TT 25 °C, at the flavor and supply
    /// of the #20 `rf` row (as `Restart::at`); refused when a row is
    /// missing, not functional or negative, when a median-only unit has a
    /// p90 row, or when a unit's SE count or the ring's stages disagree.
    pub fn at(t: &Tables, p: &Prices) -> Result<FrontPrices, String> {
        let hz = format!("{}", p.hz);
        let rf = t.datapath.one(&[
            ("unit", "rf"),
            ("clock_hz", &hz),
            ("wire", "median"),
            ("corner", "TT"),
            ("temp_c", "25"),
        ])?;
        let (flavor, vdd) = (rf.cell("flavor")?, rf.cell("vdd_v")?);
        let row = |unit: &str, wire: &str| {
            let k = Key {
                unit,
                hz: p.hz,
                flavor,
                vdd,
                wire,
                corner: "TT",
                temp: "25",
            };
            unit_row(&t.front, &k)
        };
        let median = |unit: &str| -> Result<Ends, String> {
            let p90 = t.front.select(&[("unit", unit), ("wire", "p90")])?;
            if !p90.is_empty() {
                return Err(format!("{unit}: a p90 row, priced median only"));
            }
            let u = row(unit, "median")?;
            Ok((u, u))
        };
        let wired = |unit: &str| Ok::<Ends, String>((row(unit, "median")?, row(unit, "p90")?));
        let fp = FrontPrices {
            hz: p.hz,
            ring: [median(MEDIAN_ONLY[0])?, median(MEDIAN_ONLY[1])?],
            sense: [median(MEDIAN_ONLY[2])?, median(MEDIAN_ONLY[3])?],
            ts_sel: median(MEDIAN_ONLY[4])?,
            ts_unsel: median(MEDIAN_ONLY[5])?,
            bl_idle: median(MEDIAN_ONLY[6])?,
            bl_read: median(MEDIAN_ONLY[7])?,
            dec: wired("dec5_31")?,
            eq: wired("eq5")?,
        };
        let one = [
            ("ts_row_sel_a31", fp.ts_sel),
            ("ts_row_unsel_a31", fp.ts_unsel),
        ];
        for (name, e) in one.into_iter().chain([("bl_read_a31", fp.bl_read)]) {
            se_is(name, &e, 1)?;
        }
        se_is("eq5", &fp.eq, equality(Isa::get().reg_bits))?;
        for (name, e) in [("p5", fp.ring[0]), ("p10", fp.ring[1])] {
            for u in [e.0, e.1] {
                if u.stages != p.restart.stages as f64 {
                    return Err(format!(
                        "rf_hold_{name}_ring has {} stages, #301's domain {}",
                        u.stages, p.restart.stages
                    ));
                }
            }
        }
        Ok(fp)
    }
}

fn se_is(name: &str, e: &Ends, want: u64) -> Result<(), String> {
    match (e.0.se_count, e.1.se_count) {
        (a, b) if a == want && b == want => Ok(()),
        (a, b) => Err(format!("{name}: se_count {a}/{b}, the model's {want}")),
    }
}

/// `e` at `eta`, the low end with r's low end, the high with its high.
pub fn price(e: &Ends, eta: f64, r: Pair) -> Pair {
    (e.0.price(eta, r.0), e.1.price(eta, r.1))
}

fn times(x: Pair, n: f64) -> Pair {
    (x.0 * n, x.1 * n)
}

fn add(a: Pair, b: Pair) -> Pair {
    (a.0 + b.0, a.1 + b.1)
}

/// The core shape the decks measured, checked on `bits`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// The programs' registers (32: 31 stored rows).
    pub nregs: usize,
    /// One lane's read-type ports (reads and uncomputes).
    pub lane_read_ports: u64,
    /// Which ring deck: [`RING_PORTS`]' index.
    pub ring: usize,
}

impl Shape {
    /// `bits`' shape, refused unless the decks measured it: 31 stored rows
    /// of [`READ_SE`] = 34 read bits, 5 contexts, 5 read ports per stored
    /// bit single issue and 10 dual, and one port decoder as `dec5_31`.
    pub fn of(bits: &Bits, fp: &FrontPrices) -> Result<Shape, String> {
        let isa = Isa::get();
        let f = &bits.front;
        if READ_SE != 34 {
            return Err(format!("{READ_SE} read bits per row, the decks 34"));
        }
        if f.read_bits != 31 * READ_SE {
            return Err(format!(
                "{} read bits per context, the decks 31 rows",
                f.read_bits
            ));
        }
        let nregs = (f.read_bits / READ_SE) as usize + 1;
        if bits.contexts != 5 {
            return Err(format!("{} contexts, the decks 5", bits.contexts));
        }
        let lane_read_ports = isa.reads + isa.uncomputes;
        let ring = match (f.read_ports, bits.lane2 > 0) {
            (5, false) => 0,
            (10, true) => 1,
            (n, dual) => return Err(format!("{n} read ports per bit, dual issue {dual}")),
        };
        if RING_PORTS[ring] != lane_read_ports * bits.lanes() {
            return Err(format!("{lane_read_ports} read ports per lane"));
        }
        se_is("dec5_31", &fp.dec, port_decoder(isa, nregs))?;
        let rows = isa.ports() * thread_select(nregs, bits.contexts as usize);
        let lane2_rows = rows * u64::from(bits.lane2 > 0);
        if (f.rows, f.lane2_rows) != (rows, lane2_rows) {
            return Err(format!("thread selects {}/{}", f.rows, f.lane2_rows));
        }
        Ok(Shape {
            nregs,
            lane_read_ports,
            ring,
        })
    }
}

/// #410's front-end SE per lane-cycle, split into what the measured units
/// replace and what stays at the SE price.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Split {
    /// The first lane's ID kept at the SE (its alias compares taken out).
    pub id_kept: u64,
    /// The second lane's ID, re-decodes and bundle logic kept at the SE.
    pub lane2_kept: u64,
    /// The first lane's 5-bit compares (`eq5`) per cycle.
    pub eq_lane1: u64,
    /// The second lane's: alias pairs and bundle compares.
    pub eq_lane2: u64,
    /// The port decoders (`dec5_31`) per lane-cycle.
    pub dec_per_lane: u64,
    /// The first lane's thread-select rows per cycle.
    pub rows_lane1: u64,
    /// The second lane's.
    pub rows_lane2: u64,
}

impl Split {
    /// The split of `bits`' front end, shape `sh`.
    pub fn of(bits: &Bits, sh: &Shape) -> Result<Split, String> {
        let isa = Isa::get();
        let f = &bits.front;
        let (eq, dec) = (equality(isa.reg_bits), port_decoder(isa, sh.nregs));
        let dual = u64::from(bits.lane2 > 0);
        let eq_lane2 = dual * (isa.alias_pairs + BUNDLE_COMPARES);
        let lane2_out = eq_lane2 * eq + dual * (isa.ports() * dec + f.lane2_rows);
        let short = |what: &str| format!("#410's {what} SE are fewer than the measured units'");
        if f.ports != isa.ports() * dec + f.rows {
            return Err(short("ports"));
        }
        Ok(Split {
            id_kept: f.id.checked_sub(isa.alias_pairs * eq).ok_or(short("ID"))?,
            lane2_kept: f.lane2.checked_sub(lane2_out).ok_or(short("lane 2"))?,
            eq_lane1: isa.alias_pairs,
            eq_lane2,
            dec_per_lane: isa.ports(),
            rows_lane1: f.rows,
            rows_lane2: f.lane2_rows,
        })
    }

    /// The SE per cycle (both lanes clocked) the measured units replace.
    pub fn replaced(&self, bits: &Bits, sh: &Shape) -> u64 {
        let isa = Isa::get();
        let (eq, dec) = (equality(isa.reg_bits), port_decoder(isa, sh.nregs));
        (self.eq_lane1 + self.eq_lane2) * eq
            + self.dec_per_lane * dec * bits.lanes()
            + self.rows_lane1
            + self.rows_lane2
    }
}

/// The measured front end's ledger lines of a run (joules, low and high).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasuredLines {
    /// The first lane's ID logic kept at the SE.
    pub id: Pair,
    /// The alias compares of every lane and lane 2's bundle compares, `eq5`.
    pub eq: Pair,
    /// ID's PC add, as #410.
    pub pc_add: Pair,
    /// The ports' index decoders, `dec5_31`.
    pub decoders: Pair,
    /// The thread-select rows, selected and not.
    pub thread_select: Pair,
    /// The read ports' idle columns.
    pub columns: Pair,
    /// The bits read, each on its column.
    pub reads: Pair,
    /// The read ports' idle sense stages [I].
    pub sense: Pair,
    /// The read bits' ring above (or below) the held bit's price.
    pub ring_delta: Pair,
    /// The first lane's re-decodes and the control's held bits, as #410.
    pub control: Pair,
    /// The second lane's SE kept and its control bits.
    pub lane2: Pair,
    /// #404's proxy, taken off the core as #410 does.
    pub lane2_proxy: Pair,
}

impl MeasuredLines {
    /// The lines of `ev` on `bits` at `p`, `fp` and `eta`, lane-cycles by
    /// `gating`, `held` the context-cycles held (low end, high end).
    pub fn of(
        ev: &Events,
        bits: &Bits,
        (p, fp): (&Prices, &FrontPrices),
        eta: f64,
        gating: Gating,
        held: (u64, u64),
    ) -> Result<MeasuredLines, String> {
        if fp.hz != p.hz {
            return Err(format!("front prices at {} Hz, prices at {}", fp.hz, p.hz));
        }
        let sh = Shape::of(bits, fp)?;
        let sp = Split::of(bits, &sh)?;
        let f = &bits.front;
        let (n1, n2) = match gating {
            Gating::Clocked => (ev.cycles, ev.cycles * u64::from(bits.lane2 > 0)),
            Gating::Ideal => (
                ev.decodes
                    .checked_sub(ev.bundles)
                    .ok_or("more bundles than decodes")?,
                ev.bundles,
            ),
        };
        let total = n1 * sp.rows_lane1 + n2 * sp.rows_lane2;
        let selected = ev.id_reads + ev.wb_uncomputes + ev.rf_writes;
        let unselected = total.checked_sub(selected).ok_or(format!(
            "{selected} rows selected of {total} thread-select row-cycles"
        ))?;
        let pr = |e: &Ends| price(e, eta, p.r);
        let (s, h) = (p.stage_at(eta), p.hold_at(eta));
        let columns = (sh.lane_read_ports * (n1 + n2) * READ_SE * bits.contexts) as f64;
        let sense = fp.sense[sh.ring];
        let stage = pr(&sense);
        let per_stage = (stage.0 / sense.0.stages, stage.1 / sense.1.stages);
        let ring = pr(&fp.ring[sh.ring]);
        let rb = f.read_bits as f64;
        let cycles = ev.cycles as f64;
        let dec_cycles = (sp.dec_per_lane * (n1 + n2)) as f64;
        Ok(MeasuredLines {
            id: times(s, (n1 * sp.id_kept) as f64),
            eq: times(pr(&fp.eq), (n1 * sp.eq_lane1 + n2 * sp.eq_lane2) as f64),
            pc_add: times(p.pass_at(eta), n1 as f64),
            decoders: times(pr(&fp.dec), dec_cycles),
            thread_select: add(
                times(pr(&fp.ts_sel), selected as f64),
                times(pr(&fp.ts_unsel), unselected as f64),
            ),
            columns: times(pr(&fp.bl_idle), columns),
            reads: times(
                pr(&fp.bl_read),
                ((ev.id_reads + ev.wb_uncomputes) * READ_SE) as f64,
            ),
            sense: times(per_stage, columns),
            ring_delta: (
                held.0 as f64 * rb * (ring.0 - h.0),
                held.1 as f64 * rb * (ring.1 - h.1),
            ),
            control: add(
                times(s, (n1 * f.redecode) as f64),
                times(h, cycles * f.bits as f64),
            ),
            lane2: add(
                times(s, (n2 * sp.lane2_kept) as f64),
                times(h, cycles * f.lane2_bits as f64),
            ),
            lane2_proxy: times(h, cycles * bits.lane2_proxy as f64),
        })
    }

    /// What the lines add to the core: every line, less #404's proxy.
    pub fn added(&self) -> Pair {
        let parts = [
            self.id,
            self.eq,
            self.pc_add,
            self.decoders,
            self.thread_select,
            self.columns,
            self.reads,
            self.sense,
            self.ring_delta,
            self.control,
            self.lane2,
        ];
        parts.into_iter().fold(times(self.lane2_proxy, -1.0), add)
    }
}

/// A run's ledger with the measured front end: #410's ledger as it is, and
/// the measured lines in place of its front lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasuredLedger {
    /// #410's ledger, unchanged (its core and stopped intervals).
    pub base: Ledger,
    /// The measured front end.
    pub front: MeasuredLines,
}

impl MeasuredLedger {
    /// The ledger of `ev` holding `bits` at `p`, `fp` and `eta`. The ring's
    /// held context-cycles follow `hold`: all N every cycle, the live
    /// contexts, or all less #410's stopped intervals ([`Hold::Stopped`]'s
    /// break-even on the held bit's price, unchanged).
    pub fn of(
        ev: &Events,
        bits: &Bits,
        prices: (&Prices, &FrontPrices),
        eta: f64,
        gating: Gating,
        hold: Hold,
    ) -> Result<MeasuredLedger, String> {
        let base = Ledger::of(ev, bits, prices.0, eta, gating, hold);
        let all = ev.cycles * bits.contexts;
        let less = |n: u64| all.checked_sub(n).ok_or("more cycles stopped than held");
        let held = match (hold, base.stopped) {
            (Hold::Live, _) => (ev.live_contexts, ev.live_contexts),
            (Hold::Stopped, Some((lo, hi))) => (less(lo.stops.cycles)?, less(hi.stops.cycles)?),
            _ => (all, all),
        };
        let front = MeasuredLines::of(ev, bits, prices, eta, gating, held)?;
        Ok(MeasuredLedger { base, front })
    }

    /// The core with the measured front end (#419): #410's core figure and
    /// the measured lines. IF is not in it.
    pub fn core(&self) -> Pair {
        add(self.base.core(), self.front.added())
    }
}

/// The measured full barrel's energy per instruction: one clocked cycle of
/// the core with every context held and its measured front end (no row
/// selected, nothing read), over `per_slot`; and per instruction `reads`
/// operand reads and uncomputes and `writes` register writes, each read's
/// bits on their columns and each read's and write's row selected.
pub fn full_barrel_measured_front(
    bits: &Bits,
    prices: (&Prices, &FrontPrices),
    eta: f64,
    per_slot: f64,
    reads: f64,
    writes: f64,
) -> Result<Pair, String> {
    let (p, fp) = prices;
    let one = Events {
        cycles: 1,
        ..Events::default()
    };
    let n = bits.contexts;
    let lines = MeasuredLines::of(&one, bits, prices, eta, Gating::Clocked, (n, n))?;
    let rows = (bits.front.rows + bits.front.lane2_rows) as f64;
    if (reads + writes) * per_slot > rows {
        return Err(format!(
            "{reads} + {writes} rows per instruction over {rows} rows per cycle"
        ));
    }
    let cycle = add(
        Ledger::full_barrel_per_slot(bits, p, eta, 1.0),
        lines.added(),
    );
    let pr = |e: &Ends| price(e, eta, p.r);
    let (sel, unsel) = (pr(&fp.ts_sel), pr(&fp.ts_unsel));
    let swap = (sel.0 - unsel.0, sel.1 - unsel.1);
    Ok(add(
        add(
            times(cycle, 1.0 / per_slot),
            times(pr(&fp.bl_read), reads * READ_SE as f64),
        ),
        times(swap, reads + writes),
    ))
}
