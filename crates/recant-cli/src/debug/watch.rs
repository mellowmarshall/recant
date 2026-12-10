use super::{
    cmd::index,
    cond::Condition,
    engine::{Session, matches},
    path::{self, Host},
};
use std::collections::BTreeSet;

pub(super) type Targets = BTreeSet<String>;

pub(super) struct Watch {
    pub targets: Targets,
    pub cond: Option<Condition>,
    pub enabled: bool,
}

pub(super) fn describe(name: &str, cond: Option<&Condition>) -> String {
    match cond {
        Some(c) => format!("{name} if {}", c.text),
        None => name.into(),
    }
}

pub(super) fn target(s: &Session, host: &Host, value: &str) -> Result<(String, Targets), String> {
    if let Some(addr) = value.strip_prefix("m[").and_then(|r| r.strip_suffix(']')) {
        let addr = index(addr)?;
        if addr < s.state.mem.len() {
            let name = format!("m[{addr}]");
            return Ok((name.clone(), BTreeSet::from([name])));
        }
        return Err(format!("unknown watch target `{value}`"));
    }
    let mut targets: Targets = s
        .names
        .iter()
        .filter(|n| matches(value, n))
        .cloned()
        .collect();
    let typed = path::layout(host)
        .and_then(|l| path::resolve(l, &s.names, value))
        .and_then(|t| Ok((t.canonical().to_owned(), t.slots()?)));
    let name = match typed {
        Ok((canonical, slots)) => {
            targets.extend(slots.into_iter().map(|slot| match s.names.get(slot) {
                Some(name) => name.clone(),
                None => format!("m[{}]", slot - s.names.len()),
            }));
            canonical
        }
        Err(e) if targets.is_empty() && path::structured(value) => return Err(e),
        Err(_) => value.into(),
    };
    if targets.is_empty() {
        return Err(format!("unknown watch target `{value}`"));
    }
    Ok((name, targets))
}

pub(super) fn touched(targets: &Targets, delta: &str) -> bool {
    let name = delta
        .strip_prefix("park(")
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(delta);
    targets.contains(name)
}
