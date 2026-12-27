#![doc = "Native C99 from R-MIR. Each procedure that `main` reaches in either direction becomes a C function over the store, with its `if` and loop regions as C `if` and `for`; `main` reads `--store` and `--input`, runs forward or `--backward`, and prints the run line `recant run` prints."]
#![doc = "For spatial programs, see [`spatial`] for scheduled C99 and [`spatial_mt`] for concurrent C11 with POSIX threads."]

mod bounds;
mod counted;
mod cswap;
mod expr;
mod fixed;
mod footprint;
mod instr;
mod lanes;
mod memory;
mod memzero;
mod scratch;
mod select;
mod shape;
pub mod spatial;
pub mod spatial_abi;
pub mod spatial_mt;
mod stmt;
mod undo;
mod undo_emit;
mod undo_scan;
mod vars;
mod wide_forms;
mod wide_fuse;
mod wide_lift;
mod wide_shift;
mod work;
mod zero;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_native;
#[cfg(test)]
mod tests_opt;
#[cfg(test)]
mod tests_soundness;

use recant_mir::invert;
use recant_mir::ir::{Dir, Instr, Module, Proc};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::{self, Write};

const RUNTIME: &str = include_str!("runtime.c");
const MAIN: &str = include_str!("main.c");
const INLINE_MOST: usize = 64;
const WRAP_CALLS_MOST: usize = 32;
const WRAP_EXPANDED_MOST: usize = 160;
const ZERO_WRAP_EXPAND_MOST: usize = 1024;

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
        callees.sort_unstable();
        callees.dedup();
        work.extend(callees.iter().copied());
        graph.insert(key, callees);
    }
    Ok(graph)
}

fn recursive_set(keys: &[Key], graph: &BTreeMap<Key, Vec<Key>>) -> Vec<bool> {
    let n = keys.len();
    let adj: Vec<Vec<usize>> = keys
        .iter()
        .map(|k| {
            graph[k]
                .iter()
                .filter_map(|dst| keys.binary_search(dst).ok())
                .collect()
        })
        .collect();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut stack = Vec::with_capacity(n);
    let mut call_stack: Vec<(usize, usize)> = Vec::new();
    let mut next_index = 0usize;
    let mut is_rec = vec![false; n];
    for start in 0..n {
        if index[start] != usize::MAX {
            continue;
        }
        index[start] = next_index;
        low[start] = next_index;
        next_index += 1;
        stack.push(start);
        on_stack[start] = true;
        call_stack.push((start, 0));
        while let Some((u, edge_i)) = call_stack.pop() {
            if edge_i < adj[u].len() {
                call_stack.push((u, edge_i + 1));
                let v = adj[u][edge_i];
                if v == u {
                    is_rec[u] = true;
                }
                if index[v] == usize::MAX {
                    index[v] = next_index;
                    low[v] = next_index;
                    next_index += 1;
                    stack.push(v);
                    on_stack[v] = true;
                    call_stack.push((v, 0));
                } else if on_stack[v] {
                    low[u] = low[u].min(index[v]);
                }
            } else {
                if let Some(&(parent, _)) = call_stack.last() {
                    low[parent] = low[parent].min(low[u]);
                }
                if low[u] == index[u] {
                    let mut pos = stack.len();
                    while pos > 0 {
                        pos -= 1;
                        let w = stack[pos];
                        on_stack[w] = false;
                        if w == u {
                            break;
                        }
                    }
                    if stack.len() - pos > 1 {
                        for &w in &stack[pos..] {
                            is_rec[w] = true;
                        }
                    }
                    stack.truncate(pos);
                }
            }
        }
    }
    is_rec
}

struct FnSpec {
    key: Key,
    class: &'static str,
    deep: bool,
}

fn proc_size(p: &Proc) -> usize {
    p.blocks.iter().map(|b| b.body.len()).sum()
}

fn leaf_size(p: &Proc) -> Option<usize> {
    let mut count = 0usize;
    for b in &p.blocks {
        count += b.body.len();
        if count > INLINE_MOST || b.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
            return None;
        }
    }
    Some(count)
}

#[doc = "The storage class of a procedure's C function: a leaf of at most `INLINE_MOST` instructions, or a small loop-free memory-free wrapper calling only inlined leaves, is inlined at each call so its operands stay in registers across the call site."]
fn storage(
    p: &Proc,
    proc_idx: usize,
    leaf_sizes: &[Option<usize>],
    facts: &footprint::Facts,
    is_rec: bool,
) -> &'static str {
    if leaf_sizes[proc_idx].is_some() {
        return "RC_INLINE";
    }
    let f = facts.get(proc_idx);
    if is_rec || f.loops || f.mem.reads.ranges() != Some(&[]) || f.mem.writes.ranges() != Some(&[])
    {
        return "RC_UNUSED";
    }
    let mut raw = 0usize;
    let mut expanded = 0usize;
    for b in &p.blocks {
        raw += b.body.len();
        if raw > WRAP_CALLS_MOST {
            return "RC_UNUSED";
        }
        for i in &b.body {
            match i {
                Instr::Call { proc, .. } => {
                    let Some(sz) = leaf_sizes.get(*proc).copied().flatten() else {
                        return "RC_UNUSED";
                    };
                    expanded += sz;
                }
                _ => expanded += 1,
            }
            if expanded > WRAP_EXPANDED_MOST {
                return "RC_UNUSED";
            }
        }
    }
    "RC_INLINE"
}

fn scan_mem(tree: &[shape::Node<'_>], facts: &footprint::Facts) -> (bool, bool) {
    let (mut direct, mut callee_mem) = (false, false);
    for n in tree {
        match n {
            shape::Node::Instr(Instr::Mem { .. }) => direct = true,
            shape::Node::Instr(Instr::Call { proc, .. }) => {
                let f = facts.get(*proc);
                if f.mem.reads.ranges() != Some(&[]) || f.mem.writes.ranges() != Some(&[]) {
                    callee_mem = true;
                }
            }
            shape::Node::Instr(_) => {}
            shape::Node::If { then, els, .. } => {
                let (d1, c1) = scan_mem(then, facts);
                let (d2, c2) = scan_mem(els, facts);
                direct |= d1 || d2;
                callee_mem |= c1 || c2;
            }
            shape::Node::Loop { body, ret, .. } => {
                let (d1, c1) = scan_mem(body, facts);
                let (d2, c2) = scan_mem(ret, facts);
                direct |= d1 || d2;
                callee_mem |= c1 || c2;
            }
        }
    }
    (direct, callee_mem)
}

struct EmitCtx<'a> {
    m: &'a Module,
    rec_proc: &'a [bool],
    facts: &'a footprint::Facts,
    cswaps: &'a [Option<cswap::CswapOp>],
}

fn emit_body(
    ctx: &EmitCtx<'_>,
    vars: &vars::Vars,
    tree: &[shape::Node<'_>],
    spec: FnSpec,
    out: &mut String,
) -> Result<(), String> {
    let (direct_mem, callee_mem) = scan_mem(tree, ctx.facts);
    let restrict_mem = direct_mem && !callee_mem;
    let _ = write!(
        out,
        "static {} void {}(uint32_t *restrict v)\n{{\n    (void)v;\n",
        spec.class,
        instr::FnName(spec.key.0, dir(spec.key.1))
    );
    if restrict_mem {
        out.push_str("    uint32_t *restrict m = rc_m;\n");
    }
    if spec.deep {
        out.push_str("    RC_ENTER();\n");
    }
    let mut body = stmt::Body::new(vars, ctx.facts, ctx.cswaps, spec.deep, restrict_mem, out);
    if !spec.deep
        && !restrict_mem
        && let Some(wrap) = zero::thin_wrapper(tree, vars)?
        && !ctx.rec_proc[wrap.proc]
        && let Some(q_proc) = ctx.m.procs.get(wrap.proc)
        && proc_size(q_proc) <= ZERO_WRAP_EXPAND_MOST
    {
        body.zero_checks(&wrap.entry);
        for &w in &wrap.entry {
            body.zero_vars.insert(w);
        }
        let q_run: Cow<'_, Proc> = if wrap.dir == Dir::Backward {
            Cow::Owned(invert::proc(q_proc))
        } else {
            Cow::Borrowed(q_proc)
        };
        let q_vars = vars::Vars::of(&q_run, ctx.m.vars.len())?;
        let q_tree = shape::tree(&q_run)?;
        body.run_in(&q_vars, &q_tree)?;
        body.zero_checks(&wrap.exit);
    } else {
        body.top_nodes(tree)?;
    }
    if spec.deep {
        out.push_str("    RC_LEAVE();\n");
    }
    out.push_str("}\n\n");
    Ok(())
}

fn function(
    ctx: &EmitCtx<'_>,
    cached: footprint::CachedProc<'_>,
    spec: FnSpec,
    out: &mut String,
) -> Result<(), Error> {
    let p = proc_of(ctx.m, spec.key.0)?;
    let fail = |why: String| Error {
        proc: p.name.clone(),
        why,
    };
    if let Some((vars, tree)) = cached {
        return emit_body(ctx, &vars, &tree, spec, out).map_err(fail);
    }
    let run: Cow<'_, Proc> = if spec.key.1 {
        Cow::Owned(invert::proc(p))
    } else {
        Cow::Borrowed(p)
    };
    let vars = vars::Vars::of(&run, ctx.m.vars.len()).map_err(fail)?;
    let tree = shape::tree(&run).map_err(fail)?;
    emit_body(ctx, &vars, &tree, spec, out).map_err(fail)
}

#[doc = "The C99 translation unit of `m`: the runtime, every procedure `main` reaches forward or backward, and a `main` that runs the program and prints its run line. With no `--store`, the native program starts with `msize` zero memory words, the size of the declared arrays."]
pub fn emit(m: &Module, msize: u32) -> Result<String, Error> {
    let graph = reached(m)?;
    let (facts, mut cache) = footprint::Facts::of(m, msize).map_err(|why| Error {
        proc: "(module)".into(),
        why,
    })?;
    let cswaps: Vec<Option<cswap::CswapOp>> = cache
        .iter()
        .map(|entry| {
            entry
                .as_ref()
                .and_then(|(vars, tree)| cswap::of_proc(tree, vars))
        })
        .collect();
    let keys: Vec<Key> = graph.keys().copied().collect();
    let rec = recursive_set(&keys, &graph);
    let mut rec_proc = vec![false; m.procs.len()];
    for (&(proc, _), &r) in keys.iter().zip(&rec) {
        if let Some(i) = proc
            && r
        {
            rec_proc[i] = true;
        }
    }
    let leaf_sizes: Vec<Option<usize>> = m.procs.iter().map(leaf_size).collect();
    let mut class_of: Vec<Option<&'static str>> = vec![None; m.procs.len()];
    let classes: Vec<&'static str> = keys
        .iter()
        .map(|&(proc, _)| match proc {
            None => Ok("RC_UNUSED"),
            Some(i) => {
                if let Some(c) = class_of.get(i).copied().flatten() {
                    return Ok(c);
                }
                let c = storage(proc_of(m, Some(i))?, i, &leaf_sizes, &facts, rec_proc[i]);
                class_of[i] = Some(c);
                Ok(c)
            }
        })
        .collect::<Result<_, _>>()?;
    let cap = RUNTIME.len() + MAIN.len() + 256 + keys.len() * 256;
    let mut out = String::with_capacity(cap);
    let nvars = m.vars.len();
    let mem = u8::from(m.uses_memory());
    out.push_str(RUNTIME);
    out.push('\n');
    let _ = writeln!(out, "#define RC_NVARS ((size_t){nvars})");
    let _ = writeln!(out, "#define RC_MEMORY {mem}");
    let _ = writeln!(out, "#define RC_MSIZE ((size_t){msize})");
    out.push('\n');
    for (&key, &class) in keys.iter().zip(&classes) {
        let _ = writeln!(
            out,
            "static {class} void {}(uint32_t *restrict v);",
            instr::FnName(key.0, dir(key.1))
        );
    }
    out.push('\n');
    let ctx = EmitCtx {
        m,
        rec_proc: &rec_proc,
        facts: &facts,
        cswaps: &cswaps,
    };
    for ((&key, &class), deep) in keys.iter().zip(&classes).zip(rec) {
        let cached = match key {
            (Some(i), false) => cache[i].take(),
            _ => None,
        };
        let spec = FnSpec { key, class, deep };
        function(&ctx, cached, spec, &mut out)?;
    }
    out.push_str(MAIN);
    Ok(out)
}
