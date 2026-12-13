//! The programs `energy.lock` holds (#390), and their entries
//! ([`crate::energy_lock`] states the lock): every example of
//! spec/lang/examples (a program the compiler refuses has no entry), and
//! every function of the lifter's differential suite and kernel fixture
//! that the lifter lifts (one that it refuses has no entry).
//!
//! **A lifted program** is made as the lifter's tests make it
//! (crates/recant-lift/tests/support/ir.rs): the crate root compiled by
//! the toolchain's rustc for `recant_lift::llvm::RUSTC_TARGET` with
//! `recant_lift::llvm::RUSTC_FLAGS` and no
//! debug info, from the repository root, so no IR is committed. Each
//! function is a `define` of the IR with a Rust path (rustc's v0
//! symbol, [`functions`]). The module locked is the one that runs: the
//! program with the data memory (`recant_lift::wrap`) for a function that
//! touches arrays, else the scalar program. Its id is `CRATE_ROOT@PATH`.

use crate::energy_budget::Budget;
use crate::energy_cache::ProgramCache;
use crate::energy_lock::{Entry, Lock, Under};
use recant_mir::cost::{Costs, Joint, ProcId, Worst, infer, under};
use recant_mir::interp::Site;
use recant_mir::ir::Module;
use recant_mir::lower::SourceMap;
use recant_syntax::manifest::Manifest;
use std::path::Path;
use std::process::Command;

/// The examples' directory, from the repository root.
pub const EXAMPLES: &str = "spec/lang/examples";

/// The lifted crates: each root, from the repository root, and its crate
/// name.
pub const LIFTED: [(&str, &str); 2] = [
    ("crates/recant-lift-suite/src/lib.rs", "suite"),
    ("crates/recant-lift-kernels/src/lib.rs", "kernels"),
];

/// A program with its R-MIR, its worst cases and, for a native one, its
/// source and the lowering's map.
pub struct Costed {
    /// Its id in the lock.
    pub id: String,
    /// Its R-MIR.
    pub module: Module,
    /// Each procedure's worst case.
    pub costs: Costs,
    /// A native program's source and map.
    pub source: Option<(String, SourceMap)>,
    /// `main`'s worst case under a lifted program's entry contract, when
    /// the lifter states the pass count of one of its loops
    /// (`recant_mir::cost::under`, #440).
    pub contract: Option<Worst>,
}

impl Costed {
    /// The program of the checked R-MIR `module`.
    pub fn new(id: String, module: Module, source: Option<(String, SourceMap)>) -> Costed {
        let costs = infer(&module);
        Costed {
            id,
            module,
            costs,
            source,
            contract: None,
        }
    }

    /// The lifted program `l` (the module that runs: with the data memory
    /// for a function that touches arrays), with `main`'s worst case
    /// under the entry contract when the lifter states a pass count.
    pub fn lifted(id: String, l: recant_lift::Lifted) -> Costed {
        let remap = |v: usize| match &l.memory {
            Some(w) => w.var(&l, v).expect("loop counter stays in wrapped module"),
            None => v,
        };
        let caps: Vec<(usize, u64)> = l
            .trips
            .iter()
            .filter_map(|t| {
                let c = t.passes.as_ref().ok()?;
                Some((remap(t.counter), c.n))
            })
            .collect();
        let joints: Vec<Joint> = l
            .whole
            .iter()
            .map(|w| Joint {
                counters: w.counters.iter().map(|&v| remap(v)).collect(),
                n: w.n,
            })
            .collect();
        let mut c = Costed::new(id, l.memory.map_or(l.module, |w| w.module), None);
        if !caps.is_empty() || !joints.is_empty() {
            c.contract = Some(under(&c.module, &c.costs, &caps, &joints));
        }
        c
    }

    /// The source line of `site` of `p`, for a native program.
    pub fn line(&self, p: ProcId, site: Site) -> Option<u32> {
        self.source.as_ref().and_then(|(src, map)| {
            let s = map.at(p, site)?;
            Some(recant_ast::span::Lines::new(src).pos(s.span.start).line)
        })
    }

    /// The text of source line `n`, trimmed.
    pub fn text(&self, n: u32) -> &str {
        let src = self.source.as_ref().map_or("", |(s, _)| s.as_str());
        src.lines()
            .nth((n as usize).wrapping_sub(1))
            .unwrap_or("")
            .trim()
    }

    /// Where `site` of `p` is, in words: its source line, or its R-MIR
    /// block for a program with no source.
    pub fn place(&self, p: ProcId, site: Site) -> String {
        match (self.line(p, site), site) {
            (Some(n), _) => format!("line {n}"),
            (None, Site::Instr(b, k)) => format!("R-MIR block {b} statement {k}"),
            (None, Site::Head(b) | Site::Tail(b)) => format!("R-MIR block {b}"),
        }
    }

    /// The worst case of `p` under the entry contract, for a report: `main`'s
    /// counts, or the place and reason it is unbounded; `None` for any other
    /// procedure, or when the lifter states no count.
    pub fn under_contract(&self, p: ProcId) -> Option<Result<recant_mir::cost::Events, String>> {
        let w = self.contract.as_ref().filter(|_| p.is_none())?;
        Some(
            w.as_ref()
                .copied()
                .map_err(|u| format!("{}: {}", self.place(p, u.site()), u.reason(&self.module))),
        )
    }

    /// The procedures: `main`, then the table's.
    pub fn procs(&self) -> impl Iterator<Item = (ProcId, &str)> {
        let table = self.module.procs.iter().enumerate();
        std::iter::once((None, self.module.main.name.as_str()))
            .chain(table.map(|(i, p)| (Some(i), p.name.as_str())))
    }

    /// The lock entries of its procedures.
    pub fn entries(&self) -> Lock {
        self.procs()
            .map(|(p, name)| {
                let e = match self.costs.of(p) {
                    Ok(ev) => Entry::Bounded(*ev),
                    Err(u) => Entry::Unbounded(format!(
                        "{}: {}",
                        self.place(p, u.site()),
                        u.reason(&self.module)
                    )),
                };
                ((self.id.clone(), name.to_string()), e)
            })
            .collect()
    }
}

#[doc = "A costed program paired with any in-source `#[budget(...)]` limits captured during its single parse."]
pub struct ProgramBudgets {
    #[doc = "The costed program."]
    pub costed: Costed,
    #[doc = "In-source `#[budget(...)]` limits for `costed`."]
    pub budgets: Vec<Budget>,
    #[doc = "The declared data memory a run line may leave out (#2012); 0 for a lifted program, which has no run lines."]
    pub memory: usize,
}

/// The native program `file` (its id `id`), or `None` when the compiler
/// refuses it.
pub fn native(id: &str, file: &Path) -> Result<Option<Costed>, String> {
    Ok(native_program(id, file)?.map(|p| p.costed))
}

/// [`native`] with its in-source budgets and declared data memory.
pub fn native_program(id: &str, file: &Path) -> Result<Option<ProgramBudgets>, String> {
    ProgramCache::default().load_native(id, file)
}

/// The examples under `root`, by id (the path from `root`), sorted.
pub fn examples(root: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut dirs = vec![root.join(EXAMPLES)];
    while let Some(d) = dirs.pop() {
        let rd = std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        for e in rd {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == "rc") {
                let rel = p.strip_prefix(root).map_err(|e| e.to_string())?;
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The IR of the crate root `source` (from `root`) as the crate `name`.
/// Each call has its own directory (the process and a count), so calls on
/// several threads of one process do not remove each other's output.
pub fn ir(root: &Path, source: &str, name: &str) -> Result<String, String> {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("recant-energy-{name}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let out = dir.join(format!("{name}.ll"));
    // the toolchain's rustc: rustup reads rust-toolchain.toml in `root`
    let rustc = "rustc";
    let status = Command::new(rustc)
        .current_dir(root)
        .arg("--crate-type=lib")
        .args(["--crate-name", name, "--emit=llvm-ir"])
        .args(["--target", recant_lift::llvm::RUSTC_TARGET])
        .args(recant_lift::llvm::RUSTC_FLAGS)
        .args(["-C", "debuginfo=0", "-o"])
        .arg(&out)
        .arg(source)
        .status()
        .map_err(|e| format!("{rustc}: {e}"))?;
    let text = std::fs::read_to_string(&out);
    std::fs::remove_dir_all(&dir).ok();
    match status.success() {
        true => text.map_err(|e| format!("{}: {e}", out.display())),
        false => Err(format!("{rustc} --emit=llvm-ir failed on {source}")),
    }
}

/// The Rust paths of the IR's functions of crate `krate`, sorted: each
/// `define` whose symbol is a plain path in rustc's v0 mangling
/// (`_RNv`, an `Nt` per module, `C`, the crate's disambiguator, then a
/// length and a name per segment; `recant_lift::parse::names` reads the
/// same form back).
pub fn functions(ir: &str, krate: &str) -> Vec<String> {
    let mut out: Vec<String> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| {
            let at = l.find(" @_R")? + 4;
            let end = at + l[at..].find('(')?;
            demangle(&l[at..end])
        })
        .filter(|p| p.split("::").next() == Some(krate))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// The path of a v0 symbol after its `_R`, if it is a plain one: a
/// function in the value namespace, inside modules, inside a crate.
fn demangle(s: &str) -> Option<String> {
    let mut s = s.strip_prefix("Nv")?;
    let mut depth = 2;
    while let Some(r) = s.strip_prefix("Nt") {
        s = r;
        depth += 1;
    }
    s = s.strip_prefix('C')?;
    if let Some(r) = s.strip_prefix('s') {
        s = &r[r.find('_')? + 1..];
    }
    let mut segs = Vec::new();
    while !s.is_empty() {
        let digits = s.find(|c: char| !c.is_ascii_digit())?;
        let n: usize = s[..digits].parse().ok()?;
        // a `_` separates the length from a name that starts with a digit or `_`
        let r = s[digits..].strip_prefix('_').unwrap_or(&s[digits..]);
        segs.push(r.get(..n)?);
        s = &r[n..];
    }
    let plain = segs
        .iter()
        .all(|g| !g.is_empty() && g.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    (plain && segs.len() == depth).then(|| segs.join("::"))
}

/// Every lifted program of [`LIFTED`] under `root`.
pub fn lifted(root: &Path) -> Result<Vec<Costed>, String> {
    let irs: Vec<Result<String, String>> =
        recant_meter::par::each(&LIFTED, |&(source, name)| ir(root, source, name));
    let mut out = Vec::new();
    for ((source, name), ir_res) in LIFTED.iter().zip(irs) {
        let ir = ir_res?;
        let Ok(gated) = recant_lift::gate(&ir) else {
            continue;
        };
        let funcs = functions(&ir, name);
        let lifted_items = recant_meter::par::each(&funcs, |f| {
            recant_lift::lift_gated(&gated, f)
                .ok()
                .map(|l| Costed::lifted(format!("{source}@{f}"), l))
        });
        out.extend(lifted_items.into_iter().flatten());
    }
    Ok(out)
}

#[doc = "Every native program under `project` with its single-pass in-source budgets, reusing `project`, dependency manifests, and shared imports."]
pub fn project_with_budgets(project: &Manifest) -> Result<Vec<ProgramBudgets>, String> {
    let mut cache = ProgramCache::with_project(project);
    let mut out = Vec::new();
    for path in crate::test_runner::project_sources(project)? {
        let file = Path::new(&path);
        let id = file.strip_prefix(project.root()).unwrap_or(file);
        if let Some(program) = cache.load_native(&id.to_string_lossy().replace('\\', "/"), file)? {
            out.push(program);
        }
    }
    Ok(out)
}

#[doc = "Every program the lock holds under `root`, paired with any single-pass in-source budgets."]
pub fn all_with_budgets(root: &Path) -> Result<Vec<ProgramBudgets>, String> {
    let mut cache = ProgramCache::default();
    let mut out = Vec::new();
    for id in examples(root)? {
        out.extend(cache.load_native(&id, &root.join(&id))?);
    }
    for costed in lifted(root)? {
        out.push(ProgramBudgets {
            costed,
            budgets: Vec::new(),
            memory: 0,
        });
    }
    Ok(out)
}

/// Every program the lock holds, under `root`.
pub fn all(root: &Path) -> Result<Vec<Costed>, String> {
    Ok(all_with_budgets(root)?
        .into_iter()
        .map(|p| p.costed)
        .collect())
}

/// The lock of `programs`.
pub fn lock(programs: &[Costed]) -> Lock {
    programs.iter().flat_map(Costed::entries).collect()
}

/// The lock's second column of `programs`: `main`'s counts under the
/// entry contract, for each lifted program that has them bounded.
pub fn under_contract(programs: &[Costed]) -> Under {
    programs
        .iter()
        .filter_map(|c| match &c.contract {
            Some(Ok(e)) => Some(((c.id.clone(), c.module.main.name.clone()), *e)),
            _ => None,
        })
        .collect()
}
