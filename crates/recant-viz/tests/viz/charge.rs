//! View 7: every cell of the charge map checked against a fresh run of
//! the same committed program on the emulator, made here without the
//! crate's trace code, and the view's refusals.

use std::collections::BTreeMap;

use recant_backend::exec::Outcome;
use recant_emu::machine::{Dir, Machine, NULL_ZERO, PEAK};
use recant_viz::charge_run::{ChargeRun, PROGRAMS, Source};
use recant_viz::charge_view::svg;

use crate::expect::{self, Expect};
use crate::xml::{El, parse};

/// A register's state code at one step: 0 word 0, 1 live, 2 peak, 3 NullZero.
fn code(m: &Machine, r: usize) -> usize {
    match m.park[r] {
        PEAK => 2,
        NULL_ZERO => 3,
        _ if r == 0 || m.regs[r] == 0 => 0,
        _ => 1,
    }
}

const NAMES: [&str; 4] = ["zero", "live", "peak", "nullzero"];

/// One run's codes per step, and its end store.
fn run(p: &recant_backend::Compiled, m: Machine) -> (Vec<Vec<usize>>, Vec<u32>) {
    let mut steps = Vec::new();
    let out = p.run_seen(m, 1_000_000, |m| {
        steps.push((0..m.regs.len()).map(|r| code(m, r)).collect())
    });
    match out {
        Outcome::Done(store) => (steps, store),
        o => panic!("{o:?}"),
    }
}

/// The program's forward and backward codes, compiled and run here.
fn fresh(src: &Source) -> [Vec<Vec<usize>>; 2] {
    let ast = recant_syntax::parse(src.text).unwrap();
    let m = recant_mir::lower::lower(&ast).unwrap();
    let c = recant_mir::wf::check(&m).unwrap();
    let line = &recant_syntax::runs::runs(src.text).unwrap()[0];
    let msize = (line.start.len() - m.vars.len()) as u32;
    let p = recant_backend::compile_mem(&c, msize).unwrap();
    let (fwd, end) = run(&p, p.load(&line.start, Dir::Forward));
    let (bwd, back) = run(&p, p.load(&end, Dir::Backward));
    assert_eq!(
        back, line.start,
        "{}: the backward run gives back the start",
        src.key
    );
    [fwd, bwd]
}

/// A cell's wanted state and counts.
type Cell = (usize, [usize; 4]);

/// Every datum the map of `src` must carry, and each cell's state.
fn want(src: &Source, columns: usize) -> (Expect, BTreeMap<expect::Key, Cell>, usize) {
    let runs = fresh(src);
    let regs = runs[0][0].len();
    let longest = runs[0].len().max(runs[1].len());
    let bin = longest.div_ceil(columns).max(1);
    let charged: Vec<usize> = (0..regs)
        .filter(|r| runs.iter().flatten().any(|s| s[*r] != 0))
        .collect();
    let (mut e, mut cells) = (Expect::new(), BTreeMap::new());
    for (dir, steps) in ["forward", "backward"].iter().zip(&runs) {
        for r in &charged {
            for (col, chunk) in steps.chunks(bin).enumerate() {
                let mut c = [0; 4];
                for s in chunk {
                    c[s[*r]] += 1;
                }
                let state = match c {
                    [_, _, _, n] if n > 0 => 3,
                    [_, _, p, _] if p > 0 => 2,
                    [z, l, _, _] => usize::from(l >= z),
                };
                let key = (format!("{dir} r{r}"), col);
                e.insert(key.clone(), c[state] as f64);
                cells.insert(key, (state, c));
            }
        }
    }
    let all = || runs.iter().flatten();
    let peak = |k: &dyn Fn(usize) -> bool| {
        all()
            .map(|s| s.iter().filter(|c| k(**c)).count())
            .max()
            .unwrap()
    };
    let end_zero = runs[1].last().unwrap().iter().filter(|c| **c == 0).count();
    for (name, v) in [
        ("forward_steps", runs[0].len()),
        ("backward_steps", runs[1].len()),
        ("peak_live", peak(&|c| c == 1)),
        ("peak_parked", peak(&|c| c >= 2)),
        ("end_zero", end_zero),
    ] {
        e.insert((name.to_string(), 0), v as f64);
    }
    (e, cells, bin)
}

/// `svg` is the map of `src` at `columns`: every datum's value, and each
/// cell's state and counts, as the fresh run gives.
pub fn check_svg(svg: &El, src: &Source, columns: usize) -> Expect {
    let (e, cells, bin) = want(src, columns);
    expect::check(svg, &e);
    assert_eq!(svg.attr("data-bin"), Some(bin.to_string().as_str()));
    assert_eq!(svg.attr("data-path"), Some(src.path));
    let mut seen = 0;
    for r in svg.find("rect") {
        let (Some(series), Some(i)) = (r.attr("data-series"), r.attr("data-index")) else {
            continue;
        };
        let (state, c) = cells[&(series.to_string(), i.parse().unwrap())];
        assert_eq!(r.attr("data-state"), Some(NAMES[state]), "{series} {i}");
        assert_eq!(r.attr("class").unwrap(), format!("k{state}"));
        let steps = c.map(|v| v.to_string()).join(" ");
        assert_eq!(r.attr("data-steps"), Some(steps.as_str()), "{series} {i}");
        seen += 1;
    }
    assert_eq!(seen, cells.len());
    e
}

#[test]
fn every_cell_is_the_emulator_state_of_a_fresh_run() {
    for (src, columns) in PROGRAMS.iter().flat_map(|p| [(p, 64), (p, 7)]) {
        let run = ChargeRun::of(src).unwrap();
        let text = svg(&run, columns).unwrap();
        let root = parse(&text).unwrap();
        assert_eq!(root.attr("data-view"), Some("charge"));
        let e = check_svg(&root, src, columns);
        let get = |k: &str| e[&(k.to_string(), 0)];
        assert!(get("peak_live") > 0.0, "{}", src.key);
        assert!(get("peak_parked") > 0.0, "{}: a park", src.key);
        assert_eq!(get("forward_steps"), run.forward.len() as f64);
    }
}

#[test]
fn the_programs_show_every_state() {
    let mut states = std::collections::BTreeSet::new();
    for src in &PROGRAMS {
        let root = parse(&svg(&ChargeRun::of(src).unwrap(), 64).unwrap()).unwrap();
        states.extend(
            root.find("rect")
                .iter()
                .filter_map(|r| r.attr("data-state"))
                .map(String::from),
        );
    }
    assert_eq!(states.len(), 4, "{states:?}");
    let pid = ChargeRun::of(&PROGRAMS[0]).unwrap();
    assert!(pid.forward.len() > 10_000, "{}", pid.forward.len());
    let parked = pid.homes.iter().position(|h| h.as_deref() == Some("g__ki"));
    assert!(parked.is_some());
}

#[test]
fn the_map_refuses_a_broken_run() {
    let good = ChargeRun::of(&PROGRAMS[1]).unwrap();
    let mut empty = good.clone();
    empty.backward.clear();
    assert!(svg(&empty, 8).is_err());
    let mut short = good.clone();
    short.forward[3].pop();
    assert!(svg(&short, 8).is_err());
    let mut dark = good.clone();
    for s in dark.forward.iter_mut().chain(dark.backward.iter_mut()) {
        s.iter_mut()
            .for_each(|c| *c = recant_viz::charge_run::Charge::Zero);
    }
    assert!(svg(&dark, 8).is_err());
    let bad = Source {
        text: "a\nprocedure main\n  a += 1\n// run: [1] -> [5]\n",
        ..PROGRAMS[1]
    };
    assert!(ChargeRun::of(&bad).is_err());
}
