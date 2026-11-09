//! The report of issue #419's decks ([`crate::lal2_front_report`]): each
//! deck's figures per pick, condition and wire, and each block against
//! #410's [I] count at the #20 slice's logic-stage price (SE) at the same
//! pick, condition and wire ([`se`]).
//!
//! **The SE** is #410's (`recant-core-model` `Prices::stage` and
//! `stage_dlv`): own `(own + copies)/stages` and delivered
//! `delivered·(stages + copy stages)/stages²` of the #20 prefix row of
//! `lal2_datapath.tsv`. A block's price at clock efficiency η is
//! `own + (1 − η)·r·delivered`, so its ratio to the count's price lies
//! between the own ratio and the delivered ratio at every η, and near the
//! delivered ratio at the top η (where delivered is about 85% of an SE).
//!
//! **Composition [I]**, in every line that quotes it: a port's thread
//! select is 155 rows (1 selected, 154 not, from the 4 measured rows); a
//! port's columns are 34 (the word's 32 bits and 2 park flags) of the one
//! measured; a read is 34 columns' read; the resolve's selects are 5·32
//! bits of the one measured.

use recant_energy::measured::Table;

use crate::lal2_compare::SELECT_FANOUT;
use crate::lal2_front_report::{Deck, DeckRun, E, Figures, Point};
use crate::lal2_rf_column::{ARMS, WORD};

/// The SE at `p`: own and delivered per stage per cycle, joules.
pub fn se(p: &Point) -> Result<E, String> {
    let t = Table::parse(recant_energy::DATAPATH_TSV, "unit")?;
    let row = t.one(&[
        ("unit", "prefix"),
        ("clock_hz", &format!("{}", p.pick.hz)),
        ("flavor", p.pick.flavor.lib()),
        ("vdd_v", &format!("{:.2}", p.pick.vdd)),
        ("wire", p.q.name()),
        ("corner", p.cond.corner),
        ("temp_c", &format!("{}", p.cond.temp)),
    ])?;
    let (s, c) = (row.num("stages")?, row.num("copy_stages")?);
    Ok(E {
        own: (row.num("own_j")? + row.num("copies_j")?) / s,
        dlv: row.num("clocks_delivered_j")? * (s + c) / (s * s),
    })
}

fn at(p: &Point) -> String {
    format!(
        "{} MHz | {} {:.2} V | {} | {} {} °C",
        p.pick.hz / 1e6,
        p.pick.flavor.lib(),
        p.pick.vdd,
        p.q.name(),
        p.cond.corner,
        p.cond.temp
    )
}

fn aj(x: f64) -> String {
    format!("{:.1}", x * 1e18)
}

fn fj(x: f64) -> String {
    format!("{:.2}", x * 1e15)
}

fn ok(d: &DeckRun) -> String {
    let f = d.runs.iter().all(|r| r.1.o.functional());
    let worst = d
        .runs
        .iter()
        .flat_map(|r| r.1.o.units.iter())
        .map(|u| (u.1.used(), u.0.as_str()))
        .fold((0.0, ""), |a, b| if b.0 > a.0 { b } else { a });
    format!(
        "{} | {:.3} ({})",
        if f { "yes" } else { "**no**" },
        worst.0,
        worst.1
    )
}

/// One block of the comparison: name, #410's count (SE), the composition
/// [I] (empty: none), the measured energy per cycle (or per operation).
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// The block.
    pub name: &'static str,
    /// #410's count, SE.
    pub count: f64,
    /// The composition, [I].
    pub composed: &'static str,
    /// Measured.
    pub e: E,
}

/// The blocks a deck's point measures, against #410's counts.
pub fn blocks(d: &DeckRun) -> Vec<Block> {
    blocks_of(d.deck, &figures_of(d))
}

/// The blocks a point of `deck` with figures `f` measures.
pub fn blocks_of(deck: Deck, f: &Figures) -> Vec<Block> {
    let b = |name, count, composed, e| Block {
        name,
        count,
        composed,
        e,
    };
    match (&deck, f.clone()) {
        (
            Deck::Column(n),
            Figures::Column {
                sel,
                unsel,
                idle,
                read,
                sense,
                ..
            },
        ) => {
            let row = |x: [E; 2]| x[0] + x[1];
            let rows = (ARMS - 1) as f64;
            let flat = *n == ARMS;
            // a port's 155 rows on one line, or on 5 segments of the 31
            // measured, each its own line [I] (the segments' second-level
            // select not measured)
            let lines = (ARMS / n) as f64;
            vec![
                b(
                    if flat {
                        "thread select per port (155-row column)"
                    } else {
                        "thread select per port (31-row column)"
                    },
                    ARMS as f64,
                    "[I] 1 selected + 154 unselected rows of the 4 measured",
                    row(sel) + row(unsel).times(rows),
                ),
                b(
                    if flat {
                        "unselected rows' clock load per port (155-row column)"
                    } else {
                        "unselected rows' clock load per port (31-row column)"
                    },
                    0.0,
                    if flat {
                        "[I] 34 columns of the one measured"
                    } else {
                        "[I] 34 columns × 5 segments of 31 rows, of the one measured"
                    },
                    idle.times(WORD as f64 * lines),
                ),
                b(
                    if flat {
                        "operand read (155-row column)"
                    } else {
                        "operand read (31-row column)"
                    },
                    WORD as f64,
                    if flat {
                        "[I] 34 columns' read above idle, with the sense stage"
                    } else {
                        "[I] 34 columns' read above idle on one 31-row segment, with the sense stage (the second-level select not measured)"
                    },
                    (read + sense[1]).times(WORD as f64),
                ),
            ]
        }
        (Deck::Decoder(s), Figures::Logic { e, .. }) => {
            vec![b(s.unit, s.se as f64, "", e[0] + e[1])]
        }
        (Deck::Equality, Figures::Logic { e, .. }) => {
            vec![b("5-bit equality", 9.0, "", e[0] + e[1])]
        }
        (Deck::Resolve, Figures::Logic { e, sel, fan, .. }) => {
            let tree = e[0] + e[1] - sel - fan;
            vec![
                b("32-input OR and the sign test", 32.0, "", tree),
                b(
                    "BGTZ's resolve and selects",
                    192.0,
                    "[I] the OR and sign test + the 8 fan-out buffers + 5·32 select bits of the one measured",
                    tree + fan + sel.times(SELECT_FANOUT as f64),
                ),
            ]
        }
        _ => Vec::new(),
    }
}

fn figures_of(d: &DeckRun) -> Figures {
    crate::lal2_front_report::figures(d)
}

/// The ratio `m / c` (`-` when the count is 0).
fn ratio(m: f64, c: f64) -> String {
    if c == 0.0 {
        "-".into()
    } else {
        format!("{:.2}", m / c)
    }
}

/// The comparison rows of `runs`.
pub fn comparison(runs: &[DeckRun]) -> Result<String, String> {
    comparison_of(&entries(runs))
}

/// One point's blocks: where, whether every run passed its checks, the
/// blocks.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The point.
    pub at: Point,
    /// Whether every run of the point is functional.
    pub functional: bool,
    /// Its blocks.
    pub blocks: Vec<Block>,
}

/// The entries of `runs`.
pub fn entries(runs: &[DeckRun]) -> Vec<Entry> {
    runs.iter()
        .map(|d| Entry {
            at: d.at,
            functional: functional(d),
            blocks: blocks(d),
        })
        .collect()
}

/// Whether a block's energy is below 0 (a read cheaper than its idle
/// baseline): a record, never a price.
pub fn negative(b: &Block) -> bool {
    b.e.own < 0.0 || b.e.dlv < 0.0
}

/// The comparison rows of `entries`.
pub fn comparison_of(entries: &[Entry]) -> Result<String, String> {
    let mut s = String::from(
        "| block | point | functional | #410's count (SE) [I] | composition | measured own (aJ) | count × SE own (aJ) | own ratio | measured delivered (fJ) | count × SE delivered (fJ) | delivered ratio |\n\
         |---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for d in entries {
        let unit = se(&d.at)?;
        for b in &d.blocks {
            let c = unit.times(b.count);
            let f = match (d.functional, negative(b)) {
                (false, _) => "**no**",
                (true, true) => "yes, **negative**",
                (true, false) => "yes",
            };
            s += &format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                b.name,
                at(&d.at),
                f,
                b.count,
                if b.composed.is_empty() {
                    "-"
                } else {
                    b.composed
                },
                aj(b.e.own),
                aj(c.own),
                ratio(b.e.own, c.own),
                fj(b.e.dlv),
                fj(c.dlv),
                ratio(b.e.dlv, c.dlv)
            );
        }
    }
    Ok(s)
}

/// The register-file decks' table (1a and #20's row).
pub fn ports(runs: &[DeckRun]) -> String {
    let mut s = String::from(
        "| deck | point | functional | worst used | hold own: ring (aJ/bit/cycle) | read arms and bit lines | sense stages | hold own total | hold delivered (fJ/bit/cycle) | read (aJ/row) | write (aJ/row) |\n\
         |---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for d in runs {
        if let Figures::Ports { hold, ops } = figures_of(d) {
            let tot = hold[0] + hold[1] + hold[2];
            s += &format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                d.deck.name(),
                at(&d.at),
                ok(d),
                aj(hold[0].own),
                aj(hold[1].own),
                aj(hold[2].own),
                aj(tot.own),
                fj(tot.dlv),
                aj((ops.read[0] + ops.read[1]) / 2.0),
                aj((ops.write[0] + ops.write[1]) / 2.0)
            );
        }
    }
    s
}

/// The column deck's table (1b).
pub fn column(runs: &[DeckRun]) -> String {
    let mut s = String::from(
        "| point | rows on column 0 | functional | worst used | selected row: AND own / copies own / delivered (aJ) | unselected row: AND own / copies own / delivered (aJ) | column 0, no read: own / delivered (aJ) | per arm: own / delivered (aJ) | column of 4 arms, no read: own / delivered (aJ) | read above idle: own / delivered (aJ) | sense stage: idle own / read own (aJ) |\n\
         |---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for d in runs {
        let Deck::Column(n) = d.deck else { continue };
        if let Figures::Column {
            sel,
            unsel,
            idle,
            read,
            short,
            sense,
        } = figures_of(d)
        {
            let row = |x: [E; 2]| {
                format!(
                    "{} / {} / {}",
                    aj(x[0].own),
                    aj(x[1].own),
                    aj(x[0].dlv + x[1].dlv)
                )
            };
            let pair = |x: E| format!("{} / {}", aj(x.own), aj(x.dlv));
            s += &format!(
                "| {} | {n} | {} | {} | {} | {} | {} | {} | {} | {} / {} |\n",
                at(&d.at),
                ok(d),
                row(sel),
                row(unsel),
                pair(idle),
                pair(idle.times(1.0 / n as f64)),
                pair(short),
                pair(read),
                aj(sense[0].own),
                aj(sense[1].own)
            );
        }
    }
    s
}

/// Column 0's bit line checks per 1b point: its worst tracking in the
/// read cycles and in the cycles with no read, its worst swing at the rest
/// centres and its adiabatic rule, fractions of `Vdd` (tolerances 0.1,
/// 0.03 and 0.03).
pub fn column_checks(runs: &[DeckRun]) -> String {
    let mut s = String::from(
        "| point | rows | tracking, read cycles | tracking, no-read cycles | rest-centre swing | rule |\n|---|---|---|---|---|---|\n",
    );
    let reads: Vec<usize> = crate::lal2_rf_column::READS.iter().map(|x| x.0).collect();
    let idle = crate::lal2_rf_column::idle();
    for d in runs {
        let Deck::Column(n) = d.deck else { continue };
        let Some(u) = d.runs[0].1.o.unit(&crate::lal2_rf_column::bit_line(0)) else {
            continue;
        };
        let worst = |cs: &[usize]| cs.iter().map(|&c| u.by_cycle[c - 1][0]).fold(0.0, f64::max);
        s += &format!(
            "| {} | {n} | {:.3} | {:.3} | {:.4} | {:.4} |\n",
            at(&d.at),
            worst(&reads),
            worst(&idle),
            u.swing,
            u.rule
        );
    }
    s
}

/// The logic decks' table.
pub fn logic(runs: &[DeckRun]) -> String {
    let mut s = String::from(
        "| deck | point | functional | worst used | logic own (aJ/cycle) | copies own | readers own | logic delivered (fJ/cycle) | copies delivered | readers delivered | sources' delivered |\n\
         |---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for d in runs {
        if let Figures::Logic { e, .. } = figures_of(d) {
            let src = d
                .runs
                .iter()
                .map(|r| r.1.o.clocks.delivered / r.1.o.cycles as f64)
                .sum::<f64>()
                / d.runs.len() as f64;
            s += &format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |\n",
                d.deck.name(),
                at(&d.at),
                ok(d),
                aj(e[0].own),
                aj(e[1].own),
                aj(e[2].own),
                fj(e[0].dlv),
                fj(e[1].dlv),
                fj(e[2].dlv),
                fj(src)
            );
        }
    }
    s
}

/// #410's `read-gates` upper side, as a factor on the held bit's energy
/// at `p` read-type ports: each further port's 2 gates (on `S_0` and
/// `S_2`) priced as 2 of the ring's 8 stages' share.
pub fn upper_side(p: usize) -> f64 {
    1.0 + 0.25 * (p as f64 - 1.0)
}

/// The read-gates hold effect, by group: the ring stages' hold per bit
/// at each port count over the one-port hold at the same point (own and
/// delivered), the ring's extra delivered energy as a share of #410's
/// [`upper_side`]'s extra, and the arms with their bit lines and the
/// sense stages beside it. The arms and bit lines are the clock load that
/// 1b prices per port (the unselected rows' clock load): a ledger takes
/// the ring's figure here and the arms' there, never both.
pub fn read_gates(runs: &[DeckRun]) -> String {
    let mut s = String::from(
        "| point | ports | ring own / 1 port | ring delivered / 1 port | ring's extra, % of the upper side's | arms and bit lines delivered, 1 port → P ports (fJ/bit/cycle) | sense stages delivered, 1 → P (fJ/bit/cycle) | #410's upper side |\n\
         |---|---|---|---|---|---|---|---|\n",
    );
    for (one, d, p, h1, h) in read_gate_pairs(runs) {
        let r = h[0].dlv / h1[0].dlv;
        s += &format!(
            "| {} | {p} | {:.3} | {r:.3} | {:.1} | {} → {} | {} → {} | {:.2} |\n",
            at(&d.at),
            h[0].own / h1[0].own,
            ring_share(r, p),
            fj(h1[1].dlv),
            fj(h[1].dlv),
            fj(h1[2].dlv),
            fj(h[2].dlv),
            upper_side(p)
        );
        let _ = one;
    }
    s
}

/// The ring's extra delivered hold at `p` ports (`r` its ratio to one
/// port's) as a percentage of #410's upper side's extra.
pub fn ring_share(r: f64, p: usize) -> f64 {
    (r - 1.0) / (upper_side(p) - 1.0) * 100.0
}

/// Each point's one-port run and each more-port run with their hold
/// groups.
#[allow(clippy::type_complexity)]
fn read_gate_pairs(runs: &[DeckRun]) -> Vec<(&DeckRun, &DeckRun, usize, [E; 3], [E; 3])> {
    let hold = |d: &DeckRun| match figures_of(d) {
        Figures::Ports { hold, .. } => Some(hold),
        _ => None,
    };
    let mut v = Vec::new();
    for one in runs.iter().filter(|d| d.deck == Deck::Ports(1)) {
        let Some(h1) = hold(one) else { continue };
        for d in runs
            .iter()
            .filter(|d| d.at == one.at && matches!(d.deck, Deck::Ports(p) if p > 1))
        {
            if let (Deck::Ports(p), Some(h)) = (d.deck, hold(d)) {
                v.push((one, d, p, h1, h));
            }
        }
    }
    v
}

/// Each point's delivered energy per cycle: the units' sum (metered on
/// each unit's own clock taps) beside the clock sources' total.
pub fn delivered_check(runs: &[DeckRun]) -> String {
    let mut s = String::from(
        "| deck | point | units' sum (fJ/cycle) | sources' total (fJ/cycle) | sum / total |\n|---|---|---|---|---|\n",
    );
    for d in runs {
        let (mut sum, mut src, mut n) = (0.0, 0.0, 0.0);
        for (_, r) in &d.runs {
            sum += r.dlv.iter().flatten().sum::<f64>();
            src += r.o.clocks.delivered + r.o.gated.delivered;
            n += r.o.cycles as f64;
        }
        s += &format!(
            "| {} | {} | {} | {} | {:.3} |\n",
            d.deck.name(),
            at(&d.at),
            fj(sum / n),
            fj(src / n),
            sum / src
        );
    }
    s
}

/// The points the verdict lines read: the two stage-2 picks (10 MHz,
/// 1 MHz) at TT 25 °C (the median wire the low end, p90 the high end),
/// where #410 priced its flips.
pub fn stage2(p: &Point) -> bool {
    p.pick.hz < 50e6 && p.cond == crate::vdd_flavor::Cond::TYPICAL
}

/// Whether every run of `d` passed every check.
pub fn functional(d: &DeckRun) -> bool {
    d.runs.iter().all(|r| r.1.o.functional())
}

fn short(p: &Point) -> String {
    format!("{} MHz {}", p.pick.hz / 1e6, p.q.name())
}

/// What each block's delivered ratio at the stage-2 points does to
/// #410's verdicts, one line per block, from the functional points only
/// (each line names them; a statement only: the verdicts themselves need
/// the ledger, the follow-up issue).
pub fn verdicts(runs: &[DeckRun]) -> Result<String, String> {
    verdicts_of(&entries(runs))
}

/// The verdict lines of `entries` (functional points, no negative block).
pub fn verdicts_of(entries: &[Entry]) -> Result<String, String> {
    let mut by: Vec<(&'static str, f64, Vec<f64>, Vec<String>)> = Vec::new();
    for d in entries.iter().filter(|d| stage2(&d.at) && d.functional) {
        let unit = se(&d.at)?;
        for b in d.blocks.iter().filter(|b| !negative(b)) {
            let r = b.e.dlv / unit.dlv;
            match by.iter_mut().find(|x| x.0 == b.name) {
                Some(x) => {
                    x.2.push(r);
                    x.3.push(short(&d.at));
                }
                None => by.push((b.name, b.count, vec![r], vec![short(&d.at)])),
            }
        }
    }
    let mut s = String::new();
    for (name, count, rs, from) in by {
        let lo = rs.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = rs.iter().copied().fold(0.0, f64::max);
        let what = if count == 0.0 {
            format!(
                "not in #410's counts: at least {lo:.1}–{hi:.1} SE of delivered energy per port per cycle (the second-level select's arms not measured), against Recant"
            )
        } else {
            let q = (lo / count, hi / count);
            let way = if q.1 < 1.0 {
                "below the count: the verdicts that rest on it would move toward Recant"
            } else if q.0 > 1.0 {
                "above the count: the verdicts that rest on it would move against Recant"
            } else {
                "on both sides of the count"
            };
            format!(
                "{:.2}–{:.2} of #410's count in delivered energy, {way}",
                q.0, q.1
            )
        };
        let from = from.join(", ");
        s += &format!("- **{name}** ({count} SE [I]; functional points: {from}): {what}.\n");
    }
    Ok(s)
}

/// The whole report.
pub fn render(runs: &[DeckRun]) -> Result<String, String> {
    let of = |f: &dyn Fn(&Deck) -> bool| -> Vec<DeckRun> {
        runs.iter().filter(|d| f(&d.deck)).cloned().collect()
    };
    let rf = of(&|d| matches!(d, Deck::Ports(_) | Deck::Gated));
    let col = of(&|d| matches!(d, Deck::Column(_)));
    let lg = of(&Deck::logic);
    Ok(format!(
        "## Issue #419: 2LAL decks for the register file's ports and thread select (N = 5), the index decoder and ID's comparators\n\n\
Real ngspice runs on the ASAP7 cards and #20's 2LAL cells, through the host's pool, every run cached under a key carrying its deck hash. \
Every run is checked as #20's decks are: tracking of every unit against its expected wave in every cycle from cycle 1, the adiabatic rule on every gate input, the tap sum against the sources, \
the swing at every rest centre (no stranded charge); \"worst used\" is the worst unit's fraction of the tolerances. \
Own energy is the units' rail taps (and the supply); delivered is each unit's share of what the clocks deliver, metered on its own clock taps.\n\n\
**Row select, a design choice [I].** #20's row reads through ideal gated clocks, one pair per row. On a bit line shared by the rows of an array that cannot work: an unselected row whose ring node S_0 is 1 joins the bit line to its own resting clock rail through its read T-gate and fights the selected row. \
The decks put the select in each row's arm instead (`sel ∧ S_0` forward on φ1, `sel″ ∧ S_2` reverse on φ3, the select gate on the clock side) and make the bit line one stage with an arm per row (`Op::Select`), on the plain clocks. \
So the unselected rows' clock load is measured (1b's column with no read). \
A bit line that no arm drives floats, and its arms' T-gates inject charge into it (in the first runs it rose to 11% of Vdd), so the stage also takes a `rest` input that holds it at 0 while the port reads no row, part of the same design choice [I]. \
That `rest` driver is ideal: a port-level signal (the complement of the port's read enable) from outside the deck, its own cost not measured; it drives 4 NMOS gates per column (both wires, both gates), 136 per port, about one word line's load, under 1% of the thread select's.\n\n\
### 1a: the ring with P read-type ports\n\n\
#20's 4-bit row with P select-read ports per bit, each on its own bit line with a sense stage (port 0 reads in cycles 6 and 11, the others never); #20's own row (one gated read) for continuity. Per held bit per hold cycle; read and write per row above hold.\n\n{}\n\
**The read-gates effect.** #410's `read-gates` upper side prices each further port's 2 gates (on S_0 and S_2) as 2 of the ring's 8 stages' share of the held bit, so it stands against the ring stages' hold: the ring's at P ports over the ring's at 1 port at the same point. \
The arms with their bit lines are the further ports' clock load, which 1b prices per port (the unselected rows' clock load): a ledger takes the ring's figure here and the arms' in 1b, never both. \
The per-port bit line and sense stage per bit are the deck's, not an array's (an array shares them per column).\n\n{}\n\
### 1b: one port's column, N = 5, with the thread select\n\n\
4 real rows (contexts 0, 1 × indices a, b), each a thread-select AND of ideal index and thread lines with its 2 copies, driving its word line to 34 columns; column 0 carries all 155 rows' arms (151 unselected, ring nodes ideal), columns 1–33 the 4 rows' arms. \
Per cycle. **The unselected rows' clock load** is column 0 with no read: 155 arms on φ1 and φ3 that never conduct.\n\n{}\n\
**Where the long line fails.** Column 0's bit line, per point: every failure of the 155-row line is tracking in the read cycles (the line lags the clock ramp while the selected arm drives it); in the cycles with no read, where the rest hold holds it, it tracks, and its swing at the rest centres and its rule are within tolerance, so the rest hold is not implicated. \
The failure falls with the clock more slowly than an RC lag would (at SS −40 °C, 0.240 at 10 MHz and 0.153 at 1 MHz), so it is not the line's RC alone. At 100 MHz the 31-row line also breaks the adiabatic rule. \
The cells are #20's, every device one fin (nfin 1); wider arm T-gates would drive the line faster and load the clocks more, so the flat-column conclusion is for these cells.\n\n{}\n\
### The logic decks\n\n\
`dec5_31`: the port's 5→31 index decoder, each line read by 5 reader stages (the 5 contexts' thread-select stages). `eq5`: the 5-bit equality. `or32`: the 32-input OR, the sign test (BGTZ's `> 0`) and one bit of the resolve's selects, its select line spread by 8 buffers [I] to 159 reader stages (the other select bits). \
`dec6_33`: the 6→33 opcode decode. Copies are built and metered; the reader stages stand for the blocks that read the outputs and are not in the blocks. \
**3b has no figures.** With its select line on `gtz` alone, one stage driving 160 select bits, it failed tracking at the 10 MHz pick (`gtz` 0.153 of Vdd, its copy `gtzd2_` 0.103, against the 0.1 tolerance): one 2LAL stage cannot drive about 160 gates there. \
With a fan-out tree of 8 buffers [I] the deck does not converge (ngspice's step falls below its floor on the OR tree's first level within the first 0.4 ns, with the gear method and with `reltol` 1e-4 too), so BGTZ's resolve stays at #410's [I] count; a follow-up. Per cycle, over the measured cycles of every run of the point.\n\n{}\n\
### Against #410's counts\n\n\
**Delivered per unit.** Each unit's delivered energy is metered on its own clock taps: the integral of the positive part of v·i on each tap, per cycle. \
Where two units trade charge through one rail in the same instant, each counts its part while the source sees only the difference, so the units' sum can only be at least the sources' total. \
The helper clamps' rails are left out of the meter, as #20 leaves them out of the clocks' delivered energy. Both per point:\n\n{}\n\
**The two sides of a ratio use different meters**: the measured side is the units' sum, the SE side #20's sources' total (`lal2_datapath.tsv`). The sum is above the total by the factors above (1–3% on the logic decks), so the ratios read that much high, the conservative direction; #20's own row reads more delivered energy here than in PR #294 for the same reason.\n\n\
Each block per cycle (per operation for the read) against #410's count × the SE at the same pick, condition and wire. A block's ratio at any clock efficiency η lies between its own ratio and its delivered ratio, near the delivered one at the top η. Composition steps are [I].\n\n{}\n\
**What the ratios do to #410's verdicts**, from the delivered ratio at the stage-2 picks (10 and 1 MHz, TT 25 °C, the median and p90 wires), the part that decides a block's price at the top η, \
from the functional points only (a point that fails a check is reported above and never quoted). \
The register-file lines are properties of this design choice [I] (the select in the arm, the `rest` hold, a select row's 0 wire on its 34 arms). \
A flat column of 155 rows fails tracking at the 10 MHz pick, so a port needs a hierarchical column (31-row segments, one per context), which cuts the arms on each line about 5× and holds at the 10 and 1 MHz picks. \
It does not cut the unselected rows' clock load: the arms on the clocks are as many (the 31-row column composed to a port gives about what the 155-row one does), so the load stays unless the segments' clocks are gated. \
The direction of the flips that rest on the thread select, the read and that load rests on the hierarchical column's measurement (a follow-up, with and without gated segment clocks), and is not settled here. \
Which verdicts change needs the ledger, the follow-up issue.\n\n{}",
        ports(&rf),
        read_gates(&rf),
        column(&col),
        column_checks(&col),
        logic(&lg),
        delivered_check(runs),
        comparison(runs)?,
        verdicts(runs)?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_prefix::PICKS;
    use crate::lal2_wire::Quantile;
    use crate::vdd_flavor::Cond;

    #[test]
    fn the_se_is_410s() {
        // 10 MHz TT 25 °C median: (154.9 + 94.9) / 9 aJ own, and the
        // slice's 10.27 fJ delivered × 23 / 81
        let p = Point {
            pick: PICKS[0],
            cond: Cond::TYPICAL,
            q: Quantile::Median,
        };
        let e = se(&p).unwrap();
        assert!((e.own * 1e18 - 27.75).abs() < 0.01, "{e:?}");
        assert!((e.dlv * 1e15 - 2.9166).abs() < 0.001, "{e:?}");
        assert_eq!(ratio(1.0, 0.0), "-");
        assert_eq!(ratio(1.0, 4.0), "0.25");
    }
}
