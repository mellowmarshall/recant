use crate::named_store::{blank, parse_value, slots, write};
use crate::source_entry::library_stub;
use crate::stages;
use recant_ast::runs::{IoRun, Outcome, Run, runs_with_io as flat};
use recant_mir::ir::Module;
use recant_syntax::host_layout::Layout;
use recant_syntax::render::human_all;
use std::path::Path;

const PREFIX: &str = "// run:";

pub(crate) const NO_MAIN: &str = "a run line needs a procedure main";

pub(crate) struct Names {
    pub(crate) layout: Layout,
    vars: Vec<String>,
    memory: bool,
}

impl Names {
    pub(crate) fn new(file: &str, src: &str, m: &Module) -> Result<Self, String> {
        let layout = recant_syntax::host_layout::read_file_tagged(Path::new(file), src, false)
            .map_err(|ds| human_all(&ds, src).trim_end().to_owned())?;
        Ok(Self {
            layout,
            vars: m.vars.clone(),
            memory: stages::uses_memory(m),
        })
    }

    fn store(&self, block: &str) -> Result<String, String> {
        let mut words = blank(&self.layout, &self.vars);
        let mut seen: Vec<(Vec<usize>, &str)> = Vec::new();
        let entries = match block.trim() {
            "" => Vec::new(),
            _ => block.split(',').collect(),
        };
        for entry in entries {
            let entry = entry.trim();
            if entry.is_empty() {
                return Err("empty entry: want `{ PATH = VALUE, ... }`".into());
            }
            let (path, value) = entry
                .split_once('=')
                .ok_or_else(|| format!("`{entry}`: want `PATH = VALUE`"))?;
            let (path, value) = (path.trim(), value.trim());
            if path.is_empty() {
                return Err(format!("`{entry}`: empty path"));
            }
            if value.is_empty() {
                return Err(format!("`{entry}`: empty value"));
            }
            let (ty, at) =
                slots(&self.layout, &self.vars, path).map_err(|e| format!("`{path}`: {e}"))?;
            if let Some((_, first)) = seen.iter().find(|(s, _)| *s == at) {
                return Err(match *first == path {
                    true => format!("duplicate path `{path}`: give each path once"),
                    false => format!(
                        "duplicate path `{path}` (same slot as `{first}`): give each path once"
                    ),
                });
            }
            let ws = parse_value(ty, value).map_err(|e| format!("`{path} = {value}`: {e}"))?;
            write(&mut words, &at, &ws)?;
            seen.push((at, path));
        }
        if !self.memory {
            words.truncate(self.vars.len());
        }
        let (vars, mem) = words.split_at(self.vars.len().min(words.len()));
        let list = |ws: &[u32]| Outcome::Ok(ws.to_vec()).to_string();
        Ok(match mem.is_empty() {
            true => list(vars),
            false => format!("{} m {}", list(vars), list(mem)),
        })
    }
}

pub(crate) fn named(line: &str) -> bool {
    line.strip_prefix(PREFIX)
        .is_some_and(|body| body.contains(['{', '}']))
}

pub(crate) fn line(line: &str, names: &Names) -> Result<Vec<IoRun>, String> {
    let Some(body) = line.strip_prefix(PREFIX).filter(|_| named(line)) else {
        return flat(line);
    };
    let at = |e: String| format!("{body:?}: {e}");
    let (mut out, mut rest) = (String::new(), body);
    while let Some(open) = rest.find(['{', '}']) {
        if rest[open..].starts_with('}') {
            return Err(at("unmatched `}`, want `{ PATH = VALUE, ... }`".into()));
        }
        out.push_str(&rest[..open]);
        let inner = &rest[open + 1..];
        let close = inner
            .find('}')
            .filter(|&c| !inner[..c].contains('{'))
            .ok_or_else(|| at("unclosed `{`, want `{ PATH = VALUE, ... }`".into()))?;
        out.push_str(&names.store(&inner[..close]).map_err(at)?);
        rest = &inner[close + 1..];
    }
    out.push_str(rest);
    flat(&format!("{PREFIX}{out}"))
        .map_err(|e| e.replacen(&format!("{out:?}"), &format!("{body:?}"), 1))
}

fn names(file: &str, src: &str) -> Result<Names, String> {
    let lowered = recant_syntax::contracts::parse_file(Path::new(file), src)
        .and_then(|p| recant_mir::lower::lower_contracted(&p));
    match lowered {
        Ok((m, _)) => Names::new(file, src, &m),
        Err(_) if library_stub(src).is_some() => Err(NO_MAIN.into()),
        Err(ds) => Err(human_all(&ds, src).trim_end().to_owned()),
    }
}

pub(crate) fn runs_with_io(file: &str, src: &str) -> Result<Vec<IoRun>, String> {
    if !src.lines().any(named) {
        return flat(src);
    }
    let names = names(file, src)?;
    let lines = src.lines().filter(|l| l.starts_with(PREFIX));
    Ok(lines
        .map(|l| line(l, &names))
        .collect::<Result<Vec<_>, _>>()?
        .concat())
}

pub(crate) fn runs(file: &str, src: &str) -> Result<Vec<Run>, String> {
    if !src.lines().any(named) {
        return recant_ast::runs::runs(src);
    }
    runs_with_io(file, src)?
        .into_iter()
        .map(|v| match v.input.is_empty() && v.output.is_empty() {
            true => Ok(v.run),
            false => Err("I/O run vectors require an engine that checks input and output".into()),
        })
        .collect()
}
