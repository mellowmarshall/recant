use super::Reply;
use super::check;
use super::exec::{Store, hidden};
use super::marks::{self, Marks};
use super::render::label;
use super::session::Defs;
use super::tools::{live, number, with};
use crate::named_store_render::reader;
use recant_syntax::render::string;

#[doc = "Whether `verb` is `p`, `print` or `state` with a `/FORMAT` suffix."]
pub(super) fn verb(verb: &str) -> bool {
    verb.split_once('/')
        .is_some_and(|(base, _)| matches!(base, "p" | "print" | "state"))
}

fn spec(verb: &str) -> Result<&'static str, String> {
    match verb.split_once('/').map(|(_, spec)| spec) {
        Some("x") => Ok("x"),
        Some("u") => Ok("u"),
        Some("d") => Ok("d"),
        Some("b") => Ok("b"),
        _ => Err(format!(
            "unknown format in `:{verb}`: use /x, /u, /d, or /b"
        )),
    }
}

fn formatted(spec: &str, name: &str, bits: u64, width: u32) -> String {
    match spec {
        "x" if width == 64 => format!("{name} = 0x{bits:016x}\n"),
        "x" => format!("{name} = 0x{bits:08x}\n"),
        "u" => format!("{name} = {bits}\n"),
        "d" => {
            let shift = 64 - width;
            format!("{name} = {}\n", ((bits << shift) as i64) >> shift)
        }
        _ => format!("{name} = 0b{bits:0width$b}\n", width = width as usize),
    }
}

fn memory(defs: &Defs, store: &Store) -> Result<Vec<u32>, String> {
    if store.arrays.is_empty() {
        return Ok(Vec::new());
    }
    Ok(store.memory(&check::defs(defs)?))
}

#[doc = "The canonical name, the bits and the declared width of the integer `target` names."]
fn integer(
    defs: &Defs,
    store: &Store,
    spec: &str,
    target: &str,
) -> Result<(String, u64, u32), String> {
    if hidden(target) {
        return Err(format!(
            "`{target}` is internal compiler scratch and cannot be inspected"
        ));
    }
    if let Some(addr) = target.strip_prefix("m[").and_then(|r| r.strip_suffix(']')) {
        let at = number(addr)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("`{target}` is not a memory address"))?;
        let mem = memory(defs, store)?;
        let word = mem
            .get(at)
            .ok_or_else(|| format!("m[{at}] is outside the data memory ({} words)", mem.len()))?;
        return Ok((format!("m[{at}]"), u64::from(*word), 32));
    }
    if store.vars.is_empty() && store.arrays.is_empty() {
        return Err(format!("`{target}`: the store is empty"));
    }
    let live = live(defs, store)?;
    let (name, scalar) = match super::path::scalar(&live.layout, &live.built.module.vars, target) {
        Ok(found) => found,
        Err(e) => {
            return match store.var(target) {
                Some(word) => Ok((target.to_owned(), u64::from(word), 32)),
                None => Err(format!("`{target}`: {e}")),
            };
        }
    };
    let width = |ty: &str| match ty {
        "u8" | "i8" => Some(8),
        "u16" | "i16" => Some(16),
        "u32" | "i32" => Some(32),
        "u64" | "i64" => Some(64),
        _ => None,
    };
    let (width, slots) = scalar
        .and_then(|(ty, slots)| Some((width(ty)?, slots)))
        .ok_or_else(|| format!("format `/{spec}` applies to integer targets, not `{target}`"))?;
    let wide = reader(&live.words)(slots)
        .iter()
        .rev()
        .fold(0u64, |acc, w| (acc << 32) | u64::from(*w));
    Ok((name, wide & (u64::MAX >> (64 - width)), width))
}

pub(super) fn print(defs: &Defs, store: &Store, verb: &str, rest: &str) -> Result<Reply, String> {
    let spec = spec(verb)?;
    let mut args = rest.split_whitespace();
    let target = args
        .next()
        .ok_or_else(|| format!(":{verb} requires a target"))?;
    if args.next().is_some() {
        return Err(format!(":{verb} takes one target"));
    }
    let (name, bits, width) = integer(defs, store, spec, target)?;
    with(
        formatted(spec, &name, bits, width),
        format!(",\"target\":{},\"format\":{}", string(&name), string(spec)),
    )
}

#[doc = "Every store word that differs between `prev` (or the all-zero store, or the mark `@NAME`) and the live store: variables by name, live order first, then data memory by address."]
pub(super) fn diff(
    defs: &Defs,
    store: &Store,
    prev: Option<(&Defs, &Store)>,
    marks: &Marks,
    rest: &str,
) -> Result<Reply, String> {
    let zero = store.zeroed();
    let args: Vec<&str> = rest.split_whitespace().collect();
    let (old_defs, old) = match (&args[..], prev) {
        ([], Some(prev)) => prev,
        ([], None) => {
            return with(
                "no previous state to diff\n".into(),
                ",\"changes\":[]".into(),
            );
        }
        (["zero"], _) => (defs, &zero),
        ([target], _) if target.starts_with('@') => {
            let saved = marks::lookup(marks, &target[1..])?;
            (&saved.defs, &saved.store)
        }
        _ => {
            return Err(format!(
                ":diff takes no argument, `zero`, or `@NAME`, not `{rest}`"
            ));
        }
    };
    let gone = old.vars.iter().filter(|(n, _)| store.var(n).is_none());
    let mut changes: Vec<(String, u32, u32)> = (store.vars.iter().chain(gone))
        .map(|(n, _)| {
            let word = |s: &Store| s.var(n).unwrap_or(0);
            (label(n), word(old), word(store))
        })
        .collect();
    let (before, after) = (memory(old_defs, old)?, memory(defs, store)?);
    let word = |mem: &[u32], at: usize| mem.get(at).copied().unwrap_or(0);
    changes.extend(
        (0..before.len().max(after.len()))
            .map(|at| (format!("m[{at}]"), word(&before, at), word(&after, at))),
    );
    changes.retain(|(_, before, after)| before != after);
    let text: String = changes
        .iter()
        .map(|(target, before, after)| format!("{target}: {before} -> {after} (0x{after:08x})\n"))
        .collect();
    let json: Vec<String> = changes
        .iter()
        .map(|(target, before, after)| {
            format!(
                "{{\"target\":{},\"before\":{before},\"after\":{after}}}",
                string(target)
            )
        })
        .collect();
    with(
        match text.is_empty() {
            true => "no changes\n".into(),
            false => text,
        },
        format!(",\"changes\":[{}]", json.join(",")),
    )
}
