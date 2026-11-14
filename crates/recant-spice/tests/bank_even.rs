//! The even harmonics from the load, and their knobs (issue #383, items 1
//! and 4; src/bank_even.rs, src/bank_even_taps.rs) at the 10 MHz #290
//! pick, TT 25 °C, SRAM devices, the median #17 wire: where the block's
//! even rail current comes from (by data pattern, by unit and by rail
//! relation), the rail model checked against #370's 8-phase ngspice runs,
//! each knob's residual even content, its ΔE/D on #269's bench, and its
//! cost; then several harmonics in error at once on #269's bench (the
//! joint budget). Run with
//! `cargo test --release -p recant-spice --test bank_even -- --ignored --nocapture`.
//! The block and 8-phase runs come from #370's store ([`STORE`]).

use recant_spice::asap7;
use recant_spice::bank::{Cx, Design};
use recant_spice::bank_cosim::{self as bc, BlockCycle, Pattern, Split};
use recant_spice::bank_cosim_jobs::{Block, Ctx, block_of};
use recant_spice::bank_even::{self as be, EVENS, Knob};
use recant_spice::bank_even_taps::{self as bt, Side};
use recant_spice::bank_margin::{self as bm, Error, RAMPS};
use recant_spice::bank_phases::{self as ph, Drivers, Eight};
use recant_spice::bank_slow_cost as cost;
use recant_spice::clocks::TICKS;
use recant_spice::lal2_chain::Kind;
use recant_spice::lal2_prefix as px;
use std::collections::BTreeMap;

/// The run store (shared with tests/bank_cosim.rs and bank_balance.rs).
const STORE: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-cosim");

/// The bench's store (shared with tests/bank_margin.rs).
const MARGIN: &str = concat!(env!("CARGO_TARGET_TMPDIR"), "/bank-margin");

/// The traps' motional capacitances, F.
const TRAPS: [f64; 2] = [20e-15, 100e-15];

/// Per rail: the mean residual even phasors (V) and the worst cycle's
/// largest component (V).
type Residual = Vec<([Cx; 3], f64)>;

/// The 8-phase runs' pattern waves (#370's).
const WAVES: usize = 20;

/// The phasors `v[2], v[4], v[6]`.
fn evens(v: &[Cx]) -> [Cx; 3] {
    EVENS.map(|k| v[k])
}

fn show(v: [Cx; 3]) -> String {
    let s: Vec<String> = v
        .iter()
        .zip(EVENS)
        .map(|(x, k)| format!("{k}: {:.2} mV ∠{:.0}°", x.abs() * 1e3, x.arg().to_degrees()))
        .collect();
    s.join(", ")
}

/// The mean of the even currents over cycles `c`, A.
fn mean_i(c: &[BlockCycle]) -> [Cx; 3] {
    let n = c.len() as f64;
    EVENS.map(|k| {
        c.iter()
            .fold(Cx::default(), |a, y| a + y.i[k])
            .scale(1.0 / n)
    })
}

/// Rail `p`'s split for the per-rail currents `rails`, with `replicas`
/// copies (φ3's).
fn split(cx: &Ctx, rails: &[Vec<BlockCycle>], p: usize, replicas: usize) -> Split {
    Split::sharing(
        &cx.design,
        bc::mean_current(&rails[p])[1],
        cx.stage.tau,
        replicas,
    )
}

/// Per rail of `rails` with the traps `traps`: the mean residual (V) and
/// the worst cycle's largest even component (V).
fn residual(
    cx: &Ctx,
    rails: &[Vec<BlockCycle>],
    replicas: usize,
    traps: &[recant_spice::bank::Resonator],
) -> Residual {
    let d = &cx.design;
    (0..TICKS)
        .map(|p| {
            let s = split(cx, rails, p, replicas);
            let y: Vec<Cx> = EVENS
                .iter()
                .map(|&k| be::rail_y(d, &s, cx.stage.tau, traps, k))
                .collect();
            let v = |i: [Cx; 3]| [0, 1, 2].map(|n| be::voltage(y[n], replicas, i[n]));
            let worst = rails[p]
                .iter()
                .map(|c| v(evens(&c.i)).iter().map(|x| x.abs()).fold(0.0, f64::max))
                .fold(0.0, f64::max);
            (v(mean_i(&rails[p])), worst)
        })
        .collect()
}

/// The random pattern's energy per cycle over the rails: delivered and
/// kept by the block, J.
fn energy(blocks: &[Block]) -> (f64, f64) {
    let b = block_of(blocks, Pattern::Random);
    b.rails.iter().fold((0.0, 0.0), |a, r| {
        let n = r.len() as f64;
        let del = r.iter().map(|x| x.delivered).sum::<f64>() / n;
        let rec = r.iter().map(|x| x.recovered).sum::<f64>() / n;
        (a.0 + del, a.1 + del - rec)
    })
}

/// Measured against predicted: per phase the 8-phase run's mean even
/// harmonics and the rail model's from the block run.
fn check_model(cx: &Ctx, blocks: &[Block], e: &Eight, label: &str) -> f64 {
    let rails = &block_of(blocks, Pattern::Random).rails;
    let pred = residual(cx, rails, e.rails[0].split.replicas, &[]);
    eprintln!(
        "### {label}: the rail's even harmonics, 8-phase ngspice run (20 cycles) against −R I_k / Y(kω) from the block run"
    );
    let mut worst = 0.0f64;
    for (r, c) in e.rails.iter().zip(&e.cycles) {
        let n = c.len() as f64;
        let m = EVENS.map(|k| {
            c.iter()
                .fold(Cx::default(), |a, y| a + y.v[k])
                .scale(1.0 / n)
        });
        let pv = pred[r.ph].0;
        let err: Vec<String> = (0..3)
            .map(|i| {
                let x = (pv[i] - m[i]).abs() / m[i].abs();
                if m[i].abs() > 1e-3 {
                    worst = worst.max(x);
                }
                format!("{:.0}%", 100.0 * x)
            })
            .collect();
        eprintln!(
            "    φ{}: measured {}; model {}; |model − measured| / |measured| {}",
            r.ph,
            show(m),
            show(pv),
            err.join(" / ")
        );
    }
    worst
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_even_harmonics_from_the_load_and_their_knobs() {
    let tools = asap7::tools_dir();
    let plain = Ctx::new(&tools, STORE.as_ref(), 0).unwrap();
    let bal = Ctx::new(&tools, STORE.as_ref(), 0).unwrap().balanced();
    let d: &Design = &plain.design;
    let vdd = d.pick.vdd;
    let (pb, bb) = (
        plain.blocks(STORE.as_ref()).unwrap(),
        bal.blocks(STORE.as_ref()).unwrap(),
    );
    let pe = ph::measure(&plain, STORE.as_ref(), &pb, &[Pattern::Random], WAVES).unwrap();
    let br = ph::measure(&bal, STORE.as_ref(), &bb, &[Pattern::Random], WAVES).unwrap();
    let mut fails = Vec::new();
    // 1. the rail model against the coupled runs
    for (cx, blocks, e, label) in [
        (&plain, &pb, &pe[0], "plain"),
        (&bal, &bb, &br[0], "balanced"),
    ] {
        let w = check_model(cx, blocks, e, label);
        eprintln!(
            "    largest model error on a component over 1 mV: {:.0}%",
            100.0 * w
        );
        if w > 0.25 {
            fails.push(format!("{label}: the rail model is {:.0}% off", 100.0 * w));
        }
    }
    // 2. by data pattern: the even current is static or data-borne
    eprintln!(
        "### the block's even current on each rail by pattern (one copy, k=2/4/6, nA; plain cells)"
    );
    for p in 0..TICKS {
        let s: Vec<String> = Pattern::ALL
            .iter()
            .map(|&pt| {
                let m = mean_i(&block_of(&pb, pt).rails[p]);
                let a: Vec<String> = m
                    .iter()
                    .map(|x| format!("{:.1}∠{:.0}°", x.abs() * 1e9, x.arg().to_degrees()))
                    .collect();
                format!("{} {}", pt.name(), a.join(" "))
            })
            .collect();
        eprintln!("    φ{p}: {}", s.join(" | "));
    }
    // 3. by unit and rail relation (a new block run with every tap read)
    let taps = bt::taps(&plain, STORE.as_ref(), Pattern::Random).unwrap();
    let total = |p: usize, k: usize| {
        taps.iter()
            .filter(|t| t.ph == p)
            .fold(Cx::default(), |a, t| a + t.i[k])
    };
    eprintln!(
        "### the even current by rail relation (k=2, Σ over units, nA; the share: the projection on the rail's total)"
    );
    for p in 0..TICKS {
        let whole = mean_i(&block_of(&pb, Pattern::Random).rails[p]);
        let mut by: BTreeMap<(Side, String), [Cx; 3]> = BTreeMap::new();
        for t in taps.iter().filter(|t| t.ph == p) {
            let key = (t.side(), t.op.map_or("link".into(), |o| format!("{o:?}")));
            let e = by.entry(key).or_insert([Cx::default(); 3]);
            for (n, &k) in EVENS.iter().enumerate() {
                e[n] = e[n] + t.i[k];
            }
        }
        let t2 = total(p, 2);
        let parts: Vec<String> = by
            .iter()
            .map(|((s, o), v)| {
                let share = (v[0] * Cx::new(t2.re, -t2.im)).re / (t2.abs() * t2.abs());
                format!("{s:?}/{o} {:.1} ({:+.0}%)", v[0].abs() * 1e9, 100.0 * share)
            })
            .collect();
        eprintln!(
            "    φ{p}: k=2 Σ taps {:.1}∠{:.0}° (rail meter {:.1}∠{:.0}°); {}",
            t2.abs() * 1e9,
            t2.arg().to_degrees(),
            whole[0].abs() * 1e9,
            whole[0].arg().to_degrees(),
            parts.join("; ")
        );
        if (t2 - whole[0]).abs() > 0.1 * whole[0].abs() {
            fails.push(format!("φ{p}: taps {t2:?} against the rail {:?}", whole[0]));
        }
    }
    // 4. the knobs: residual, ΔE/D on the bench, cost
    let replicas = pe[0].rails[0].split.replicas;
    let rb_n = br[0].rails[0].split.replicas;
    let rp = &block_of(&pb, Pattern::Random).rails;
    let rb = &block_of(&bb, Pattern::Random).rails;
    const HALF: &[usize] = &[0, 4];
    const QUARTER: &[usize] = &[0, 2, 4, 6];
    let quarter = be::rotated(rp, QUARTER);
    let mut knobs: Vec<(String, Knob, Residual, &[usize])> = vec![
        (
            "none".into(),
            Knob::None,
            residual(&plain, rp, replicas, &[]),
            &[0],
        ),
        (
            "copies at 0, 4 phases".into(),
            Knob::Rotated(HALF),
            residual(&plain, &be::rotated(rp, HALF), replicas, &[]),
            HALF,
        ),
        (
            "copies at 0, 2, 4, 6 phases".into(),
            Knob::Rotated(QUARTER),
            residual(&plain, &quarter, replicas, &[]),
            QUARTER,
        ),
        (
            "balanced".into(),
            Knob::Balanced,
            residual(&bal, rb, rb_n, &[]),
            &[0],
        ),
        (
            "balanced, copies at 0, 2, 4, 6".into(),
            Knob::Balanced,
            residual(&bal, &be::rotated(rb, QUARTER), rb_n, &[]),
            QUARTER,
        ),
    ];
    for cm in TRAPS {
        let ts = be::traps(d, cm);
        knobs.push((
            format!("traps C_m {:.0} fF", cm * 1e15),
            Knob::Traps(cm),
            residual(&plain, rp, replicas, &ts),
            &[0],
        ));
    }
    knobs.push((
        "copies at 0, 2, 4, 6 + traps 20 fF".into(),
        Knob::Traps(TRAPS[0]),
        residual(&plain, &quarter, replicas, &be::traps(d, TRAPS[0])),
        QUARTER,
    ));
    let worst_even = |r: &[([Cx; 3], f64)]| {
        let p = (0..TICKS)
            .max_by(|&a, &b| {
                be::size(&be::even_of(r[a].0, vdd))
                    .1
                    .total_cmp(&be::size(&be::even_of(r[b].0, vdd)).1)
            })
            .unwrap();
        (p, be::even_of(r[p].0, vdd))
    };
    let mut jobs: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        jobs.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        jobs.extend(
            knobs
                .iter()
                .map(|k| (ramp, Some(Error::Even(worst_even(&k.2).1)))),
        );
    }
    let pts = bm::measure_jobs(&tools, MARGIN.as_ref(), &jobs).unwrap();
    let rise = |ramp: f64, e: Error| bm::rise(&pts, ramp, e).unwrap();
    let (ep, ebal) = (energy(&pb), energy(&bb));
    let eta = |e: &Eight, dr: Drivers| ph::of_rails(d, &e.cycles, dr).eta;
    let ct_v2 = TICKS as f64 * (d.c0() + recant_spice::bank::C_REF) * vdd * vdd;
    // [I] the crossing buffers of rotated copies: a copy `s` phases later
    // takes its inputs through `s` more buffer stages and gives its outputs
    // back through `(8 − s) mod 8`; one buffer stage's energy per cycle is
    // the block's buffers' mean (kept: its rail taps' net energy, ngspice;
    // delivered: the block's D times its share of the block's fundamental
    // rail current)
    let chain = px::chain(&Pattern::Random.waves(1));
    let ins = chain
        .signals
        .iter()
        .filter(|s| s.kind == Kind::Driven)
        .count();
    let outs = chain.loads.len();
    let random = block_of(&pb, Pattern::Random);
    let i1 = |u: &str| -> f64 {
        taps.iter()
            .filter(|t| t.unit == u)
            .map(|t| t.i[1].abs())
            .sum()
    };
    let all_i1: f64 = taps.iter().map(|t| t.i[1].abs()).sum();
    let bufs: Vec<&str> = {
        let mut v: Vec<&str> = taps
            .iter()
            .filter(|t| t.op == Some(recant_spice::lal2_chain::Op::Buf))
            .map(|t| t.unit.as_str())
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let buf_kept = bufs
        .iter()
        .map(|u| {
            let c = &random.outcome.unit(u).unwrap().by_cycle;
            c.iter().map(|x| x[1]).sum::<f64>() / c.len() as f64
        })
        .sum::<f64>()
        / bufs.len() as f64;
    let buf_del = ep.0 * bufs.iter().map(|u| i1(u)).sum::<f64>() / all_i1 / bufs.len() as f64;
    let stages = |shifts: &[usize]| -> f64 {
        let n = shifts.len() as f64;
        let inn: f64 = shifts.iter().map(|&s| s as f64).sum::<f64>() / n;
        let out: f64 = shifts.iter().map(|&s| ((8 - s) % 8) as f64).sum::<f64>() / n;
        ins as f64 * inn + outs as f64 * out
    };
    eprintln!(
        "### crossing buffers [I]: {ins} input bits, {outs} output bits; one buffer stage per cycle: kept {:.4} fJ, delivered {:.4} fJ ({} buffer units); copies at 0, 4: {} stages per op; at 0, 2, 4, 6: {}",
        buf_kept * 1e15,
        buf_del * 1e15,
        bufs.len(),
        stages(HALF),
        stages(QUARTER)
    );
    // #370's account without the even content: the plain block, its own η
    let base =
        [Drivers::Each, Drivers::Shared].map(|dr| cost::loss_per_op(ep.1, ep.0, eta(&pe[0], dr)));
    eprintln!(
        "    #370's loss per operation without the even content (plain block): one driver per phase {:.3}–{:.3} fJ, shared {:.3}–{:.3} fJ",
        base[0][1] * 1e15,
        base[0][0] * 1e15,
        base[1][1] * 1e15,
        base[1][0] * 1e15
    );
    eprintln!(
        "### the knobs: the worst rail's residual [model] on the bench; the rise in points (× the 2° cost) at 10 / 1 MHz; the loss per operation with the rise clamped at 0 and times the block's D [I], the crossing buffers [I]; G against #370's account without the even content, at the same η"
    );
    eprintln!(
        "| knob | worst rail | k=2/4/6 mV [model] | worst cycle's largest, mV [model] | rise 10 MHz | rise 1 MHz | ΔC_T per rail | crossing stages per op [I] | η (each / shared driver) | loss per op, fJ (each / shared) | G (each / shared) |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|---|---|---|");
    for (name, knob, r, shifts) in &knobs {
        let (p, ev) = worst_even(r);
        let worst_cycle = r.iter().map(|x| x.1).fold(0.0, f64::max);
        let rs: Vec<(f64, f64)> = RAMPS
            .iter()
            .map(|&ramp| {
                (
                    rise(ramp, Error::Even(ev)),
                    rise(ramp, Error::Phase(3, 2.0)),
                )
            })
            .collect();
        // the cost: traps add capacitance and loss on every rail
        let (dc, extra) = match knob {
            Knob::Traps(cm) => {
                let ts = be::traps(d, *cm);
                let (c, l) = (0..TICKS).fold((0.0, 0.0), |a, q| {
                    let x = be::trap_cost(d, &ts, r[q].0);
                    (x.0, a.1 + x.1)
                });
                // [I]: the bank's motional loss grows with the rail's
                // capacitance
                let bank =
                    TICKS as f64 * d.loss_per_cycle() * c / (d.c0() + recant_spice::bank::C_REF);
                (c, l + bank)
            }
            _ => (0.0, 0.0),
        };
        let balanced = name.starts_with("balanced");
        let run = if balanced { &br[0] } else { &pe[0] };
        let (del, kept) = if balanced { ebal } else { ep };
        let n = stages(shifts);
        let et = [Drivers::Each, Drivers::Shared].map(|dr| eta(run, dr).map(|x| x - extra / ct_v2));
        // [I]: the cell's loss rises by the bench's ΔE/D rise (10 MHz,
        // clamped at 0: a fall is within the bench's resolution) times
        // what the block takes; the crossing stages add their own
        let rise0 = rs[0].0.max(0.0);
        let lo =
            et.map(|e| cost::loss_per_op(kept + rise0 * del + n * buf_kept, del + n * buf_del, e));
        let g = [0, 1].map(|x| [base[x][0] / lo[x][0], base[x][1] / lo[x][1]]);
        eprintln!(
            "| {name} | φ{p} | {} | {:.2} | {:+.2} ({:.2}×) | {:+.2} ({:.2}×) | {:.1} fF ({:.2}%) | {n} | {:.5}–{:.5} / {:.5}–{:.5} | {:.3}–{:.3} / {:.3}–{:.3} | ×{:.2}–{:.2} / ×{:.2}–{:.2} |",
            ev.amp.map(|a| format!("{:.2}", a * vdd * 1e3)).join("/"),
            worst_cycle * 1e3,
            100.0 * rs[0].0,
            rs[0].0 / rs[0].1,
            100.0 * rs[1].0,
            rs[1].0 / rs[1].1,
            dc * 1e15,
            100.0 * dc / (d.c0() + recant_spice::bank::C_REF),
            et[0][0],
            et[0][1],
            et[1][0],
            et[1][1],
            lo[0][1] * 1e15,
            lo[0][0] * 1e15,
            lo[1][1] * 1e15,
            lo[1][0] * 1e15,
            g[0][0].min(g[0][1]),
            g[0][0].max(g[0][1]),
            g[1][0].min(g[1][1]),
            g[1][0].max(g[1][1])
        );
    }
    for (name, _, r, _) in &knobs {
        let s: Vec<String> = (0..TICKS)
            .map(|p| format!("φ{p} {}", show(r[p].0)))
            .collect();
        eprintln!("    {name}: {}", s.join(" | "));
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
#[ignore = "needs the ASAP7 SPICE tools"]
fn the_joint_margin_budget() {
    // each case: (phase share, amplitude share, label); every sign pattern
    // of each kind (bit n turns harmonic n's sign; the 3rd = bit 0), the
    // two kinds' patterns crossed when both are on
    const CASES: [(f64, f64, &str); 7] = [
        (0.5, 0.0, "phase alone"),
        (1.0, 0.0, "phase alone"),
        (0.17, 0.0, "phase alone"),
        (0.0, 0.27, "amplitude alone"),
        (0.17, 0.27, "both"),
        (0.15, 0.15, "both"),
        (0.2, 0.2, "both"),
    ];
    let pats = |x: f64| if x == 0.0 { 1u8 } else { 16 };
    let joint = |phase: f64, amp: f64, pflip: u8, aflip: u8| Error::Joint {
        set: bm::END_EFFECT,
        phase,
        amp,
        pflip,
        aflip,
    };
    let mut jobs: Vec<(f64, Option<Error>)> = Vec::new();
    for ramp in RAMPS {
        jobs.extend([
            (ramp, None),
            (ramp, Some(Error::None)),
            (ramp, Some(Error::Phase(3, 2.0))),
        ]);
        for (p, a, _) in CASES {
            for pf in 0..pats(p) {
                for af in 0..pats(a) {
                    jobs.push((ramp, Some(joint(p, a, pf, af))));
                }
            }
        }
    }
    let pts = bm::measure_jobs(&asap7::tools_dir(), MARGIN.as_ref(), &jobs).unwrap();
    eprintln!(
        "### every harmonic of END_EFFECT (#383's DERIVED) at once, every sign pattern; the worst pattern's ΔE/D rise × the 3rd's 2° cost (direct runs; {} jobs)",
        jobs.len()
    );
    eprintln!(
        "| phase share | amplitude share | case | patterns | worst, 10 MHz (pattern p/a) | worst, 1 MHz (pattern p/a) |"
    );
    eprintln!("|---|---|---|---|---|---|");
    let mut eq = Vec::new();
    for (p, a, label) in CASES {
        let mut cells = Vec::new();
        let mut wmax = f64::MIN;
        for ramp in RAMPS {
            let cost = bm::rise(&pts, ramp, Error::Phase(3, 2.0)).unwrap();
            let mut worst = (f64::MIN, 0, 0);
            for pf in 0..pats(p) {
                for af in 0..pats(a) {
                    let e = joint(p, a, pf, af);
                    let q = pts
                        .iter()
                        .find(|x| x.ramp == ramp && x.error == Some(e))
                        .unwrap();
                    let r = if q.outcome.functional() {
                        bm::rise(&pts, ramp, e).unwrap() / cost
                    } else {
                        f64::INFINITY
                    };
                    if r > worst.0 {
                        worst = (r, pf, af);
                    }
                }
            }
            wmax = wmax.max(worst.0);
            cells.push(format!("{:.2}× ({:04b}/{:04b})", worst.0, worst.1, worst.2));
        }
        eprintln!(
            "| {p} | {a} | {label} | {} | {} | {} |",
            pats(p) as usize * pats(a) as usize,
            cells[0],
            cells[1]
        );
        if p == a {
            eq.push((p, wmax));
        }
    }
    eprintln!(
        "### combined budget (the same share of every phase and amplitude margin at once, every sign pattern, both picks, measured; the old window, by #520's band, `bank_margins::joint_share`): {}",
        recant_spice::bank_margins::joint_share(&eq).map_or(
            "none of the shares measured".into(),
            |b| format!("{} at {:.3}×", b.0, b.1)
        )
    );
}
