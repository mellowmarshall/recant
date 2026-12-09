use super::check::{self, Built};
use super::engine::Runner;
use super::session::Defs;
use crate::args::Engine;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Store {
    pub(super) vars: Vec<(String, u32)>,
    pub(super) arrays: Vec<(String, Vec<u32>)>,
}

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub(super) fuel: u32,
    pub(super) budget: u32,
    pub(super) opt: bool,
    pub(super) engine: Engine,
    pub(super) steps: u64,
}

pub(super) struct Ran {
    pub(super) store: Store,
    pub(super) output: Vec<u32>,
}

pub(super) fn hidden(name: &str) -> bool {
    name.starts_with('$')
}

impl Store {
    pub(super) fn var(&self, name: &str) -> Option<u32> {
        self.vars.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
    }

    fn array(&self, name: &str) -> Option<&Vec<u32>> {
        self.arrays.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    pub(super) fn relayout(&self, b: &Built) -> Store {
        Store {
            vars: b
                .words
                .iter()
                .map(|n| (n.clone(), self.var(n).unwrap_or(0)))
                .collect(),
            arrays: b
                .arrays
                .iter()
                .filter(|r| !hidden(&r.name))
                .map(|r| {
                    let mut words = self.array(&r.name).cloned().unwrap_or_default();
                    words.resize(r.len as usize, 0);
                    (r.name.clone(), words)
                })
                .collect(),
        }
    }

    pub(super) fn zeroed(&self) -> Store {
        Store {
            vars: self.vars.iter().map(|(n, _)| (n.clone(), 0)).collect(),
            arrays: self
                .arrays
                .iter()
                .map(|(n, ws)| (n.clone(), vec![0; ws.len()]))
                .collect(),
        }
    }

    pub(super) fn memory(&self, b: &Built) -> Vec<u32> {
        let mut mem = vec![0; b.msize()];
        for r in &b.arrays {
            if let Some(words) = self.array(&r.name) {
                let base = r.base as usize;
                mem[base..base + words.len().min(r.len as usize)].copy_from_slice(words);
            }
        }
        mem
    }

    pub(super) fn set(&mut self, target: &str, value: u32, b: &Built) -> Result<String, String> {
        let target = target.trim();
        if hidden(target) {
            return Err(format!(
                "`{target}` is internal compiler scratch and cannot be set"
            ));
        }
        if let Some((name, index)) = target.strip_suffix(']').and_then(|t| t.split_once('[')) {
            let i: usize =
                recant_ast::runs::word(index).map_err(|e| format!("index: {e}"))? as usize;
            let name = name.trim();
            let (array, i) = match self.array(name) {
                Some(words) if i < words.len() => (name.to_owned(), i),
                Some(words) => {
                    return Err(format!(
                        "{name}[{i}] is out of bounds (length {})",
                        words.len()
                    ));
                }
                None if name == "m" => {
                    let r = b
                        .arrays
                        .iter()
                        .find(|r| (r.base as usize..(r.base + r.len) as usize).contains(&i))
                        .ok_or_else(|| {
                            format!("m[{i}] is outside the data memory ({} words)", b.msize())
                        })?;
                    if hidden(&r.name) {
                        return Err(format!("m[{i}] is internal compiler scratch"));
                    }
                    (r.name.clone(), i - r.base as usize)
                }
                None => return Err(format!("no array `{name}`")),
            };
            if let Some((_, words)) = self.arrays.iter_mut().find(|(n, _)| *n == array) {
                words[i] = value;
            }
            return Ok(format!("{array}[{i}]"));
        }
        let name = target.replace('.', "__");
        if self.array(&name).is_some() {
            return Err(format!(
                "`{target}` is an array; set one element: {target}[i]"
            ));
        }
        let (_, v) = self
            .vars
            .iter_mut()
            .find(|(n, _)| *n == name)
            .ok_or_else(|| format!("no store variable `{target}`"))?;
        *v = value;
        Ok(target.replace("__", "."))
    }

    pub(super) fn read(&self, target: &str) -> Option<u32> {
        let target = target.trim();
        if let Some((name, index)) = target.strip_suffix(']').and_then(|t| t.split_once('[')) {
            let i = index.trim().parse::<usize>().ok()?;
            return self.array(name.trim())?.get(i).copied();
        }
        let ok = target
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '.');
        ok.then(|| self.var(&target.replace('.', "__"))).flatten()
    }
}

pub(super) fn parse_value(text: &str) -> Result<u32, String> {
    let text = text.trim();
    match text.strip_prefix('-') {
        Some(n) => recant_ast::runs::word(n)
            .ok()
            .filter(|v| *v <= 1 << 31)
            .map(|v| v.wrapping_neg())
            .ok_or_else(|| format!("{text:?} is not a word")),
        None => recant_ast::runs::word(text),
    }
}

pub(super) struct Prepared {
    pub(super) built: Built,
    pub(super) module: Module,
}

pub(super) fn prepare(defs: &Defs, stmt: Option<&str>, opt: bool) -> Result<Prepared, String> {
    if stmt.is_none() && !defs.has_main() {
        return Err("no `fn main` is defined; give a statement: :run STMT".into());
    }
    let built = check::build(&defs.path(), &defs.source(stmt, None))?;
    let module = match opt {
        true => crate::certify::optimized(&built.module),
        false => built.module.clone(),
    };
    Ok(Prepared { built, module })
}

impl Prepared {
    pub(super) fn checked(&self) -> Result<wf::Checked<'_>, String> {
        wf::check(&self.module)
            .map_err(|_| "the lowered R-MIR is not well formed (a compiler bug)".to_string())
    }

    pub(super) fn flat(&self, store: &Store) -> Vec<u32> {
        let mut words: Vec<u32> = self
            .module
            .vars
            .iter()
            .map(|n| store.var(n).unwrap_or(0))
            .collect();
        words.extend(store.memory(&self.built));
        words
    }

    pub(super) fn unflat(&self, store: &Store, end: &[u32]) -> Store {
        let (vars, mem) = end.split_at(self.module.vars.len().min(end.len()));
        let value = |name: &str| {
            self.module
                .vars
                .iter()
                .position(|n| n == name)
                .map_or(0, |i| vars[i])
        };
        Store {
            vars: store
                .vars
                .iter()
                .map(|(n, _)| (n.clone(), value(n)))
                .collect(),
            arrays: self
                .built
                .arrays
                .iter()
                .filter(|r| !hidden(&r.name))
                .map(|r| {
                    let (base, len) = (r.base as usize, r.len as usize);
                    let words = mem
                        .get(base..base + len)
                        .map_or(vec![0; len], <[u32]>::to_vec);
                    (r.name.clone(), words)
                })
                .collect(),
        }
    }
}

pub(super) fn run(
    defs: &Defs,
    store: &Store,
    stmt: Option<&str>,
    dir: Dir,
    limits: Limits,
) -> Result<Ran, String> {
    let p = prepare(defs, stmt, limits.opt)?;
    let checked = p.checked()?;
    let runner = Runner::new(&checked, p.built.msize(), limits)?;
    let went = runner
        .go(&p.flat(store), dir)
        .map_err(|e| format!("{e}: the store is unchanged"))?;
    Ok(Ran {
        store: p.unflat(store, &went.words),
        output: went.output,
    })
}
