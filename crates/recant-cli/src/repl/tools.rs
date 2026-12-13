use super::Reply;
use super::check::{self, Built};
use super::exec::{Limits, Store, hidden};
use super::session::Defs;
use crate::args::Engine;
use crate::args_test::Engines;
use crate::named_enum::{self, Value};
use crate::{named_store, named_store_render};
use recant_syntax::host_layout::Layout;
use recant_syntax::render::string;
use std::path::Path;

pub(super) enum Typed {
    Set(Store, String),
    Raw(Option<Result<Box<Built>, String>>, Option<String>),
}

pub(super) struct Live {
    pub(super) layout: Layout,
    pub(super) built: Built,
    pub(super) words: Vec<u32>,
}

pub(super) fn live(defs: &Defs, store: &Store) -> Result<Live, String> {
    let mut built = check::defs_with_layout(defs)?;
    let layout = match built.layout.take() {
        Some(Ok(layout)) => layout,
        Some(Err(ds)) => return Err(check::diagnostics(&ds)),
        None => return Err("the host layout of this program could not be read".into()),
    };
    let mut words: Vec<u32> = built
        .module
        .vars
        .iter()
        .map(|n| store.var(n).unwrap_or(0))
        .collect();
    words.extend(store.memory(&built));
    Ok(Live {
        layout,
        built,
        words,
    })
}

fn sync(store: &Store, built: &Built, flat: &[u32]) -> Store {
    let (vars, mem) = flat.split_at(built.module.vars.len());
    let at = |name: &str| built.module.vars.iter().position(|v| v == name);
    Store {
        vars: store
            .vars
            .iter()
            .map(|(n, v)| (n.clone(), at(n).map_or(*v, |i| vars[i])))
            .collect(),
        arrays: built
            .arrays
            .iter()
            .filter(|r| !hidden(&r.name))
            .map(|r| {
                let (base, len) = (r.base as usize, r.len as usize);
                (r.name.clone(), mem[base..base + len].to_vec())
            })
            .collect(),
    }
}

pub(super) fn set(defs: &Defs, store: &Store, target: &str, value: &str) -> Result<Typed, String> {
    if hidden(target) {
        return Err(format!(
            "`{target}` is internal compiler scratch and cannot be set"
        ));
    }
    if target.starts_with("m[") {
        return Ok(Typed::Raw(None, None));
    }
    let mut built = match check::defs_with_layout(defs) {
        Ok(built) => built,
        Err(err) => return Ok(Typed::Raw(Some(Err(err)), None)),
    };
    let Some(Ok(layout)) = built.layout.take() else {
        return Ok(Typed::Raw(Some(Ok(Box::new(built))), None));
    };
    let (ty, slots) = match named_store::slots(&layout, &built.module.vars, target) {
        Ok(found) => found,
        Err(e) if e.starts_with("unknown variable `") => {
            return Ok(Typed::Raw(
                Some(Ok(Box::new(built))),
                Some(format!("`{target}`: {e}")),
            ));
        }
        Err(e) => return Err(format!("`{target}`: {e}")),
    };
    let (words, text) = match ty {
        Value::Scalar("u32") | Value::EnumTag(_) if !value.contains("::") => {
            let v = super::exec::parse_value(value)?;
            (vec![v], format!("{target} = {v} (0x{v:08x})\n"))
        }
        Value::Scalar(ty) => {
            let words =
                named_store::parse_value(ty, value).map_err(|e| format!("`{target}`: {e}"))?;
            let text = named_store_render::scalar_text(ty, &words);
            (words, format!("{target} = {text}\n"))
        }
        Value::UnitEnum(_) | Value::EnumTag(_) => {
            let words =
                named_enum::parse(ty, target, value).map_err(|e| format!("`{target}`: {e}"))?;
            (
                words.clone(),
                format!("{target} = {value} ({})\n", words[0]),
            )
        }
    };
    let mut flat: Vec<u32> = built
        .module
        .vars
        .iter()
        .map(|n| store.var(n).unwrap_or(0))
        .collect();
    flat.extend(store.memory(&built));
    named_store::write(&mut flat, &slots, &words)?;
    Ok(Typed::Set(sync(store, &built, &flat), text))
}

pub(super) fn with(text: String, fields: String) -> Result<Reply, String> {
    Ok(Reply {
        text,
        value: None,
        fields,
    })
}

pub(super) fn state(defs: &Defs, store: &Store, path: &str) -> Result<Reply, String> {
    let empty = store.vars.is_empty() && store.arrays.is_empty();
    if path.is_empty() {
        if empty {
            return with("the store is empty\n".into(), ",\"named\":{}".into());
        }
        let live = live(defs, store)?;
        let named = named_store_render::decode(&live.layout, &live.built.module.vars, &live.words)?;
        return with(named.human(), format!(",\"named\":{}", named.json()));
    }
    if path.split_whitespace().count() > 1 {
        return Err(":state takes one path".into());
    }
    if hidden(path) {
        return Err(format!(
            "`{path}` is internal compiler scratch and cannot be inspected"
        ));
    }
    if empty {
        return Err(format!("`{path}`: the store is empty"));
    }
    let live = live(defs, store)?;
    let (canonical, value) =
        super::path::show(&live.layout, &live.built.module.vars, &live.words, path)
            .map_err(|e| format!("`{path}`: {e}"))?;
    with(
        format!("{canonical} = {value}\n"),
        format!(
            ",\"path\":{},\"value\":{}",
            string(&canonical),
            string(&value)
        ),
    )
}

pub(super) fn number(text: &str) -> Option<u64> {
    match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

pub(super) fn fuzz(defs: &Defs, limits: Limits, rest: &str) -> Result<Reply, String> {
    let args: Vec<&str> = rest.split_whitespace().collect();
    if args.len() > 2 {
        return Err(":fuzz takes at most iterations and seed".into());
    }
    let iterations = match args.first() {
        None => 64,
        Some(n) => number(n)
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(|| format!(":fuzz iterations must be in 1..=4294967295, not `{n}`"))?,
    };
    let seed = match args.get(1) {
        None => 0x5245_4341_4e54_0001,
        Some(s) => number(s)
            .ok_or_else(|| format!(":fuzz seed must be an unsigned 64-bit integer, not `{s}`"))?,
    };
    if !defs.has_main() {
        return Err("no fn main in session: define fn main() before :fuzz".into());
    }
    let session = crate::fuzz::Session {
        iterations,
        seed,
        engine: match limits.engine {
            Engine::Mir | Engine::Native => Engines::Mir,
            Engine::Emu => Engines::Emu,
        },
        max_steps: u32::try_from(limits.steps).unwrap_or(u32::MAX).max(1),
        opt: limits.opt,
    };
    let out = crate::fuzz::session(&defs.path(), &defs.source(None, None), &session)?;
    with(
        out.text,
        format!(
            ",\"passed\":{},\"fuzz\":{}",
            out.passed,
            out.json.trim_end()
        ),
    )
}

fn formatted(defs: &Defs) -> Result<String, String> {
    recant_fmt::format_str(&defs.source(None, None)).map_err(|ds| check::diagnostics(&ds))
}

pub(super) fn show(defs: &Defs, name: &str) -> Result<Reply, String> {
    if name.is_empty() {
        return Err(":show needs a definition name".into());
    }
    if name.split_whitespace().count() > 1 {
        return Err(":show takes one name".into());
    }
    let source = defs
        .get(name)
        .ok_or_else(|| format!("no definition `{name}`"))?;
    with(
        format!("{source}\n"),
        format!(",\"name\":{},\"source\":{}", string(name), string(source)),
    )
}

pub(super) fn fmt(defs: &Defs) -> Result<Reply, String> {
    let source = formatted(defs)?;
    let fields = format!(",\"source\":{}", string(&source));
    with(source, fields)
}

pub(super) fn save(defs: &Defs, file: &str) -> Result<Reply, String> {
    if file.is_empty() || file.ends_with(['/', '\\']) {
        return Err(format!("{file}: not a file path"));
    }
    let path = Path::new(file);
    if path.is_dir() {
        return Err(format!("{file}: is a directory"));
    }
    let name = path
        .file_name()
        .ok_or_else(|| format!("{file}: not a file path"))?;
    let source = formatted(defs)?;
    if let Err(ds) = recant_syntax::parse_file_checked(path, &source) {
        return Err(format!(
            "{file}: saved file would not check at destination:\n{}",
            check::diagnostics(&ds)
        ));
    }
    let tmp = path.with_file_name(format!(
        ".{}.tmp.{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mut temp = std::fs::File::create_new(&tmp).map_err(|e| format!("{file}: {e}"))?;
    let wrote =
        std::io::Write::write_all(&mut temp, source.as_bytes()).and_then(|()| temp.sync_all());
    drop(temp);
    wrote
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{file}: {e}")
        })?;
    with(
        format!("saved {file}\n"),
        format!(",\"path\":{}", string(file)),
    )
}

pub(super) fn lint(defs: &Defs) -> Result<Reply, String> {
    let (human, json) = crate::lint::session(&defs.path(), &defs.source(None, None))?;
    let text = match human.is_empty() {
        true => "no lints\n".into(),
        false => human,
    };
    with(text, format!(",\"lints\":{json}"))
}

pub(super) fn opt(limits: &mut Limits, arg: &str) -> Result<Reply, String> {
    limits.opt = match arg {
        "" => limits.opt,
        "on" => true,
        "off" => false,
        _ => return Err(format!(":opt takes on or off, not `{arg}`")),
    };
    let state = if limits.opt { "on" } else { "off" };
    with(
        format!("opt is {state}\n"),
        format!(",\"opt\":{}", limits.opt),
    )
}

fn limit_fields(limits: &Limits) -> String {
    format!(
        ",\"fuel\":{},\"budget\":{},\"steps\":{},\"engine\":{},\"opt\":{}",
        limits.fuel,
        limits.budget,
        limits.steps,
        string(super::engine::name(limits.engine)),
        limits.opt
    )
}

fn limit_text(limits: &Limits) -> String {
    format!(
        "fuel = {}\nbudget = {}\nsteps = {}\nengine = {}\nopt = {}\n",
        limits.fuel,
        limits.budget,
        limits.steps,
        super::engine::name(limits.engine),
        if limits.opt { "on" } else { "off" }
    )
}

pub(super) fn limits(limits: &mut Limits, initial: Limits, rest: &str) -> Result<Reply, String> {
    let args: Vec<&str> = rest.split_whitespace().collect();
    let text = match args[..] {
        [] => limit_text(limits),
        ["reset"] => {
            *limits = initial;
            limit_text(limits)
        }
        [key @ ("fuel" | "budget"), raw] => {
            let least = u32::from(key == "fuel");
            let value = number(raw)
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n >= least)
                .ok_or_else(|| {
                    format!(
                        ":limits {key} must be in {least}..={}, not `{raw}`",
                        u32::MAX
                    )
                })?;
            match key {
                "fuel" => limits.fuel = value,
                _ => limits.budget = value,
            }
            format!("{key} = {value}\n")
        }
        ["steps", raw] => {
            let value = number(raw)
                .filter(|n| *n > 0)
                .ok_or_else(|| format!(":limits steps must be in 1..={}, not `{raw}`", u64::MAX))?;
            limits.steps = value;
            format!("steps = {value}\n")
        }
        ["reset", _] => return Err(":limits reset takes no argument".into()),
        [key, _] => {
            return Err(format!(
                "unknown limit `{key}`: expected fuel, budget, or steps"
            ));
        }
        _ => {
            return Err(":limits takes no arguments, or KEY VALUE (fuel, budget, or steps)".into());
        }
    };
    with(text, limit_fields(limits))
}

pub(super) fn zero_burn(defs: &Defs, limits: Limits) -> Result<Reply, String> {
    let (built, module) = super::inspect::session(defs, limits.opt)?;
    let report = crate::zero_burn::scan(&module, None, &defs.source(None, None), &built.origins);
    if report.burns == 0 {
        return with(
            "zero-burn ok\n".into(),
            ",\"passed\":true,\"burns\":0,\"procs\":[]".into(),
        );
    }
    let procs: Vec<String> = (report.names.iter())
        .map(|n| string(n.trim_matches('`')))
        .collect();
    let noun = match report.burns {
        1 => "burn/unburn",
        _ => "burns/unburns",
    };
    with(
        format!(
            "zero-burn failed: {} {noun} in {}\n",
            report.burns,
            report.names.join(", ")
        ),
        format!(
            ",\"passed\":false,\"burns\":{},\"procs\":[{}]",
            report.burns,
            procs.join(",")
        ),
    )
}
