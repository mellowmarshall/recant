use crate::bank_slow_block_symtree_g2_rule::{
    Integrity, is_judged_passive_seam, seg_len, seg_seam,
};
use recant_spice::bank::Design;
use recant_spice::bank_ballast::FinBallast;
use recant_spice::bank_cosim_rot::{covers_slices, segment_chain};
use recant_spice::bank_relock::Law;
use recant_spice::bank_slow::{SLOW, Slow};
use recant_spice::bank_slow_block::{self as sb, Looped, worst};
use std::path::{Path, PathBuf};

pub(crate) const LOOP: Slow = Slow {
    m: 32,
    step: 0.05,
    p: 1.5,
    ..SLOW
};

pub(crate) const LAW: Law = Law {
    scaled: true,
    ff: None,
    turn: true,
    env: true,
};

pub(crate) const CM: f64 = 100e-15;

pub(crate) const MISSING_UPDATE: &str = "an update is missing";

pub(crate) const PLAN: usize = 2048;

pub(crate) const GIB: f64 = (1u64 << 30) as f64;

pub(crate) fn fj(x: f64) -> f64 {
    x * 1e15
}

pub(crate) fn segments_with(d: &Design, r: &Looped, fb: Option<&FinBallast>) -> Vec<String> {
    eprintln!(
        "| segment | wall s | s / cycle | peak MiB | points | read | .ic jump bank / block V | seam amp (Δ/ref) / deg (Δ/ref) |"
    );
    eprintln!("|---|---|---|---|---|---|---|---|");
    let mut fails = Vec::new();
    for (i, s) in r.segments.iter().enumerate() {
        let m = s.meta;
        let len = seg_len(r, i);
        let j = s.jump.map_or("—".into(), |j| {
            format!("{:.2e} / {:.2e}", j.bank, j.block)
        });
        let sm = seg_seam(d, r, i).map(|(_, x)| x);
        let txt = sm.map_or("—".into(), |x| {
            format!(
                "{:.2}x ({:.4}/{:.4}) / {:.2}x ({:.3}°/{:.3}°)",
                x.amp_ratio, x.amp.0, x.amp.1, x.deg_ratio, x.deg.0, x.deg.1
            )
        });
        eprintln!(
            "| {}–{} | {:.1} | {:.2} | {:.1} | {} | {} | {j} | {txt} |",
            s.first,
            s.first + len.saturating_sub(1),
            m.wall,
            m.wall / len.max(1) as f64,
            m.peak as f64 / f64::from(1 << 20),
            m.points,
            s.cached
        );
        if s.jump
            .is_some_and(|j| j.bank > Integrity::MAX_JUMP || j.block > Integrity::MAX_JUMP)
        {
            fails.push(format!("the restart at {} jumped: {:?}", s.first, s.jump));
        }
        if is_judged_passive_seam(r, i, fb) {
            match sm {
                Some(x)
                    if x.amp_ratio <= Integrity::MAX_SEAM && x.deg_ratio <= Integrity::MAX_SEAM => {
                }
                x => fails.push(format!("passive restart at {} stepped: {x:?}", s.first)),
            }
        }
    }
    fails
}

pub(crate) fn whole(r: &Looped, cycles: usize) -> Vec<String> {
    let mut fails = Vec::new();
    for (ph, c) in r.cycles.iter().enumerate() {
        if c.len() != cycles || c.iter().any(|y| !y.co.band.is_finite()) {
            fails.push(format!("φ{ph}: {} cycles", c.len()));
        }
    }
    if r.drives.iter().any(|x| x.len() != 1 + cycles / LOOP.m) {
        fails.push(MISSING_UPDATE.into());
    }
    fails
}

pub(crate) fn harmonics(d: &Design, r: &Looped) -> Vec<(sb::Worst, f64, f64)> {
    r.cycles
        .iter()
        .map(|c| {
            let w = worst(d, c);
            let worst_res = c
                .iter()
                .map(|y| y.co.residual().abs() / y.co.delivered)
                .fold(0.0, f64::max);
            let del: f64 = c.iter().map(|y| y.co.delivered).sum();
            let res: f64 = c.iter().map(|y| y.co.residual()).sum();
            (w, worst_res, res / del)
        })
        .collect()
}

pub(crate) fn ballast_checks(r: &Looped, fb: &FinBallast, cycles: usize) -> Vec<String> {
    let mut fails = Vec::new();
    for s in &r.segments {
        if let Some(j) = s.jump.filter(|j| j.ballast > Integrity::MAX_JUMP) {
            fails.push(format!(
                "the ballast's restart at {} jumped {:e}",
                s.first, j.ballast
            ));
        }
    }
    if r.ballast.len() != 8 || r.ballast.iter().any(|c| c.len() != cycles) {
        fails.push("a ballast cycle is missing".into());
    }
    for (ph, cs) in r.ballast.iter().enumerate() {
        let mut quiet = vec![Vec::new(); cycles / 16];
        for (i, y) in cs.iter().enumerate() {
            if !(y.gate.is_finite() && y.gate >= 0.0) {
                fails.push(format!("φ{ph} cycle {i}: gate {:e}", y.gate));
            }
            if fb.toggles(i as i64 + i64::from(ph < 2)) == 0 {
                quiet[i / 16].push(y.gate);
            }
        }
        let means: Vec<f64> = quiet
            .iter()
            .filter(|q| !q.is_empty())
            .map(|q| q.iter().sum::<f64>() / q.len() as f64)
            .collect();
        for w in means.windows(2) {
            let tol = 2.0e-16_f64.max(0.5 * w[0].max(w[1]));
            if (w[1] - w[0]).abs() > tol {
                fails.push(format!(
                    "φ{ph}: quiet gate energy moved across a restart ({:.3} → {:.3} fJ, tol {:.3} fJ)",
                    fj(w[0]),
                    fj(w[1]),
                    fj(tol)
                ));
            }
        }
    }
    fails
}

pub(crate) fn fets(deck: &str) -> usize {
    deck.lines()
        .map(|l| l.trim_start().to_ascii_lowercase())
        .filter(|l| !l.starts_with('*') && !l.starts_with('.'))
        .filter(|l| {
            l.split_whitespace()
                .any(|t| t.starts_with("nmos") || t.starts_with("pmos"))
        })
        .count()
}

fn canonical_or_ancestor(p: &Path) -> PathBuf {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap().join(p)
    };
    let mut norm = PathBuf::new();
    for c in abs.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                norm.pop();
            }
            other => norm.push(other.as_os_str()),
        }
    }
    let mut cur = norm.as_path();
    let mut tail = Vec::new();
    while !cur.exists() {
        let Some(name) = cur.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        cur = parent;
    }
    let mut base = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    for part in tail.into_iter().rev() {
        base.push(part);
    }
    base
}

pub(crate) fn copy_missing(from: &Path, to: &Path) {
    if from.is_dir() {
        let src = std::fs::canonicalize(from).unwrap();
        let dst = canonical_or_ancestor(to);
        assert!(
            !dst.starts_with(&src),
            "copy_missing destination `{}` is inside source `{}`",
            to.display(),
            from.display()
        );
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let p = e.unwrap().path();
            copy_missing(&p, &to.join(p.file_name().unwrap()));
        }
    } else if !to.exists() {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::copy(from, to).unwrap();
    }
}

pub(crate) fn rot_logic(r: &Looped) -> bool {
    let c = segment_chain(0, PLAN).unwrap();
    r.segments.iter().all(|s| {
        s.logic.as_ref().is_some_and(|g| {
            let n: Vec<String> = g.units.iter().map(|u| u.name.clone()).collect();
            covers_slices(&c, &n)
        })
    })
}
