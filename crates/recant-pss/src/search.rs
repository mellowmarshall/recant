use crate::{
    Result,
    sizing::{self, BASE, Design},
};
use recant_lab::RetryScreen;
use std::{fs::File, io::ErrorKind, path::Path};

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

pub(crate) fn blocked(
    lab: &RetryScreen,
    design: Design,
    kind: &str,
    cell: &crate::Circuit,
) -> Result<bool> {
    let mut params = design.json();
    params["pdk"] = "gf180".into();
    params["circuit"] = kind.into();
    params["vdd_v"] = cell.vdd.into();
    params["f_clk_hz"] = cell.hz.into();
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

pub(crate) fn verify_clean_cold_dir(root: &Path) -> Result<()> {
    for name in ["lab_runs.jsonl", "lab_cards.jsonl", "lab_edges.jsonl"] {
        let mirror = root.join(name);
        match mirror.symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Ok(meta)
                if meta.is_file()
                    && meta.len() == 0
                    && std::fs::metadata(&mirror).is_ok_and(|m| m.is_file() && m.len() == 0)
                    && File::open(&mirror).is_ok() =>
            {
                continue;
            }
            _ => {
                return Err(format!(
                    "lab screening failed: lab.db missing and {name} is populated or unreadable, run recant-lab rebuild"
                ));
            }
        }
    }
    for sidecar in ["lab.db-wal", "lab.db-shm", "lab.db-journal"] {
        match root.join(sidecar).symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            _ => {
                return Err(format!(
                    "lab screening failed: lab.db missing with orphaned {sidecar}, run recant-lab rebuild"
                ));
            }
        }
    }
    let cards = root.join("cards");
    match cards.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Ok(meta) if meta.is_dir() => {
            let entries = std::fs::read_dir(&cards).map_err(|_| {
                "lab screening failed: lab.db missing with unreadable cards/, run recant-lab rebuild"
            })?;
            for entry in entries {
                let p = entry
                    .map_err(|_| {
                        "lab screening failed: lab.db missing with unreadable cards/, run recant-lab rebuild"
                    })?
                    .path();
                if p.extension().is_some_and(|e| e == "json") {
                    return Err(
                        "lab screening failed: lab.db missing with populated cards/*.json, run recant-lab rebuild"
                            .into(),
                    );
                }
            }
            Ok(())
        }
        _ => Err(
            "lab screening failed: lab.db missing with invalid cards/, run recant-lab rebuild"
                .into(),
        ),
    }
}

fn missing_lab_notice(root: &Path) -> Result<&'static str> {
    verify_clean_cold_dir(root)?;
    Ok("No workspace lab.db found. Proceeding without lab retry screening.")
}

pub(crate) fn retry_screen(db: Option<&Path>, root: &Path) -> Result<Option<RetryScreen>> {
    let default = root.join("lab.db");
    let path = db.unwrap_or(&default);
    let lab = match path.symlink_metadata() {
        Err(e) if db.is_none() && e.kind() == ErrorKind::NotFound => {
            eprintln!("{}", missing_lab_notice(root)?);
            None
        }
        _ => Some(RetryScreen::open(path).map_err(|e| format!("lab screening failed: {e:#}"))?),
    };
    Ok(lab)
}

pub fn screen(db: Option<&Path>, run: &crate::Run, weak: bool) -> Result<(Vec<Design>, usize)> {
    let lab = retry_screen(db, &run.root)?;
    let choices = sizing::domain(weak);
    let count = choices.len();
    let mut allowed = Vec::with_capacity(count);
    for design in choices {
        if design.trough <= -150 && !design.shifted {
            continue;
        }
        if let Some(lab) = &lab
            && blocked(lab, design, &run.kind, &run.cell)?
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

#[test]
fn only_absent_or_empty_mirrors_permit_skipping_screening() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let run = crate::parse(
        [root.to_str().unwrap(), "xor"]
            .map(String::from)
            .into_iter(),
    )
    .unwrap();
    let notice = "No workspace lab.db found. Proceeding without lab retry screening.";
    assert_eq!(missing_lab_notice(root).unwrap(), notice);
    for name in ["lab_runs.jsonl", "lab_cards.jsonl", "lab_edges.jsonl"] {
        let mirror = root.join(name);
        fs::write(&mirror, b"{}\n").unwrap();
        let error = screen(None, &run, false).unwrap_err();
        assert!(error.contains(name) && error.contains("recant-lab rebuild"));
        fs::remove_file(&mirror).unwrap();
        fs::create_dir(&mirror).unwrap();
        assert!(screen(None, &run, false).is_err());
        fs::remove_dir(&mirror).unwrap();
        fs::write(&mirror, "").unwrap();
        assert_eq!(missing_lab_notice(root).unwrap(), notice);
    }
    for sidecar in ["lab.db-wal", "lab.db-shm", "lab.db-journal"] {
        let path = root.join(sidecar);
        fs::write(&path, b"").unwrap();
        let error = screen(None, &run, false).unwrap_err();
        assert!(error.contains(sidecar) && error.contains("recant-lab rebuild"));
        fs::remove_file(&path).unwrap();
    }
    let cards = root.join("cards");
    fs::create_dir(&cards).unwrap();
    assert_eq!(missing_lab_notice(root).unwrap(), notice);
    let card = cards.join("D-1.json");
    fs::write(&card, b"{}\n").unwrap();
    let error = screen(None, &run, false).unwrap_err();
    assert!(error.contains("cards/*.json") && error.contains("recant-lab rebuild"));
    fs::remove_file(&card).unwrap();
    fs::remove_dir(&cards).unwrap();
}

#[cfg(unix)]
#[test]
fn unreadable_empty_mirror_prevents_skipping_screening() {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    if root.metadata().unwrap().uid() == 0 {
        return;
    }
    for name in ["lab_runs.jsonl", "lab_cards.jsonl"] {
        let mirror = root.join(name);
        fs::write(&mirror, "").unwrap();
        fs::set_permissions(&mirror, Permissions::from_mode(0o000)).unwrap();
        assert_eq!(
            File::open(&mirror).unwrap_err().kind(),
            ErrorKind::PermissionDenied
        );
        let error = missing_lab_notice(root).unwrap_err();
        assert!(error.contains(name) && error.contains("recant-lab rebuild"));
        fs::remove_file(mirror).unwrap();
    }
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
