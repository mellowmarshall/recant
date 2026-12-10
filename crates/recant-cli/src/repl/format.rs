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

#[doc = "The address and the data memory word of an `m[ADDR]` target, or `None` when `target` is not one."]
fn word_at(defs: &Defs, store: &Store, target: &str) -> Option<Result<(usize, u32), String>> {
    let addr = target.strip_prefix("m[")?.strip_suffix(']')?;
    let found = || {
        let at = number(addr)
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("`{target}` is not a memory address"))?;
        let mem = memory(defs, store)?;
        let word = mem
            .get(at)
            .ok_or_else(|| format!("m[{at}] is outside the data memory ({} words)", mem.len()))?;
        Ok((at, *word))
    };
    Some(found())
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
    if let Some(found) = word_at(defs, store, target) {
        let (at, word) = found?;
        return Ok((format!("m[{at}]"), u64::from(word), 32));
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

#[doc = "The value of `:p TARGET` (`:print TARGET`): a typed path as `:state PATH` decodes it, or a lowered variable or `m[ADDR]` word as decimal and hex; nothing is changed."]
pub(super) fn show(defs: &Defs, store: &Store, verb: &str, rest: &str) -> Result<Reply, String> {
    let args: Vec<&str> = rest.split_whitespace().collect();
    let target = match args[..] {
        [] => return Err(format!(":{verb} requires a target")),
        [target] => target,
        _ => return Err(format!(":{verb} takes one target")),
    };
    if hidden(target) {
        return Err(format!(
            "`{target}` is internal compiler scratch and cannot be inspected"
        ));
    }
    let raw = |name: &str, word: u32| {
        with(
            format!("{name} = {word} (0x{word:08x})\n"),
            format!(",\"target\":{},\"value\":{word}", string(name)),
        )
    };
    if let Some(found) = word_at(defs, store, target) {
        let (at, word) = found?;
        return raw(&format!("m[{at}]"), word);
    }
    if store.vars.is_empty() && store.arrays.is_empty() {
        return Err(format!("`{target}`: the store is empty"));
    }
    match super::tools::state(defs, store, target) {
        Ok(mut reply) => {
            reply.fields += &format!(",\"target\":{}", string(target));
            Ok(reply)
        }
        Err(typed) => match store.var(target) {
            Some(word) => raw(target, word),
            None => Err(typed),
        },
    }
}

#[doc = "Every store word that differs between the endpoints of `:diff [FROM [TO]]`, each `prev`, `zero`, `now` or `@NAME` (`prev` and `now` by default): variables by name, the order of `TO` first, then data memory by address. `zero` is the all-zero store of the other endpoint."]
pub(super) fn diff(
    defs: &Defs,
    store: &Store,
    prev: Option<(&Defs, &Store)>,
    marks: &Marks,
    rest: &str,
) -> Result<Reply, String> {
    let args: Vec<&str> = rest.split_whitespace().collect();
    let (from, to) = match args[..] {
        [] => ("prev", "now"),
        [from] => (from, "now"),
        [from, to] => (from, to),
        _ => ("", ""),
    };
    let known = |end: &str| matches!(end, "prev" | "zero" | "now") || end.starts_with('@');
    if !known(from) || !known(to) {
        return Err(format!(
            ":diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `{rest}`"
        ));
    }
    let saved = |end: &str| match end.strip_prefix('@') {
        Some(name) => marks::lookup(marks, name).map(|s| Some((&s.defs, &s.store))),
        None => Ok(None),
    };
    let (from_mark, to_mark) = (saved(from)?, saved(to)?);
    let same = || with("no changes\n".into(), ",\"changes\":[]".into());
    if prev.is_none() && (from == "prev" || to == "prev") {
        return match args.len() < 2 {
            true => with(
                "no previous state to diff\n".into(),
                ",\"changes\":[]".into(),
            ),
            false => Err("no previous state to diff".into()),
        };
    }
    let live = |end: &str| match end {
        "prev" => prev,
        "now" => Some((defs, store)),
        _ => None,
    };
    let ends = (
        from_mark.or_else(|| live(from)),
        to_mark.or_else(|| live(to)),
    );
    let zero;
    let ((old_defs, old), (defs, store)) = match ends {
        (None, None) => return same(),
        (None, Some((defs, store))) => {
            zero = store.zeroed();
            ((defs, &zero), (defs, store))
        }
        (Some((defs, store)), None) => {
            zero = store.zeroed();
            ((defs, store), (defs, &zero))
        }
        (Some(old), Some(new)) => (old, new),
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

#[doc = "Whether `verb` is `mem`, bare or with a `/FORMAT` suffix."]
pub(super) fn is_mem(verb: &str) -> bool {
    verb == "mem" || verb.starts_with("mem/")
}

fn parse_index(text: &str, what: &str) -> Result<usize, String> {
    number(text)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("memory {what} `{text}` is not a decimal or 0x hex number"))
}

#[doc = "The data memory words of `:mem[/FORMAT] [ADDR [LEN]]`: `LEN` words from `ADDR`, by default at most 16 from address 0; nothing is changed."]
pub(super) fn mem(defs: &Defs, store: &Store, verb: &str, rest: &str) -> Result<Reply, String> {
    let spec = match verb {
        "mem" => None,
        _ => Some(spec(verb)?),
    };
    let args: Vec<&str> = rest.split_whitespace().collect();
    let (addr, len) = match args[..] {
        [] => (0, None),
        [a] => (parse_index(a, "address")?, None),
        [a, n] => (parse_index(a, "address")?, Some(parse_index(n, "length")?)),
        _ => return Err(format!(":{verb} takes [ADDR [LEN]]")),
    };
    let mem = memory(defs, store)?;
    let total = mem.len();
    if addr > total || (addr == total && total > 0) {
        return Err("memory address out of range".into());
    }
    let len = len.unwrap_or((total - addr).min(16));
    let end = addr
        .checked_add(len)
        .filter(|e| *e <= total)
        .ok_or("memory range out of bounds")?;
    let slice = &mem[addr..end];
    let line = |(i, word): (usize, &u32)| match spec {
        None => format!("m[{i}] = {word} (0x{word:08x})\n"),
        Some(s) => formatted(s, &format!("m[{i}]"), u64::from(*word), 32),
    };
    let text: String = match slice.is_empty() {
        true => "no memory words\n".into(),
        false => (addr..end).zip(slice).map(line).collect(),
    };
    let words: Vec<String> = slice.iter().map(u32::to_string).collect();
    let format = spec.map_or(String::new(), |s| format!(",\"format\":{}", string(s)));
    with(
        text,
        format!(
            ",\"start\":{addr},\"count\":{},\"total\":{total},\"words\":[{}]{format}",
            slice.len(),
            words.join(",")
        ),
    )
}

#[doc = "The `:run` history of `:history`, oldest first, as `:back` unwinds it from the end; nothing is changed."]
pub(super) fn history(runs: &[Option<String>]) -> Result<Reply, String> {
    let entries: Vec<&str> = runs
        .iter()
        .map(|run| run.as_deref().unwrap_or("fn main"))
        .collect();
    let text: String = match entries.is_empty() {
        true => "no run history\n".into(),
        false => (entries.iter().enumerate())
            .map(|(i, entry)| format!("  {}: {entry}\n", i + 1))
            .collect(),
    };
    let json: Vec<String> = entries.iter().map(|entry| string(entry)).collect();
    with(
        text,
        format!(",\"count\":{},\"runs\":[{}]", runs.len(), json.join(",")),
    )
}
