use super::check::{self, Built};
use super::session::Defs;
use recant_mir::interp::{State, Streams, run_seen_io};
use recant_mir::ir::Dir;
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
}

pub(super) struct Ran {
    pub(super) store: Store,
    pub(super) output: Vec<u32>,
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
                .map(|r| {
                    let mut words = self.array(&r.name).cloned().unwrap_or_default();
                    words.resize(r.len as usize, 0);
                    (r.name.clone(), words)
                })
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

pub(super) fn run(
    defs: &Defs,
    store: &Store,
    stmt: Option<&str>,
    dir: Dir,
    limits: Limits,
) -> Result<Ran, String> {
    if stmt.is_none() && !defs.has_main() {
        return Err("no `fn main` is defined; give a statement: :run STMT".into());
    }
    let built = check::build(&defs.path(), &defs.source(stmt, None))?;
    let module = match limits.opt {
        true => crate::certify::optimized(&built.module),
        false => built.module.clone(),
    };
    let mut words: Vec<u32> = module
        .vars
        .iter()
        .map(|n| store.var(n).unwrap_or(0))
        .collect();
    words.extend(store.memory(&built));
    let checked = wf::check(&module)
        .map_err(|_| "the lowered R-MIR is not well formed (a compiler bug)".to_string())?;
    let start = State::flat(module.vars.len(), &words).ok_or("the store does not fit")?;
    let mut streams = Streams {
        input: Default::default(),
        output: Vec::new(),
    };
    let budget = (limits.fuel, limits.budget);
    let end = run_seen_io(&checked, dir, budget, start, &mut streams, |_| {})
        .map_err(|stop| format!("stop {}: the store is unchanged", stop.name()))?
        .words();
    let (vars, mem) = end.split_at(module.vars.len().min(end.len()));
    let value = |name: &str| {
        module
            .vars
            .iter()
            .position(|n| n == name)
            .map_or(0, |i| vars[i])
    };
    let next = Store {
        vars: store
            .vars
            .iter()
            .map(|(n, _)| (n.clone(), value(n)))
            .collect(),
        arrays: built
            .arrays
            .iter()
            .map(|r| {
                let (base, len) = (r.base as usize, r.len as usize);
                let words = mem
                    .get(base..base + len)
                    .map_or(vec![0; len], <[u32]>::to_vec);
                (r.name.clone(), words)
            })
            .collect(),
    };
    Ok(Ran {
        store: next,
        output: streams.output,
    })
}
