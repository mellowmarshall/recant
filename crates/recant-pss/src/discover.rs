use crate::{
    Result, Run,
    circuit::Circuit,
    corners::{Bank, CORNERS},
    deck, parity, reference,
    search::{self, Trial},
    shooting,
    sizing::{BASE, Design},
};
use std::{path::PathBuf, time::Instant};

#[doc = "A sequential three-corner search, including a live baseline and finalist replays."]
pub struct Discovery {
    #[doc = "Directory containing ngspice 45.2 and the pinned GF180 files."]
    pub workspace: PathBuf,
    #[doc = "Read-only database. If omitted, use the workspace lab.db when present."]
    pub lab: Option<PathBuf>,
    #[doc = "Public cell name or a supported extracted deck kind."]
    pub circuit: String,
    #[doc = "Optional extracted SPICE deck in the simulator's reference format."]
    pub deck: Option<PathBuf>,
    #[doc = "Number of distinct proposals, including the sine baseline."]
    pub budget: usize,
    #[doc = "Global finalists to verify, in addition to the best of each waveform and rail class."]
    pub top: usize,
    #[doc = "Screening steps per cycle. Verification refines the grid for small cells."]
    pub steps: usize,
    #[doc = "Voltage intervals per 2 V of BSIM table span."]
    pub intervals: usize,
}

pub fn cli(mut args: impl Iterator<Item = String>) -> Result<String> {
    let workspace = PathBuf::from(args.next().ok_or("expected workspace")?);
    let circuit = args.next().ok_or("expected circuit")?;
    let mut job = Discovery {
        lab: None,
        workspace,
        circuit,
        deck: None,
        budget: 64,
        top: 4,
        steps: 192,
        intervals: 48,
    };
    while let Some(key) = args.next() {
        let value = args
            .next()
            .ok_or_else(|| format!("missing value for {key}"))?;
        let number = || value.parse().map_err(|_| format!("bad {key}"));
        match key.as_str() {
            "--lab" if job.lab.is_none() => job.lab = Some(value.into()),
            "--lab-root" if job.lab.is_none() => {
                job.lab = Some(PathBuf::from(value).join("lab.db"))
            }
            "--lab" | "--lab-root" => return Err("specify only one lab database".into()),
            "--deck" => job.deck = Some(value.into()),
            "--budget" => job.budget = number()?,
            "--top" => job.top = number()?,
            "--steps" => job.steps = number()?,
            "--intervals" => job.intervals = number()?,
            _ => return Err(format!("unknown option {key}")),
        }
    }
    discover(&job)
}

pub(crate) fn margin(c: &Circuit, trace: &[Vec<f64>]) -> Result<f64> {
    if parity::bits(c, trace)? == 0 {
        return Err("missing logic checks".into());
    }
    let steps = trace.len() / c.orbit;
    let mut worst = 0_f64;
    for bit in &c.bits {
        for cycle in 0..c.orbit {
            let row = &trace[cycle * steps + (bit.phase + 1) * steps / 4 - 1];
            let one = bit.values[cycle % bit.values.len()];
            let high = row[bit.pair[one]];
            let low = row[bit.pair[1 - one]];
            worst = worst.max((high - c.vdd).abs()).max(low.abs());
        }
    }
    if worst > 0.2 * c.vdd {
        return Err(format!("rail deviation {worst} V"));
    }
    Ok(worst)
}

pub(crate) fn measure(o: &mut Run, bank: &Bank, live: bool) -> Result<([f64; 3], String)> {
    let mut values = [0.; 3];
    let mut rows = Vec::new();
    for (i, corner) in CORNERS.into_iter().enumerate() {
        o.corner = Some(corner);
        let start = Instant::now();
        let context = |e: String| format!("{}: {e}", corner.name);
        let r = shooting::solve(&o.cell, &bank.tables[i], o.steps).map_err(context)?;
        let solve = start.elapsed().as_secs_f64();
        let rail = margin(&o.cell, &r.trace).map_err(context)?;
        values[i] = r.ledger.core;
        if live {
            let (raw, t) = deck::simulate(o).map_err(context)?;
            let g = reference::measure(o, &raw, t).map_err(context)?;
            let live_rail = margin(&o.cell, &g.trace).map_err(context)?;
            let p = parity::compare(o, &r, &g).map_err(context)?;
            if p.core_pct.abs() > 0.5 {
                return Err(format!("{} core error {}%", corner.name, p.core_pct));
            }
            values[i] = g.ledger.core;
            let bits = o.cell.bits.len() * o.cell.orbit;
            let details = crate::report::json(o, &r, 0., solve, bits, Some((&g, &p)));
            rows.push(format!(r#"{{"corner":"{}","temp_c":{},"rail_deviation_v":{rail},"spice_rail_deviation_v":{live_rail},"spice_tellegen_pct":{},"result":{details}}}"#,corner.name,corner.temp,g.ledger.tellegen()));
        }
    }
    Ok((values, rows.join(",")))
}

fn prepare(job: &Discovery) -> Result<Run> {
    if !(2..=2048).contains(&job.budget) || !(1..=64).contains(&job.top) || job.top >= job.budget {
        return Err("expected 2..2048 proposals and 1..64 finalists below budget".into());
    }
    if !(64..=2048).contains(&job.steps)
        || !job.steps.is_multiple_of(4)
        || !(12..=80).contains(&job.intervals)
    {
        return Err("expected 64..2048 steps in multiples of four and 12..80 intervals".into());
    }
    let root = job.workspace.canonicalize().map_err(|e| e.to_string())?;
    if root
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .any(u8::is_ascii_whitespace)
    {
        return Err("SPICE workspace must not contain spaces".into());
    }
    let cell = match (job.circuit.as_str(), job.deck.as_deref()) {
        ("external", Some(path)) => crate::external::read(path)?,
        (kind, Some(path)) => crate::pex::extracted(kind, path, 0.)?,
        ("fredkin", None) => crate::circuit::fredkin(&[5], false),
        ("xor" | "weak", None) => crate::circuit::xor(0., job.circuit == "weak"),
        _ => return Err("expected fredkin, xor, weak or external with --deck".into()),
    };
    Ok(Run {
        root,
        kind: job.circuit.clone(),
        steps: job.steps,
        cycles: 2 * cell.orbit,
        cell,
        corner: None,
        expanded: false,
        live: true,
        cold: false,
        intervals: job.intervals,
        asta: None,
    })
}

#[doc = "Optimize maximum and FF energy. Return JSON with fast trials and independently verified designs."]
pub fn discover(job: &Discovery) -> Result<String> {
    let start = Instant::now();
    let mut o = prepare(job)?;
    let base = o.cell.clone();
    let weak = base.mos.iter().any(|m| m.weak);
    let (mut pool, blocked) = search::screen(job.lab.as_deref(), &o, weak)?;
    if pool.len() < job.budget {
        return Err("budget exceeds eligible domain".into());
    }
    let mut bank = Bank::default();
    let mut trials = Vec::new();
    let mut failed = Vec::new();
    let mut search_s = 0.;
    for step in 0..job.budget {
        let before = Instant::now();
        let design = search::select(&mut pool, &trials, step);
        o.cell = design.circuit(&base)?;
        search_s += before.elapsed().as_secs_f64();
        bank.bind(&o.root, &mut o.cell, job.intervals)?;
        let before = Instant::now();
        match measure(&mut o, &bank, false) {
            Ok((energies, _)) => trials.push(Trial {
                design,
                energies,
                rank: 0,
            }),
            Err(err) if design != BASE => {
                eprintln!("screen rejected {design:?}: {err}");
                failed.push(design.json().to_string());
            }
            Err(err) => return Err(format!("baseline: {err}")),
        }
        search_s += before.elapsed().as_secs_f64();
        if (step + 1) % 10 == 0 {
            eprintln!("screened {} of {} in {search_s:.3} s", step + 1, job.budget);
        }
    }
    search::rank(&mut trials);
    let screened_s = start.elapsed().as_secs_f64();
    let mut verified = Vec::new();
    let mut rejected = Vec::new();
    o.steps = job.steps.max(if base.orbit > 3 {
        192
    } else if weak {
        1152
    } else {
        576
    });
    let mut verify = |design: Design| {
        o.cell = design.circuit(&base)?;
        bank.bind(&o.root, &mut o.cell, job.intervals)?;
        measure(&mut o, &bank, true)
    };
    let (baseline, control) = verify(BASE).map_err(|e| format!("live baseline: {e}"))?;
    let worst = baseline.into_iter().fold(0., f64::max);
    for t in search::finalists(&trials, job.top) {
        match verify(t.design) {
            Ok((energies, rows)) => {
                let e = energies.into_iter().fold(0., f64::max);
                let win = e < worst && energies[2] < baseline[2];
                verified.push(format!(
                    r#"{{"trial":{},"core_j":{energies:?},"improves_both":{win},"live":[{rows}]}}"#,
                    t.json()
                ));
                eprintln!("verified {:?}, improves both: {win}", t.design);
            }
            Err(err) => {
                eprintln!("verification rejected {:?}: {err}", t.design);
                rejected.push(t.json());
            }
        }
    }
    let all = trials.iter().map(Trial::json).collect::<Vec<_>>().join(",");
    Ok(format!(
        r#"{{"circuit":"{}","external":{},"corners":["TT","SS","FF"],"steps":{},"intervals":{},"corner_intervals":{:?},"budget":{},"lab_blocked":{blocked},"search_s":{search_s},"setup_s":{},"total_s":{},"screened":[{all}],"screen_failed":[{}],"baseline":[{control}],"verified":[{}],"rejected":[{}]}}"#,
        job.circuit,
        job.deck.is_some(),
        job.steps,
        job.intervals,
        crate::corners::resolution(job.intervals, weak),
        job.budget,
        screened_s - search_s,
        start.elapsed().as_secs_f64(),
        failed.join(","),
        verified.join(","),
        rejected.join(",")
    ))
}

#[cfg(test)]
mod tests;
