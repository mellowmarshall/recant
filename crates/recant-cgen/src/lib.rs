#![doc = "Native C99 from R-MIR. Each procedure that `main` reaches in either direction becomes a C function over the store, with its `if` and loop regions as C `if` and `for`; `main` reads `--store` and `--input`, runs forward or `--backward`, and prints the run line `recant run` prints."]

mod expr;
mod shape;
mod stmt;
mod vars;

use recant_mir::invert;
use recant_mir::ir::{Dir, Instr, Module, Proc};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;

const RUNTIME: &str = include_str!("runtime.c");
const MAIN: &str = include_str!("main.c");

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

fn reached(m: &Module) -> Result<BTreeSet<Key>, Error> {
    let mut seen: BTreeSet<Key> = BTreeSet::new();
    let mut work: Vec<Key> = vec![(None, false), (None, true)];
    while let Some(key) = work.pop() {
        if !seen.insert(key) {
            continue;
        }
        let p = proc_of(m, key.0)?;
        for b in &p.blocks {
            for i in &b.body {
                if let Instr::Call { dir, proc, .. } = i {
                    proc_of(m, Some(*proc))?;
                    let callee = (*dir == Dir::Backward) != key.1;
                    work.push((Some(*proc), callee));
                }
            }
        }
    }
    Ok(seen)
}

fn function(m: &Module, key: Key) -> Result<String, Error> {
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
    let mut body = stmt::Body::new(&vars);
    body.nodes(&tree).map_err(fail)?;
    Ok(format!(
        "static void {}(uint32_t *restrict v)\n{{\n    (void)v;\n{}}}\n\n",
        stmt::function_name(key.0, dir(key.1)),
        body.text
    ))
}

#[doc = "The C99 translation unit of `m`: the runtime, every procedure `main` reaches forward or backward, and a `main` that runs the program and prints its run line."]
pub fn emit(m: &Module) -> Result<String, Error> {
    let keys = reached(m)?;
    let uses_memory = m.procs.iter().chain([&m.main]).any(|p| {
        p.blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Mem { .. })))
    });
    let mut out = format!(
        "{RUNTIME}\n#define RC_NVARS ((size_t){})\n#define RC_MEMORY {}\n\n",
        m.vars.len(),
        u8::from(uses_memory)
    );
    for key in &keys {
        out += &format!(
            "static void {}(uint32_t *restrict v);\n",
            stmt::function_name(key.0, dir(key.1))
        );
    }
    out.push('\n');
    for key in &keys {
        out += &function(m, *key)?;
    }
    out += MAIN;
    Ok(out)
}
