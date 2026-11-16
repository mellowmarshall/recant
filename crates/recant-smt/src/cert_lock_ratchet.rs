//! The ratchet of the certificates lock ([`crate::cert_lock`]), as
//! `energy.lock`'s (recant-cli's `energy_lock`): against the lock of the
//! PR's base, a certificate row may be added, or go to proved, freely. A
//! **drop** needs a declared line in the PR body: a row of the base that
//! was proved and is now another status, or a row of the base that the
//! lock no longer has. The lines are in the body's
//! `## Certificate Intent` section:
//!
//! ```text
//! ## Certificate Intent
//! - DROP cert TEST CLAIM TARGET NAME (why)
//! ```
//!
//! NAME may hold spaces; a line covers every ordinal of its (test, claim,
//! target, name). Every such section of the body counts, and a fenced
//! block in it (an example) never does. Each declared line must cover a
//! drop, and give a reason of at least [`MIN_WHY`] characters. It is not
//! `## Contract Intent`, whose names the playbook fixes (as for
//! `## Energy Intent`).

use crate::cert_lock::{Lock, Status};
use std::collections::BTreeMap;

/// The body section of the declared drops.
pub const SECTION: &str = "## Certificate Intent";

/// The shortest reason a declared line may give.
pub const MIN_WHY: usize = 5;

/// A row's place: test, claim, target, name.
pub type Group = (String, String, String, String);

/// A drop the ratchet needs a declared line for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    /// The row's test, claim, target and name.
    pub group: Group,
    /// What happened to it.
    pub what: String,
}

/// The drops from `base` to `head` (module doc).
pub fn drops(base: &Lock, head: &Lock) -> Vec<Dropped> {
    let key = |r: &crate::cert_lock::CertRow| {
        let (t, c, g, n) = r.group();
        (
            (t.to_string(), c.to_string(), g.to_string(), n.to_string()),
            r.ordinal,
        )
    };
    let now: BTreeMap<_, Status> = head.certs.iter().map(|r| (key(r), r.status)).collect();
    let mut out = Vec::new();
    for r in base.certs.iter().filter(|r| r.status == Status::Proved) {
        let (group, n) = key(r);
        let what = match now.get(&(group.clone(), n)) {
            None => format!("row {n} was proved and is no longer in the lock"),
            Some(Status::Proved) => continue,
            Some(s) => format!("row {n} was proved and is now {}", s.word()),
        };
        out.push(Dropped { group, what });
    }
    out
}

/// The declared lines of `body`'s [`SECTION`]s (each group and its
/// reason), and the lines in them that are not one.
pub fn declared(body: &str) -> (Vec<(Group, String)>, Vec<String>) {
    let (mut ok, mut bad) = (Vec::new(), Vec::new());
    let (mut inside, mut fenced) = (false, false);
    for line in body.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if line.starts_with('#') {
            inside = line == SECTION;
            continue;
        }
        if !inside || line.is_empty() || line.starts_with("<!--") {
            continue;
        }
        let item = line
            .strip_prefix("- DROP cert ")
            .and_then(|r| r.strip_suffix(')'))
            .and_then(|r| r.rsplit_once(" ("))
            .and_then(|(item, why)| {
                let mut f = item.splitn(4, ' ');
                let g = (f.next()?, f.next()?, f.next()?, f.next()?);
                Some((g, why.trim()))
            });
        match item {
            Some(((t, c, g, n), why)) if why.len() >= MIN_WHY => {
                ok.push(((t.into(), c.into(), g.into(), n.into()), why.to_string()))
            }
            _ => bad.push(line.to_string()),
        }
    }
    (ok, bad)
}

/// The ratchet's refusals of `drops` under `body`: each drop with no
/// declared line, each declared line that covers no drop, and each line
/// of the section that is not a declared line. None: the PR passes.
pub fn judge(drops: &[Dropped], body: &str) -> Vec<String> {
    let (decls, bad) = declared(body);
    let mut out: Vec<String> = bad
        .iter()
        .map(|l| format!("not a declared drop: \"{l}\"; write \"- DROP cert TEST CLAIM TARGET NAME (why)\" under {SECTION}"))
        .collect();
    for d in drops
        .iter()
        .filter(|d| !decls.iter().any(|(g, _)| *g == d.group))
    {
        let (t, c, g, n) = &d.group;
        out.push(format!(
            "{t} {c} {g} {n}: {}; a drop needs \"- DROP cert {t} {c} {g} {n} (why)\" under {SECTION} in the PR body",
            d.what
        ));
    }
    for (g, _) in decls
        .iter()
        .filter(|(g, _)| !drops.iter().any(|d| d.group == *g))
    {
        out.push(format!(
            "declared \"{} {} {} {}\" drops nothing: remove the line",
            g.0, g.1, g.2, g.3
        ));
    }
    out
}
