//! The report of the kernel runs of [`crate::report`]: per kernel and
//! condition, function, margins and energy per operation; per level, the
//! worst tracking, adiabatic rule and use of the tolerances.

use recant_spice::lal2_chain_run::Unit;
use recant_spice::s2lal_bench::{SWING_TOL, TRACK_TOL};
use recant_spice::vdd_flavor::Cond;
use recant_spice::vdd_flavor_pick::MARGIN;

use crate::gates::Half;
use crate::kernels::KERNELS;
use crate::report::{Run, WIRE, pick};

fn aj(x: f64) -> String {
    format!("{:.1}", x * 1e18)
}

/// The runs of `kernel` at `cond`.
fn group<'a>(runs: &'a [Run], kernel: &str, cond: Cond) -> Vec<&'a Run> {
    runs.iter()
        .filter(|r| r.kernel == kernel && r.cond == cond)
        .collect()
}

/// The cycle-weighted mean of `f` over `rs`.
fn mean(rs: &[&Run], f: &dyn Fn(&Run) -> f64) -> f64 {
    let w: usize = rs.iter().map(|r| r.o.cycles).sum();
    rs.iter().map(|r| f(r) * r.o.cycles as f64).sum::<f64>() / w.max(1) as f64
}

/// The worst `(unit, used)` over `rs` among `names` (empty: every unit).
fn worst(rs: &[&Run], names: &dyn Fn(&Run) -> Vec<String>) -> (String, f64) {
    rs.iter()
        .map(|r| r.worst(&names(r)))
        .fold((String::new(), 0.0), |a, b| if b.1 > a.1 { b } else { a })
}

/// The report section.
pub fn render(runs: &[Run]) -> String {
    let p = pick();
    let mut s = format!(
        "### Kernels in SPICE: function, margins, energy per operation\n\n\
At the 1 MHz pick ({} {:.2} V, ramp {:e} s), {} wire. \
\"Fwd outputs\" and \"returned inputs\" are the worst use of the tolerances by the output stages of the forward half \
and of the reverse half (the program's inverse). Each stage follows its expected wave, whose values come from the gate graph; \
the generator's check proves, on every input, that the graph's forward outputs are the R-MIR interpreter's results and its reverse outputs the inputs. \
An input bit that the program leaves unchanged (the adder's a) is an input wire, not an output stage. \
Deepest level: the level of the last end copies. E/op is the netlist's own energy per operation \
(its stages' rail taps with their rail wires, and the supply) per measured cycle, one vector each; \
it leaves out the ideal drivers (inputs and end copies) and the stage loads (loads/op). Margin: the pick rule's {MARGIN}.\n\n\
| kernel | condition | stages | ideal drivers | loads | deepest level | vectors (decks × size) | functional | fwd outputs used | returned inputs used | worst used (stage) | within {MARGIN} | E/op (aJ) | fwd half (aJ) | reverse half (aJ) | loads/op (aJ) |\n\
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n",
        p.flavor.lib(),
        p.vdd,
        p.ramp,
        WIRE.name(),
    );
    for k in KERNELS {
        for &c in k.conds {
            let rs = group(runs, k.name, c);
            let Some(r0) = rs.first() else {
                s += &format!(
                    "| {} | {} | — | — | — | — | — | NOT RUN | | | | | | | | |\n",
                    k.name,
                    c.label()
                );
                continue;
            };
            let all = (k.vectors)().len();
            let done: usize = rs.iter().map(|r| r.vectors).sum();
            let func = rs.iter().all(|r| r.o.functional()) && done == all;
            let (wn, wu) = worst(&rs, &|_| Vec::new());
            s += &format!(
                "| {} | {} | {} | {} | {} | {} | {done} of {all} ({} × {}) | {} | {:.3} | {:.3} | {wu:.3} ({wn}) | {} | {} | {} | {} | {} |\n",
                k.name,
                c.label(),
                r0.o.units.len(),
                r0.sources[0],
                r0.sources[1],
                r0.depth,
                rs.len(),
                k.deck,
                if func { "yes" } else { "NO" },
                worst(&rs, &|r| r.outs[0].clone()).1,
                worst(&rs, &|r| r.outs[1].clone()).1,
                if wu <= MARGIN { "yes" } else { "**no**" },
                aj(mean(&rs, &|r| r.per_op(None))),
                aj(mean(&rs, &|r| r.per_op(Some(Half::Forward)))),
                aj(mean(&rs, &|r| r.per_op(Some(Half::Reverse)))),
                aj(mean(&rs, &Run::loads)),
            );
        }
    }
    s += &format!(
        "\n### Kernels in SPICE: margins per level\n\nPer level, the worst stage over the decks: tracking (fraction of Vdd; tolerance {TRACK_TOL}), \
the adiabatic rule (tolerance {SWING_TOL}) and the fraction of the tolerances used.\n\n"
    );
    for k in KERNELS {
        let cs = k.conds;
        let Some(r0) = runs.iter().find(|r| r.kernel == k.name) else {
            continue;
        };
        s += &format!("**{}**\n\n| level | stages |", k.name);
        for c in cs {
            s += &format!(" {} track / rule / used |", c.label());
        }
        s += &format!("\n|---|---|{}\n", "---|".repeat(cs.len()));
        for lv in 0..=r0.depth {
            let at: Vec<&String> = r0
                .levels
                .iter()
                .filter(|x| x.1 == lv)
                .map(|x| &x.0)
                .collect();
            if at.is_empty() {
                continue;
            }
            s += &format!("| {lv} | {} |", at.len());
            for &c in cs {
                let units: Vec<&Unit> = group(runs, k.name, c)
                    .iter()
                    .flat_map(|r| {
                        r.o.units
                            .iter()
                            .filter(|u| at.contains(&&u.0))
                            .map(|u| &u.1)
                    })
                    .collect();
                let m = |f: &dyn Fn(&Unit) -> f64| units.iter().map(|u| f(u)).fold(0.0, f64::max);
                s += &format!(
                    " {:.4} / {:.5} / {:.3} |",
                    m(&|u| u.track),
                    m(&|u| u.rule),
                    m(&Unit::used)
                );
            }
            s += "\n";
        }
        s += "\n";
    }
    s
}
