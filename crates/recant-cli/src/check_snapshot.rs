use crate::analyze_deny;
use crate::args::{CheckCmd, EnergyOpts};
use crate::check_batch::CheckCache;
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::profile_energy;
use crate::source_budget;
use crate::stages;
use recant_ast::contracts::Contracted;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::runs::{IoRun, Run};
use recant_ast::span::Span;
use recant_mir::ir::Module;
use recant_mir::lower::{SourceMap, lower_contracted};
use recant_mir::park;
use recant_syntax::contracts::{self, CapturedLayout, ImportSnapshot, ParseFileOptions};
use recant_syntax::manifest::{Error as ManifestError, Manifest};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

pub(crate) struct Input {
    pub(crate) display: String,
    pub(crate) context: PathBuf,
    pub(crate) identity: PathBuf,
    pub(crate) identity_canonical: bool,
    pub(crate) src: String,
    pub(crate) stdin: bool,
    pub(crate) unnamed_stdin: bool,
}

impl Input {
    pub(crate) fn read_file(file: &str) -> Result<Self, Exit> {
        let (context, identity, identity_canonical) = pin(file, false, false);
        let src = std::fs::read_to_string(&identity)
            .map_err(|e| stages::fail(Exit::Io, format!("{file}: {e}")))?;
        Ok(Self {
            display: file.to_owned(),
            context,
            identity,
            identity_canonical,
            src,
            stdin: false,
            unnamed_stdin: false,
        })
    }

    pub(crate) fn names_dir(file: &str) -> bool {
        match std::fs::canonicalize(file) {
            Ok(path) => std::fs::metadata(path),
            Err(_) => std::fs::metadata(file),
        }
        .is_ok_and(|m| m.is_dir())
    }

    pub(crate) fn read_file_cached(file: &str, cache: &mut CheckCache) -> Result<Self, Exit> {
        let (context, identity, identity_canonical) = pin(file, false, false);
        let src = cache
            .read_source(&identity)
            .map_err(|e| stages::fail(Exit::Io, format!("{file}: {e}")))?;
        Ok(Self {
            display: file.to_owned(),
            context,
            identity,
            identity_canonical,
            src,
            stdin: false,
            unnamed_stdin: false,
        })
    }

    pub(crate) fn read_stdin(file: &str, unnamed_stdin: bool) -> Result<Self, Exit> {
        let (context, identity, identity_canonical) = pin(file, true, unnamed_stdin);
        let src = crate::check_gate::read_stdin()?;
        Ok(Self {
            display: file.to_owned(),
            context,
            identity,
            identity_canonical,
            src,
            stdin: true,
            unnamed_stdin,
        })
    }

    #[cfg(test)]
    pub(crate) fn from_source(file: &str, src: &str, stdin: bool, unnamed_stdin: bool) -> Self {
        let (context, identity, identity_canonical) = pin(file, stdin, unnamed_stdin);
        Self {
            display: file.to_owned(),
            context,
            identity,
            identity_canonical,
            src: src.to_owned(),
            stdin,
            unnamed_stdin,
        }
    }
}

pub(crate) struct Snapshot {
    pub(crate) contracted: Contracted,
    pub(crate) module: Module,
    pub(crate) map: SourceMap,
    pub(crate) host_layout: Option<CapturedLayout>,
    pub(crate) manifest: Option<Manifest>,
    pub(crate) identity: PathBuf,
    pub(crate) runs: Option<Vec<IoRun>>,
    pub(crate) energy_params: Option<recant_energy::Params>,
    pub(crate) costed: Option<(Costed, Option<PathBuf>)>,
}

impl Snapshot {
    pub(crate) fn denied(&self) -> analyze_deny::Denied {
        analyze_deny::Denied {
            names: self.contracted.denied.clone(),
            origins: self.contracted.origins.clone(),
        }
    }

    pub(crate) fn run_deny(
        &mut self,
        file: &str,
        src: &str,
        denied: &analyze_deny::Denied,
        params: Option<&str>,
    ) -> Result<Vec<Diagnostic>, Exit> {
        let runs =
            crate::named_runs::runs_with_io_prepared(src, &self.module, self.host_layout.as_ref())
                .map_err(|e| stages::fail(Exit::Usage, format!("{file}: {e}")))?;
        let (deny_ds, energy_params) = analyze_deny::diagnostics_checked(
            (file, src),
            &self.module,
            &self.map,
            &self.contracted.arrays,
            denied,
            &runs,
            params,
        )?;
        self.runs = Some(runs);
        self.energy_params = Some(energy_params);
        Ok(deny_ds)
    }

    pub(crate) fn run_source_budgets(
        &mut self,
        file: &str,
        src: &str,
        effective: &str,
        unnamed_stdin: bool,
    ) -> Result<Vec<Diagnostic>, Exit> {
        let (id, root) = self.locate(file, unnamed_stdin);
        let costed = Costed::new(
            id,
            self.module.clone(),
            Some((effective.to_owned(), self.map.clone())),
        );
        let own = source_budget::diagnostics_checked(file, effective, &self.contracted, &costed)?;
        self.costed = Some((costed, root));
        Ok(own
            .into_iter()
            .filter(|d| d.span.end <= src.len())
            .collect())
    }

    pub(crate) fn proof_runs(&self, file: &str, effective: &str) -> Result<Vec<Run>, Exit> {
        match &self.runs {
            Some(runs) => Ok(runs.iter().map(|v| v.run.clone()).collect()),
            None => crate::named_runs::runs_with_io_prepared(
                effective,
                &self.module,
                self.host_layout.as_ref(),
            )
            .map_err(|e| stages::fail(Exit::Usage, format!("{file}: {e}")))
            .map(|runs| runs.into_iter().map(|v| v.run).collect()),
        }
    }

    pub(crate) fn with_costed_and_params<T>(
        &self,
        file: &str,
        effective: &str,
        unnamed_stdin: bool,
        params: Option<&str>,
        f: impl FnOnce(&Costed, Option<&Path>, &recant_energy::Params) -> Result<T, Exit>,
    ) -> Result<T, Exit> {
        let loaded_params;
        let energy_params = match &self.energy_params {
            Some(p) => p,
            None => {
                loaded_params = profile_energy::params(&EnergyOpts {
                    params: params.map(String::from),
                    cmos_ops: None,
                    cmos_rv32: None,
                })?
                .0;
                &loaded_params
            }
        };
        let owned_costed;
        let (costed, root) = match &self.costed {
            Some((c, root)) => (c, root.as_deref()),
            None => {
                let (id, root) = self.locate(file, unnamed_stdin);
                owned_costed = (
                    Costed::new(
                        id,
                        self.module.clone(),
                        Some((effective.to_owned(), self.map.clone())),
                    ),
                    root,
                );
                (&owned_costed.0, owned_costed.1.as_deref())
            }
        };
        f(costed, root, energy_params)
    }

    fn locate(&self, file: &str, unnamed_stdin: bool) -> (String, Option<PathBuf>) {
        let located = crate::energy_budget::locate_resolved(&self.identity, self.manifest.as_ref());
        if unnamed_stdin && located.1.is_none() {
            (file.to_owned(), None)
        } else {
            located
        }
    }
}

pub(crate) struct PreparedCheck {
    pub(crate) ds: Vec<Diagnostic>,
    pub(crate) library: bool,
    pub(crate) stub: Option<&'static str>,
    pub(crate) manifest: Option<Manifest>,
    pub(crate) snapshot: Option<Snapshot>,
}

pub(crate) struct CompilePass {
    pub(crate) contracted: Contracted,
    pub(crate) module: Module,
    pub(crate) map: SourceMap,
    pub(crate) host_layout: Option<CapturedLayout>,
}

enum CompileOutcome {
    Ok(Box<CompilePass>, ImportSnapshot),
    Err(Vec<Diagnostic>, ImportSnapshot),
}

pub(crate) fn compile_once(
    path: &Path,
    text: &str,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
    manifest: Option<Manifest>,
    known_manifests: &[Manifest],
    capture_layout: bool,
) -> Result<Result<CompilePass, (Vec<Diagnostic>, ImportSnapshot)>, Exit> {
    let empty_known = HashMap::new();
    let empty_bad = HashMap::new();
    match compile_cached(
        path,
        text,
        read,
        manifest,
        known_manifests,
        &empty_known,
        &empty_bad,
        capture_layout,
    )? {
        CompileOutcome::Ok(pass, _) => Ok(Ok(*pass)),
        CompileOutcome::Err(ds, snap) => Ok(Err((ds, snap))),
    }
}

#[allow(clippy::too_many_arguments)]
fn compile_cached(
    path: &Path,
    text: &str,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
    manifest: Option<Manifest>,
    known_manifests: &[Manifest],
    shared_manifests: &HashMap<PathBuf, Manifest>,
    shared_bad_manifests: &HashMap<PathBuf, ManifestError>,
    capture_layout: bool,
) -> Result<CompileOutcome, Exit> {
    let opts = ParseFileOptions {
        read,
        has_virtual: None,
        manifest: Some(manifest),
        known_manifests,
        capture_layout,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let parsed = match contracts::parse_file_configured_cached(
        path,
        text,
        &opts,
        shared_manifests,
        shared_bad_manifests,
    ) {
        Ok(p) => p,
        Err(err) => return Ok(CompileOutcome::Err(err.diagnostics, err.imports)),
    };
    let (module, map) = match lower_contracted(&parsed.contracted) {
        Ok(x) => x,
        Err(ds) => return Ok(CompileOutcome::Err(ds, parsed.imports)),
    };
    let park_ds = stages::checked_links(&module, |c| Ok(park::diagnostics_links(c, &map)))?;
    if !park_ds.is_empty() {
        return Ok(CompileOutcome::Err(park_ds, parsed.imports));
    }
    Ok(CompileOutcome::Ok(
        Box::new(CompilePass {
            contracted: parsed.contracted,
            module,
            map,
            host_layout: parsed.host_layout,
        }),
        parsed.imports,
    ))
}

pub(crate) fn prepare_cached(
    c: &CheckCmd,
    input: &Input,
    cache: &mut CheckCache,
) -> Result<PreparedCheck, Exit> {
    let src = input.src.as_str();
    let dir = context_dir(&input.context);
    let manifest = match cache.discover(dir) {
        Ok(m) => m,
        Err(e) => {
            let stub = c
                .library
                .then(|| crate::source_entry::library_stub(src))
                .flatten();
            return Ok(PreparedCheck {
                ds: vec![Diagnostic::new(Code::Import, Span::default(), e)],
                library: stub.is_some(),
                stub,
                manifest: None,
                snapshot: None,
            });
        }
    };
    let need_layout = crate::named_runs::has_named(src)
        && (c.prove || (!input.stdin && (src.contains('#') || src.contains("import"))));
    let path = input.context.as_path();
    let first = {
        let read = |p: &Path| cache.read_import(p);
        compile_cached(
            path,
            src,
            &read,
            manifest.clone(),
            &[],
            cache.manifests(),
            cache.bad_manifests(),
            need_layout,
        )?
    };
    let (ds, library, stub, pass) = match first {
        CompileOutcome::Ok(p, snap) => {
            cache.record_snapshot(&snap);
            (Vec::new(), false, None, Some(*p))
        }
        CompileOutcome::Err(ds, snap) => {
            cache.record_snapshot(&snap);
            if c.library
                && !ds.is_empty()
                && let Some(s) = crate::source_entry::library_stub(src)
            {
                let shimmed = format!("{src}{s}");
                let retry = {
                    let read = |p: &Path| {
                        if let Some(src) = snap.by_path().get(p) {
                            return Ok(src.clone());
                        }
                        cache.read_import(p)
                    };
                    compile_cached(
                        path,
                        &shimmed,
                        &read,
                        manifest.clone(),
                        &[],
                        cache.manifests(),
                        cache.bad_manifests(),
                        need_layout,
                    )?
                };
                let reuse_pass1 = !snap.by_path().is_empty();
                match retry {
                    CompileOutcome::Ok(p, retry_snap) => {
                        if !reuse_pass1 {
                            cache.record_snapshot(&retry_snap);
                        }
                        (Vec::new(), true, Some(s), Some(*p))
                    }
                    CompileOutcome::Err(stubbed, retry_snap) => {
                        if !reuse_pass1 {
                            cache.record_snapshot(&retry_snap);
                        }
                        let real: Vec<_> = stubbed
                            .iter()
                            .filter(|d| d.span.end <= src.len())
                            .cloned()
                            .collect();
                        let kept = if !real.is_empty() { real } else { ds };
                        (kept, true, Some(s), None)
                    }
                }
            } else {
                (ds, false, None, None)
            }
        }
    };
    let snapshot = pass.map(|p| Snapshot {
        contracted: p.contracted,
        module: p.module,
        map: p.map,
        host_layout: p.host_layout,
        manifest: manifest.clone(),
        identity: input.identity.clone(),
        runs: None,
        energy_params: None,
        costed: None,
    });
    Ok(PreparedCheck {
        ds,
        library,
        stub,
        manifest,
        snapshot,
    })
}

pub(crate) fn context_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn is_traversable_dir(path: &Path) -> bool {
    path.is_dir() && std::fs::metadata(path.join(".")).is_ok_and(|m| m.is_dir())
}

fn pin(file: &str, stdin: bool, unnamed_stdin: bool) -> (PathBuf, PathBuf, bool) {
    let context = pin_context(file, stdin);
    if stdin && unnamed_stdin {
        return (context.clone(), context, false);
    }
    match std::fs::metadata(&context).and_then(|_| std::fs::canonicalize(&context)) {
        Ok(identity) => (context, identity, true),
        Err(_) => (context.clone(), context, false),
    }
}

fn pin_context(file: &str, virtual_parent: bool) -> PathBuf {
    let path = Path::new(file);
    if file.ends_with('/')
        || file.ends_with('\\')
        || file == "."
        || file == ".."
        || file.ends_with("/.")
        || file.ends_with("\\.")
        || !matches!(path.components().next_back(), Some(Component::Normal(_)))
    {
        return path.to_path_buf();
    }
    let dir = context_dir(path);
    let Some(leaf) = path.file_name() else {
        return path.to_path_buf();
    };
    if is_traversable_dir(dir)
        && let Ok(parent) = std::fs::canonicalize(dir)
    {
        return parent.join(leaf);
    }
    if virtual_parent
        && std::fs::metadata(dir).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        && let Some(dir_text) = dir.to_str()
        && let Some(parent) = crate::args_path::resolve_path(dir_text)
    {
        return parent.join(leaf);
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests;
