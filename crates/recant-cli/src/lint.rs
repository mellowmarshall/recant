mod algebraic;
mod burn;
mod cast_types;
mod catalog;
pub(crate) use catalog::RULE_VALUES;
mod cleanup;
pub(crate) mod files;
mod fix;
mod idle;
mod idle_flow;
mod modern;
mod render;
mod rules;
mod sarif;
mod statement_edit;
mod uncompute;
mod uncompute_const;
mod uncompute_scope;
mod uncompute_walk;

use crate::args_lint::LintCmd;
use crate::exit::Exit;
use crate::stages;
use recant_ast::ast::Program;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use recant_mir::ir::Module;
use recant_mir::lower::{SourceMap, lower_contracted};
use recant_mir::{park, wf};
use recant_syntax::contracts;
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rule {
    ManualUncompute,
    AvoidableBurn,
    IdlePark,
    RedundantFi,
    RedundantSkip,
    IdentityCast,
    ZeroUpdate,
    InversePair,
    UnusedConstMut,
    RedundantRotate,
    UnusedLocal,
    SelfSwap,
    DoubleSwap,
    UnusedConstLet,
    EmptyElse,
    RedundantMatchGuard,
    RedundantAssert,
    DoubleNegation,
    ZeroShift,
    EmptyWith,
    IdentityOp,
    RedundantBoolCmp,
    SelfComparison,
    IdempotentOp,
    SelfCancel,
    RedundantBoolLogic,
    NoopConstAssign,
}

struct Edit {
    span: Span,
    replacement: String,
}

struct Finding {
    rule: Rule,
    span: Span,
    message: String,
    suggestion: String,
    edit: Option<Edit>,
}

struct Checked {
    ast: Program,
    mir: Module,
    map: SourceMap,
    library: bool,
    budgets_ok: bool,
    consts: BTreeMap<String, String>,
    manifest: Option<Manifest>,
    imports: contracts::ImportSnapshot,
    layout: Option<contracts::CapturedLayout>,
}

enum Invalid {
    Source(Vec<Diagnostic>),
    Mir(Vec<wf::WfError>),
}

#[derive(Default)]
struct LintCache {
    manifests: HashMap<PathBuf, Manifest>,
    dir_manifests: HashMap<PathBuf, Result<Option<Manifest>, String>>,
    bad_manifests: HashMap<PathBuf, ManifestError>,
    by_canon: HashMap<PathBuf, String>,
    path_to_canon: HashMap<PathBuf, PathBuf>,
    read_errors: HashMap<PathBuf, String>,
}

impl LintCache {
    fn canonical_key(path: &Path) -> PathBuf {
        std::fs::canonicalize(path)
            .or_else(|_| std::path::absolute(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }

    fn record_snapshot(&mut self, snap: &contracts::ImportSnapshot) {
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

    fn record_source(&mut self, path: &Path, src: &str) {
        let canon = Self::canonical_key(path);
        self.path_to_canon.insert(path.to_path_buf(), canon.clone());
        self.by_canon.insert(canon, src.to_owned());
    }

    fn replace_source(&mut self, path: &Path, src: &str) {
        let canon = self
            .path_to_canon
            .get(path)
            .cloned()
            .unwrap_or_else(|| Self::canonical_key(path));
        self.read_errors.remove(&canon);
        self.by_canon.insert(canon.clone(), src.to_owned());
        self.path_to_canon.insert(path.to_path_buf(), canon);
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
                self.record_source(path, &src);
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
}

impl Checked {
    fn from_parsed(
        path: &Path,
        src: &str,
        stub: Option<&str>,
        manifest: Option<Manifest>,
        parsed: contracts::ParsedFile,
    ) -> Result<Self, Invalid> {
        let library = parsed.used_stub;
        let parse_src = if library {
            Cow::Owned(format!("{src}{}", stub.unwrap_or_default()))
        } else {
            Cow::Borrowed(src)
        };
        let consts = parsed
            .doc_surface
            .map(|surface| surface.const_values)
            .unwrap_or_default();
        let contracted = parsed.contracted;
        let (mir, map) = lower_contracted(&contracted).map_err(Invalid::Source)?;
        let checked = wf::check_links(&mir).map_err(Invalid::Mir)?;
        let diagnostics = park::diagnostics_links(&checked, &map);
        if !diagnostics.is_empty() {
            return Err(Invalid::Source(diagnostics));
        }
        let budgets_ok = if contracted.budgets.is_empty() {
            true
        } else {
            let file = path.to_string_lossy();
            let (id, _) = crate::energy_budget::locate_with_manifest(&file, manifest.as_ref());
            let costed = crate::energy_programs::Costed::new(
                id,
                mir.clone(),
                Some((parse_src.to_string(), map.clone())),
            );
            crate::source_budget::diagnostics_checked(&file, &parse_src, &contracted, &costed)
                .map(|ds| ds.is_empty())
                .unwrap_or(false)
        };
        Ok(Self {
            ast: contracted.program,
            mir,
            map,
            library,
            budgets_ok,
            consts,
            manifest,
            imports: parsed.imports,
            layout: parsed.host_layout,
        })
    }

    fn read_in(
        path: &Path,
        src: &str,
        cache: &mut LintCache,
        need_layout: bool,
    ) -> Result<Self, Invalid> {
        let manifest = cache.discover(path).map_err(|msg| {
            Invalid::Source(vec![Diagnostic::new(Code::Import, Span::default(), msg)])
        })?;
        let stub = crate::source_entry::library_stub(src);
        let parsed = {
            let read = |p: &Path| cache.read_import(p);
            let opts = contracts::ParseFileOptions {
                read: &read,
                has_virtual: None,
                manifest: Some(manifest.clone()),
                known_manifests: &[],
                capture_layout: need_layout && crate::named_runs::has_named(src),
                capture_doc: true,
                library_stub: stub,
                keep_orig_err: true,
            };
            contracts::parse_file_configured_cached(
                path,
                src,
                &opts,
                &cache.manifests,
                &cache.bad_manifests,
            )
        };
        let parsed = match parsed {
            Ok(parsed) => {
                cache.record_snapshot(&parsed.imports);
                parsed
            }
            Err(err) => {
                cache.record_snapshot(&err.imports);
                return Err(Invalid::Source(err.diagnostics));
            }
        };
        Self::from_parsed(path, src, stub, manifest, parsed)
    }

    pub(super) fn recheck(
        &self,
        path: &Path,
        src: &str,
        need_layout: bool,
    ) -> Result<Self, Invalid> {
        let stub = crate::source_entry::library_stub(src);
        let read = |p: &Path| self.imports.read(p);
        let opts = contracts::ParseFileOptions {
            read: &read,
            has_virtual: None,
            manifest: Some(self.manifest.clone()),
            known_manifests: self.imports.manifests(),
            capture_layout: need_layout && crate::named_runs::has_named(src),
            capture_doc: true,
            library_stub: stub,
            keep_orig_err: true,
        };
        let empty = HashMap::new();
        let parsed = contracts::parse_file_configured_cached(
            path,
            src,
            &opts,
            &empty,
            self.imports.bad_manifests(),
        )
        .map_err(|err| Invalid::Source(err.diagnostics))?;
        Self::from_parsed(path, src, stub, self.manifest.clone(), parsed)
    }
}

pub(crate) fn command(c: &LintCmd) -> Result<Exit, Exit> {
    let mut inputs: Vec<(PathBuf, bool)> = files::discover(&c.paths)?
        .into_iter()
        .map(|path| (path, false))
        .collect();
    if c.stdin {
        inputs.push((c.stdin_filepath.as_deref().unwrap_or("-").into(), true));
    }
    let params = idle::params(c.params.as_deref())?;
    let mut report = render::Report::default();
    let mut errors = false;
    let mut diffs = String::new();
    let mut cache = LintCache::default();
    let need_layout = c.fix || c.diff;
    for (path, stdin) in &inputs {
        let filename = path.to_string_lossy();
        let original = if *stdin {
            let mut source = String::new();
            std::io::stdin()
                .lock()
                .read_to_string(&mut source)
                .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))?;
            source
        } else {
            cache
                .read_source(path)
                .map_err(|e| stages::fail(Exit::Io, format!("{filename}: {e}")))?
        };
        let checked = match Checked::read_in(path, &original, &mut cache, need_layout) {
            Ok(checked) => checked,
            Err(Invalid::Source(ds)) => {
                stages::report(&filename, &ds, &original);
                errors = true;
                continue;
            }
            Err(Invalid::Mir(es)) => {
                for error in es {
                    warn!("{filename}: R-MIR: {error}");
                }
                errors = true;
                continue;
            }
        };
        let fixed = fix::lint(path, &original, checked, params.as_ref(), c, &mut report);
        match fixed {
            Some(src) if c.diff && src != original => {
                diffs.push_str(&recant_fmt::unified_diff(&filename, &original, &src));
            }
            Some(src) if !c.diff && !stdin => {
                files::replace(path, &original, &src)?;
                cache.replace_source(path, &src);
            }
            _ => {}
        }
    }
    if c.diff {
        stages::say(&diffs)?;
        let ok = !errors && diffs.is_empty() && report.remaining() == 0;
        if report.remaining() > 0 {
            eprint!("{}", report.unfixed_human());
        }
        return Ok(if ok { Exit::Ok } else { Exit::Diagnostics });
    }
    let ok = !errors && report.remaining() == 0;
    stages::say(&report.output(inputs.len(), ok, c.format))?;
    Ok(if ok { Exit::Ok } else { Exit::Diagnostics })
}

pub(crate) fn session(path: &Path, src: &str) -> Result<(String, String), String> {
    let mut cache = LintCache::default();
    let checked = match Checked::read_in(path, src, &mut cache, false) {
        Ok(checked) => checked,
        Err(Invalid::Source(ds)) => return Err(recant_syntax::render::human_all(&ds, src)),
        Err(Invalid::Mir(es)) => {
            let lines: Vec<String> = es.iter().map(|e| format!("R-MIR: {e}")).collect();
            return Err(lines.join("\n"));
        }
    };
    let options = LintCmd {
        paths: Vec::new(),
        fix: false,
        diff: false,
        format: crate::sarif::OutputFormat::Json,
        rules: Rule::ALL.to_vec(),
        params: None,
        stdin: false,
        stdin_filepath: None,
    };
    let mut report = render::Report::default();
    fix::lint(path, src, checked, None, &options, &mut report);
    Ok(report.session())
}
