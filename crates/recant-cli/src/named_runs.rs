use crate::named_enum;
use crate::named_store::{blank, slots, write};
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
    pub(crate) fn from_layout(layout: Layout, m: &Module) -> Self {
        Self {
            layout,
            vars: m.vars.clone(),
            memory: stages::uses_memory(m),
        }
    }

    pub(crate) fn new(file: &str, src: &str, m: &Module) -> Result<Self, String> {
        Self::new_with(file, src, m, &|p| std::fs::read_to_string(p))
    }

    pub(crate) fn new_with(
        file: &str,
        src: &str,
        m: &Module,
        read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
    ) -> Result<Self, String> {
        let layout =
            recant_syntax::host_layout::read_file_tagged_with(Path::new(file), src, false, read)
                .map_err(|ds| human_all(&ds, src).trim_end().to_owned())?;
        Ok(Self::from_layout(layout, m))
    }

    pub(crate) fn with_memory(mut self, memory: bool) -> Self {
        self.memory = memory;
        self
    }

    fn store(&self, block: &str) -> Result<String, String> {
        let mut words = self.words(block)?;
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

    pub(crate) fn words(&self, block: &str) -> Result<Vec<u32>, String> {
        let mut words = blank(&self.layout, &self.vars);
        let mut seen: Vec<(Vec<usize>, &str)> = Vec::new();
        for (path, value) in parse_entries(block)? {
            let (ty, at) =
                slots(&self.layout, &self.vars, path).map_err(|e| format!("`{path}`: {e}"))?;
            if !self.memory && at.iter().any(|&slot| slot >= self.vars.len()) {
                return Err(format!(
                    "`{path}`: array has no memory because the program never accesses it"
                ));
            }
            if let Some((_, first)) = seen.iter().find(|(s, _)| *s == at) {
                return Err(match *first == path {
                    true => format!("duplicate path `{path}`: give each path once"),
                    false => format!(
                        "duplicate path `{path}` (same slot as `{first}`): give each path once"
                    ),
                });
            }
            let ws = named_enum::parse(ty, path, value)
                .map_err(|e| format!("`{path} = {value}`: {e}"))?;
            write(&mut words, &at, &ws)?;
            seen.push((at, path));
        }
        Ok(words)
    }
}

pub(crate) fn parse_entries(block: &str) -> Result<Vec<(&str, &str)>, String> {
    let trimmed = block.trim();
    let trimmed = match trimmed.strip_suffix(',') {
        Some(rest) if !rest.trim().is_empty() => rest,
        _ => trimmed,
    };
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in trimmed.split(',') {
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
        if value.contains('=') {
            return Err(format!("`{entry}`: want `PATH = VALUE`"));
        }
        crate::named_store::parse_path(path).map_err(|e| format!("`{path}`: {e}"))?;
        out.push((path, value));
    }
    Ok(out)
}

pub(crate) fn named(line: &str) -> bool {
    line.strip_prefix(PREFIX)
        .is_some_and(|body| body.contains(['{', '}']))
}

pub(crate) fn line(line: &str, names: &Names) -> Result<Vec<IoRun>, String> {
    rewrite_line(line, |block| names.store(block))
}

fn rewrite_line(
    line: &str,
    mut store: impl FnMut(&str) -> Result<String, String>,
) -> Result<Vec<IoRun>, String> {
    let Some(body) = line.strip_prefix(PREFIX).filter(|_| named(line)) else {
        return flat(line);
    };
    let at = |e: String| format!("{body:?}: {e}");
    let (mut out, mut rest) = (String::new(), body);
    while let Some(open) = rest.find(['{', '}']) {
        if rest[open..].starts_with('}') {
            return Err(at("unmatched `}`, want `{ PATH = VALUE, ... }`".into()));
        }
        let before = &rest[..open];
        let trimmed_before = before.trim_end();
        if trimmed_before == "m" || trimmed_before.ends_with(" m") {
            return Err(at(
                "cannot combine a named `{ ... }` store with `m [...]`".into()
            ));
        }
        out.push_str(before);
        let inner = &rest[open + 1..];
        let close = inner
            .find('}')
            .filter(|&c| !inner[..c].contains('{'))
            .ok_or_else(|| at("unclosed `{`, want `{ PATH = VALUE, ... }`".into()))?;
        out.push_str(&store(&inner[..close]).map_err(at)?);
        rest = &inner[close + 1..];
        let trimmed_after = rest.trim_start();
        if trimmed_after == "m"
            || trimmed_after.starts_with("m ")
            || trimmed_after.starts_with("m[")
        {
            return Err(at(
                "cannot combine a named `{ ... }` store with `m [...]`".into()
            ));
        }
    }
    out.push_str(rest);
    flat(&format!("{PREFIX}{out}")).map_err(|e| {
        if e.contains(&format!("{out:?}")) {
            e.replacen(&format!("{out:?}"), &format!("{body:?}"), 1)
        } else {
            format!("{body:?}: {e}")
        }
    })
}

fn is_ident(seg: &str) -> bool {
    let lexed = recant_syntax::lexer::lex(seg);
    lexed.errors.is_empty()
        && matches!(
            lexed.tokens.as_slice(),
            [tok] if tok.kind == recant_syntax::lexer::Kind::Identifier
                && tok.span.start == 0
                && tok.span.end == seg.len()
        )
}

fn is_enum_variant(v: &str) -> bool {
    let Some((ty, name)) = v.rsplit_once("::") else {
        return false;
    };
    is_ident(name) && ty.split("::").all(is_ident)
}

fn check_value_syntax(path: &str, v: &str) -> Result<(), String> {
    if matches!(v, "true" | "false") || is_enum_variant(v) {
        return Ok(());
    }
    if let Some(n) = crate::named_store::integer(v) {
        if (i128::from(i64::MIN)..=i128::from(u64::MAX)).contains(&n) {
            return Ok(());
        }
        return Err(format!(
            "`{path} = {v}`: {v} is out of range for any scalar type"
        ));
    }
    Err(format!(
        "`{path} = {v}`: `{v}` is not an integer, bool, or enum variant"
    ))
}

pub(crate) fn check_runs_syntax(src: &str) -> Result<Vec<Run>, String> {
    let lines = src.lines().filter(|l| l.starts_with(PREFIX));
    lines
        .map(|l| {
            rewrite_line(l, |block| {
                let mut seen: Vec<Vec<(String, Vec<u32>)>> = Vec::new();
                for (path, value) in parse_entries(block)? {
                    let segs: Vec<(String, Vec<u32>)> = crate::named_store::parse_path(path)?
                        .into_iter()
                        .map(|s| (s.name, s.index))
                        .collect();
                    if seen.contains(&segs) {
                        return Err(format!("duplicate path `{path}`: give each path once"));
                    }
                    check_value_syntax(path, value)?;
                    seen.push(segs);
                }
                Ok("[0]".into())
            })
        })
        .collect::<Result<Vec<_>, _>>()?
        .concat()
        .into_iter()
        .map(|v| match v.input.is_empty() && v.output.is_empty() {
            true => Ok(v.run),
            false => Err("I/O run vectors require an engine that checks input and output".into()),
        })
        .collect()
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
    runs_with_io_names(src, &names)
}

pub(crate) fn runs_with_io_names(src: &str, names: &Names) -> Result<Vec<IoRun>, String> {
    let lines = src.lines().filter(|l| l.starts_with(PREFIX));
    Ok(lines
        .map(|l| line(l, names))
        .collect::<Result<Vec<_>, _>>()?
        .concat())
}

pub(crate) fn runs_with_io_prepared(
    src: &str,
    m: &Module,
    layout: Option<&recant_syntax::contracts::CapturedLayout>,
) -> Result<Vec<IoRun>, String> {
    if !has_named(src) {
        return flat(src);
    }
    let layout = match layout {
        Some(Ok(layout)) => layout,
        Some(Err(ds)) => return Err(human_all(ds, src).trim_end().to_owned()),
        None => return Err("the host layout of this program could not be read".into()),
    };
    let names = Names::from_layout(layout.clone(), m);
    runs_with_io_names(src, &names)
}

pub(crate) fn runs_with_names(src: &str, names: &Names) -> Result<Vec<Run>, String> {
    runs_with_io_names(src, names)?
        .into_iter()
        .map(|v| match v.input.is_empty() && v.output.is_empty() {
            true => Ok(v.run),
            false => Err("I/O run vectors require an engine that checks input and output".into()),
        })
        .collect()
}

pub(crate) fn has_named(src: &str) -> bool {
    src.lines().any(named)
}

pub(crate) fn runs_prepared(
    src: &str,
    m: &Module,
    layout: Option<&recant_syntax::contracts::CapturedLayout>,
) -> Result<Vec<Run>, String> {
    if !has_named(src) {
        return recant_ast::runs::runs(src);
    }
    let layout = match layout {
        Some(Ok(layout)) => layout,
        Some(Err(ds)) => return Err(human_all(ds, src).trim_end().to_owned()),
        None => return Err("the host layout of this program could not be read".into()),
    };
    let names = Names::from_layout(layout.clone(), m);
    runs_with_names(src, &names)
}

pub(crate) fn runs(file: &str, src: &str) -> Result<Vec<Run>, String> {
    if !src.lines().any(named) {
        return recant_ast::runs::runs(src);
    }
    let names = names(file, src)?;
    runs_with_names(src, &names)
}
