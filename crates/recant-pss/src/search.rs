use crate::{
    Result,
    sizing::{self, BASE, Design},
};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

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

pub fn screen(db: &Path, weak: bool) -> Result<(Vec<Design>, usize)> {
    let choices = sizing::domain(weak);
    let mut p = Command::new("python3")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/spice/resonant/screen.py"))
        .arg(db)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let params = choices
        .iter()
        .map(|d| d.json())
        .collect::<Vec<_>>()
        .join(",");
    let sent = write!(p.stdin.take().unwrap(), "[{params}]");
    let output = p.wait_with_output().map_err(|e| e.to_string())?;
    let flags = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    if sent.is_err()
        || !output.status.success()
        || flags.lines().count() != choices.len()
        || flags.lines().any(|s| !matches!(s, "0" | "1"))
    {
        return Err("lab screening failed".into());
    }
    let count = choices.len();
    let allowed: Vec<_> = choices
        .into_iter()
        .zip(flags.lines())
        .filter_map(|(d, f)| (f == "0").then_some(d))
        .collect();
    let blocked = count - allowed.len();
    if !allowed.contains(&BASE) || allowed.iter().any(|d| d.trough <= -150 && !d.shifted) {
        return Err("invalid lab screen or blocked baseline".into());
    }
    Ok((allowed, blocked))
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
