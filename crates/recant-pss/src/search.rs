use crate::{
    Result,
    sizing::{self, BASE, Design},
};
use recant_lab::RetryScreen;
use std::{io::ErrorKind, path::Path};

pub struct Trial {
    pub design: Design,
    pub energies: [f64; 3],
    pub rank: usize,
}

impl Trial {
    pub fn worst(&self) -> f64 {
        self.energies.into_iter().fold(0., f64::max)
    }

    pub fn hot(&self) -> f64 {
        self.energies[2]
    }

    fn dominates(&self, other: &Self) -> bool {
        self.worst() <= other.worst()
            && self.hot() <= other.hot()
            && (self.worst() < other.worst() || self.hot() < other.hot())
    }

    pub fn json(&self) -> String {
        format!(
            r#"{{"design":{},"core_j":{:?},"front":{}}}"#,
            self.design.json(),
            self.energies,
            self.rank
        )
    }
}

fn blocked(lab: &RetryScreen, design: Design, run: &crate::Run) -> Result<bool> {
    let mut params = design.json();
    params["pdk"] = "gf180".into();
    params["circuit"] = run.kind.as_str().into();
    params["vdd_v"] = run.cell.vdd.into();
    params["f_clk_hz"] = run.cell.hz.into();
    for corner in crate::corners::CORNERS {
        params["corner"] = corner.name.into();
        params["temp_c"] = corner.temp.into();
        if lab
            .blocked(&params)
            .map_err(|e| format!("lab screening failed: {e:#}"))?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn screen(db: Option<&Path>, run: &crate::Run, weak: bool) -> Result<(Vec<Design>, usize)> {
    let default = run.root.join("lab.db");
    let path = db.unwrap_or(&default);
    let lab = match path.symlink_metadata() {
        Err(e) if db.is_none() && e.kind() == ErrorKind::NotFound => {
            eprintln!("No workspace lab.db found. Discovery will skip lab retry screening.");
            None
        }
        _ => Some(RetryScreen::open(path).map_err(|e| format!("lab screening failed: {e:#}"))?),
    };
    let choices = sizing::domain(weak);
    let count = choices.len();
    let mut allowed = Vec::with_capacity(count);
    for design in choices {
        if design.trough <= -150 && !design.shifted {
            continue;
        }
        if let Some(lab) = &lab
            && blocked(lab, design, run)?
        {
            if design == BASE {
                return Err("lab screening blocked baseline".into());
            }
            continue;
        }
        allowed.push(design);
    }
    let rejected = count - allowed.len();
    Ok((allowed, rejected))
}

pub fn select(pool: &mut Vec<Design>, tried: &[Trial], step: usize) -> Design {
    let seeds = [
        BASE,
        Design {
            trough: -20,
            ..BASE
        },
        Design {
            trough: -20,
            shifted: true,
            ..BASE
        },
        Design {
            trough: -150,
            shifted: true,
            ..BASE
        },
        Design { third: -80, ..BASE },
        Design { third: 80, ..BASE },
        Design {
            third: -80,
            trough: -20,
            shifted: true,
            ..BASE
        },
        Design { pass: 400, ..BASE },
        Design { pass: 280, ..BASE },
        Design { pass: 700, ..BASE },
        Design {
            keeper: 350,
            ..BASE
        },
        Design {
            keeper: 420,
            ..BASE
        },
        Design {
            length: 600,
            ..BASE
        },
        Design {
            length: 1500,
            ..BASE
        },
    ];
    let seed = seeds
        .get(step)
        .and_then(|d| pool.iter().position(|p| p == d));
    let sample = |i: usize| ((i as u64 * 2654435761) % pool.len() as u64) as usize;
    let index = seed
        .or_else(|| {
            if step.is_multiple_of(3) {
                return None;
            }
            let best = tried.iter().min_by(|a, b| {
                if step.is_multiple_of(2) {
                    a.worst()
                        .total_cmp(&b.worst())
                        .then(a.hot().total_cmp(&b.hot()))
                } else {
                    a.hot()
                        .total_cmp(&b.hot())
                        .then(a.worst().total_cmp(&b.worst()))
                }
            })?;
            let neighbors: Vec<_> = pool
                .iter()
                .enumerate()
                .filter(|(_, d)| {
                    d.coordinates()
                        .into_iter()
                        .zip(best.design.coordinates())
                        .filter(|(a, b)| a != b)
                        .count()
                        == 1
                })
                .map(|(i, _)| i)
                .collect();
            (!neighbors.is_empty()).then(|| neighbors[sample(step) % neighbors.len()])
        })
        .unwrap_or_else(|| sample(step));
    pool.swap_remove(index)
}

pub fn rank(trials: &mut [Trial]) {
    trials.sort_by(|a, b| {
        a.worst()
            .total_cmp(&b.worst())
            .then(a.hot().total_cmp(&b.hot()))
    });
    for i in 0..trials.len() {
        let rank = trials[..i]
            .iter()
            .filter(|a| a.dominates(&trials[i]))
            .map(|a| a.rank)
            .max()
            .unwrap_or(0);
        trials[i].rank = rank + 1;
    }
    trials.sort_by_key(|t| t.rank);
}

pub fn finalists(trials: &[Trial], top: usize) -> Vec<&Trial> {
    let mut selected: Vec<_> = trials
        .iter()
        .filter(|t| t.design != BASE)
        .take(top)
        .collect();
    for shifted in [false, true] {
        for shaped in [false, true] {
            if let Some(best) = trials
                .iter()
                .find(|t| t.design.shifted == shifted && (t.design.third != 0) == shaped)
                && best.design != BASE
                && !selected.iter().any(|t| t.design == best.design)
            {
                selected.push(best);
            }
        }
    }
    selected
}
