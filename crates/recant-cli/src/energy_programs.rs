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
use crate::energy_lock::{Entry, Lock, Under};
use recant_mir::cost::{Costs, Joint, ProcId, Worst, infer, under};
use recant_mir::interp::Site;
use recant_mir::ir::Module;
use recant_mir::lower::{SourceMap, lower_contracted};
use recant_syntax::contracts::{self, ImportSnapshot, ParseFileOptions};
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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
}

#[derive(Default)]
struct ProgramCache {
    manifests: HashMap<PathBuf, Manifest>,
    dir_manifests: HashMap<PathBuf, Result<Option<Manifest>, String>>,
    bad_manifests: HashMap<PathBuf, ManifestError>,
    by_canon: HashMap<PathBuf, String>,
    path_to_canon: HashMap<PathBuf, PathBuf>,
    read_errors: HashMap<PathBuf, String>,
}

impl ProgramCache {
    fn with_project(project: &Manifest) -> Self {
        let mut cache = Self::default();
        cache
            .manifests
            .insert(project.path().to_path_buf(), project.clone());
        cache
    }

    fn canonical_key(path: &Path) -> PathBuf {
        std::fs::canonicalize(path)
            .or_else(|_| std::path::absolute(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }

    fn record_snapshot(&mut self, snap: &ImportSnapshot) {
        for manifest in snap.manifests() {
            self.manifests
                .entry(manifest.path().to_path_buf())
                .or_insert_with(|| manifest.clone());
        }
        for (path, err) in snap.bad_manifests() {
            self.bad_manifests
                .entry(path.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, err) in snap.read_errors() {
            self.read_errors
                .entry(key.clone())
                .or_insert_with(|| err.clone());
        }
        for (key, src) in snap.by_key() {
            self.by_canon
                .entry(key.clone())
                .or_insert_with(|| src.clone());
        }
        for (path, src) in snap.by_path() {
            let canon = match self.path_to_canon.get(path) {
                Some(canon) => canon.clone(),
                None => {
                    let canon = Self::canonical_key(path);
                    self.path_to_canon.insert(path.clone(), canon.clone());
                    canon
                }
            };
            self.by_canon.entry(canon).or_insert_with(|| src.clone());
        }
    }

    fn lookup_key(&self, key: &Path) -> Option<Result<String, String>> {
        if let Some(src) = self.by_canon.get(key) {
            return Some(Ok(src.clone()));
        }
        self.read_errors.get(key).cloned().map(Err)
    }

    fn read_cached(&self, path: &Path) -> Option<Result<String, String>> {
        if let Some(canon) = self.path_to_canon.get(path)
            && let Some(hit) = self.lookup_key(canon)
        {
            return Some(hit);
        }
        if let Some(hit) = self.lookup_key(path) {
            return Some(hit);
        }
        self.lookup_key(&Self::canonical_key(path))
    }

    fn read_import(&self, path: &Path) -> std::io::Result<String> {
        match self.read_cached(path) {
            Some(Ok(src)) => Ok(src),
            Some(Err(err)) => Err(std::io::Error::other(err)),
            None => std::fs::read_to_string(path),
        }
    }

    fn read_source(&mut self, path: &Path) -> std::io::Result<String> {
        match self.read_cached(path) {
            Some(Ok(src)) => return Ok(src),
            Some(Err(err)) => return Err(std::io::Error::other(err)),
            None => {}
        }
        match std::fs::read_to_string(path) {
            Ok(src) => {
                let canon = Self::canonical_key(path);
                self.path_to_canon.insert(path.to_path_buf(), canon.clone());
                self.by_canon.insert(canon, src.clone());
                Ok(src)
            }
            Err(err) => {
                let canon = Self::canonical_key(path);
                self.path_to_canon.insert(path.to_path_buf(), canon.clone());
                self.read_errors.insert(canon, err.to_string());
                Err(err)
            }
        }
    }

    fn discover(&mut self, path: &Path) -> Result<Option<Manifest>, String> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let abs = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        let key = std::fs::canonicalize(&abs).unwrap_or(abs);
        if let Some(cached) = self.dir_manifests.get(&key) {
            return cached.clone();
        }
        let res = match Manifest::discover_cached(
            &key,
            &[],
            Some(&self.manifests),
            None,
            &mut self.bad_manifests,
        ) {
            Ok(found) => {
                if let Some(manifest) = &found {
                    self.manifests
                        .entry(manifest.path().to_path_buf())
                        .or_insert_with(|| manifest.clone());
                }
                Ok(found)
            }
            Err(err) => Err(err.to_string()),
        };
        self.dir_manifests.insert(key, res.clone());
        res
    }

    fn load_native(&mut self, id: &str, file: &Path) -> Result<Option<ProgramBudgets>, String> {
        let src = self
            .read_source(file)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let Ok(manifest) = self.discover(file) else {
            return Ok(None);
        };
        let parsed = {
            let read = |p: &Path| self.read_import(p);
            let opts = ParseFileOptions {
                read: &read,
                has_virtual: None,
                manifest: Some(manifest),
                known_manifests: &[],
                capture_layout: false,
                capture_doc: false,
                library_stub: None,
                keep_orig_err: false,
            };
            contracts::parse_file_configured_cached(
                file,
                &src,
                &opts,
                &self.manifests,
                &self.bad_manifests,
            )
        };
        let parsed = match parsed {
            Ok(parsed) => {
                self.record_snapshot(&parsed.imports);
                parsed
            }
            Err(err) => {
                self.record_snapshot(&err.imports);
                return Ok(None);
            }
        };
        let Ok((m, map)) = lower_contracted(&parsed.contracted) else {
            return Ok(None);
        };
        let clean = recant_mir::wf::check_links(&m)
            .ok()
            .is_some_and(|c| recant_mir::park::diagnostics_links(&c, &map).is_empty());
        if !clean {
            return Ok(None);
        }
        let costed = Costed::new(id.to_string(), m, Some((src, map)));
        let source_text = costed.source.as_ref().map_or("", |(s, _)| s.as_str());
        let budgets =
            crate::source_budget::read_contracted(id, source_text, &parsed.contracted, &costed);
        Ok(Some(ProgramBudgets { costed, budgets }))
    }
}

/// The native program `file` (its id `id`), or `None` when the compiler
/// refuses it.
pub fn native(id: &str, file: &Path) -> Result<Option<Costed>, String> {
    let mut cache = ProgramCache::default();
    Ok(cache.load_native(id, file)?.map(|p| p.costed))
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
