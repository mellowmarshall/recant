#![doc = "Native C99 from R-MIR. Each procedure that `main` reaches in either direction becomes a C function over the store, with its `if` and loop regions as C `if` and `for`; `main` reads `--store` and `--input`, runs forward or `--backward`, and prints the run line `recant run` prints."]

mod counted;
mod expr;
mod footprint;
mod memory;
mod select;
mod shape;
mod stmt;
mod undo;
mod vars;
mod wide_forms;
mod wide_fuse;
mod wide_lift;
mod work;
mod zero;

use recant_mir::invert;
use recant_mir::ir::{Dir, Instr, Module, Proc};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

const RUNTIME: &str = include_str!("runtime.c");
const MAIN: &str = include_str!("main.c");
const INLINE_MOST: usize = 64;

#[doc = "Why a module has no C form: the procedure and what is wrong with it."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    #[doc = "The procedure's name."]
    pub proc: String,
    #[doc = "What is wrong."]
    pub why: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "procedure `{}`: {}", self.proc, self.why)
    }
}

impl std::error::Error for Error {}

type Key = (Option<usize>, bool);

fn dir(backward: bool) -> Dir {
    if backward {
        Dir::Backward
    } else {
        Dir::Forward
    }
}

fn proc_of(m: &Module, p: Option<usize>) -> Result<&Proc, Error> {
    match p {
        None => Ok(&m.main),
        Some(i) => m.procs.get(i).ok_or_else(|| Error {
            proc: format!("#{i}"),
            why: "a call names a procedure that is not in the table".into(),
        }),
    }
}

fn reached(m: &Module) -> Result<BTreeMap<Key, Vec<Key>>, Error> {
    let mut graph: BTreeMap<Key, Vec<Key>> = BTreeMap::new();
    let mut work: Vec<Key> = vec![(None, false), (None, true)];
    while let Some(key) = work.pop() {
        if graph.contains_key(&key) {
            continue;
        }
        let p = proc_of(m, key.0)?;
        let mut callees = Vec::new();
        for b in &p.blocks {
            for i in &b.body {
                if let Instr::Call { dir, proc, .. } = i {
                    proc_of(m, Some(*proc))?;
                    callees.push((Some(*proc), (*dir == Dir::Backward) != key.1));
                }
            }
        }
        work.extend(callees.iter().copied());
        graph.insert(key, callees);
    }
    Ok(graph)
}

fn recursive(graph: &BTreeMap<Key, Vec<Key>>, key: Key) -> bool {
    let mut seen = BTreeSet::new();
    let mut work: Vec<Key> = graph[&key].clone();
    while let Some(k) = work.pop() {
        if k == key {
            return true;
        }
        if seen.insert(k) {
            work.extend(graph[&k].iter().copied());
        }
    }
    false
}

#[doc = "The storage class of a procedure's C function: a leaf of at most `INLINE_MOST` instructions is inlined at each call, so its operands stay in registers across the call site."]
fn storage(m: &Module, key: Key) -> Result<&'static str, Error> {
    let p = proc_of(m, key.0)?;
    let body = || p.blocks.iter().flat_map(|b| &b.body);
    let leaf = !body().any(|i| matches!(i, Instr::Call { .. }));
    let small = key.0.is_some() && leaf && body().count() <= INLINE_MOST;
    Ok(if small { "RC_INLINE" } else { "RC_UNUSED" })
}

fn function(m: &Module, facts: &footprint::Facts, key: Key, deep: bool) -> Result<String, Error> {
    let p = proc_of(m, key.0)?;
    let fail = |why: String| Error {
        proc: p.name.clone(),
        why,
    };
    let run: Cow<'_, Proc> = if key.1 {
        Cow::Owned(invert::proc(p))
    } else {
        Cow::Borrowed(p)
    };
    let vars = vars::Vars::of(&run, m.vars.len()).map_err(fail)?;
    let tree = shape::tree(&run).map_err(fail)?;
    let mut body = stmt::Body::new(&vars, facts, deep);
    body.nodes(&tree).map_err(fail)?;
    let (enter, leave) = if deep {
        ("    RC_ENTER();\n", "    RC_LEAVE();\n")
    } else {
        ("", "")
    };
    Ok(format!(
        "static {} void {}(uint32_t *restrict v)\n{{\n    (void)v;\n{enter}{}{leave}}}\n\n",
        storage(m, key)?,
        stmt::function_name(key.0, dir(key.1)),
        body.text
    ))
}

#[doc = "The C99 translation unit of `m`: the runtime, every procedure `main` reaches forward or backward, and a `main` that runs the program and prints its run line. With no `--store`, the native program starts with `msize` zero memory words, the size of the declared arrays."]
pub fn emit(m: &Module, msize: u32) -> Result<String, Error> {
    let graph = reached(m)?;
    let facts = footprint::Facts::of(m, msize).map_err(|why| Error {
        proc: "(module)".into(),
        why,
    })?;
    let mut out = format!(
        "{RUNTIME}\n#define RC_NVARS ((size_t){})\n#define RC_MEMORY {}\n#define RC_MSIZE ((size_t){msize})\n\n",
        m.vars.len(),
        u8::from(m.uses_memory())
    );
    for key in graph.keys() {
        out += &format!(
            "static {} void {}(uint32_t *restrict v);\n",
            storage(m, *key)?,
            stmt::function_name(key.0, dir(key.1))
        );
    }
    out.push('\n');
    for key in graph.keys() {
        out += &function(m, &facts, *key, recursive(&graph, *key))?;
    }
    out += MAIN;
    Ok(out)
}
