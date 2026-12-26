use crate::analyze_deny;
use crate::args::EnergyOpts;
use crate::args_check::CheckCmd;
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
use std::path::{Path, PathBuf};

mod input;
pub(crate) use input::{Input, context_dir};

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
    pub(crate) imports: ImportSnapshot,
    pub(crate) mir_us: u64,
    pub(crate) snapshot: Option<Snapshot>,
}

pub(crate) struct CompilePass {
    pub(crate) contracted: Contracted,
    pub(crate) module: Module,
    pub(crate) map: SourceMap,
    pub(crate) host_layout: Option<CapturedLayout>,
}

enum CompileOutcome {
    Ok(Box<CompilePass>, ImportSnapshot, u64),
    Err(Vec<Diagnostic>, ImportSnapshot, u64),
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
        CompileOutcome::Ok(pass, _, _) => Ok(Ok(*pass)),
        CompileOutcome::Err(ds, snap, _) => Ok(Err((ds, snap))),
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
        Err(err) => return Ok(CompileOutcome::Err(err.diagnostics, err.imports, 0)),
    };
    let mir_start = std::time::Instant::now();
    let (module, map) = match lower_contracted(&parsed.contracted) {
        Ok(x) => x,
        Err(ds) => {
            let us = u64::try_from(mir_start.elapsed().as_micros()).unwrap_or(u64::MAX);
            return Ok(CompileOutcome::Err(ds, parsed.imports, us));
        }
    };
    let park_ds = stages::checked_links(&module, |c| Ok(park::diagnostics_links(c, &map)))?;
    let mir_us = u64::try_from(mir_start.elapsed().as_micros()).unwrap_or(u64::MAX);
    if !park_ds.is_empty() {
        return Ok(CompileOutcome::Err(park_ds, parsed.imports, mir_us));
    }
    Ok(CompileOutcome::Ok(
        Box::new(CompilePass {
            contracted: parsed.contracted,
            module,
            map,
            host_layout: parsed.host_layout,
        }),
        parsed.imports,
        mir_us,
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
                imports: ImportSnapshot::default(),
                mir_us: 0,
                snapshot: None,
            });
        }
    };
    let need_layout = crate::named_runs::has_named(src)
        && ((c.prove && !c.fast)
            || (!input.stdin && (src.contains('#') || src.contains("import"))));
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
    let (ds, library, stub, pass, imports, mir_us) = match first {
        CompileOutcome::Ok(p, snap, mir_us) => {
            cache.record_snapshot(&snap);
            (Vec::new(), false, None, Some(*p), snap, mir_us)
        }
        CompileOutcome::Err(ds, snap, mir_us) => {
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
                    CompileOutcome::Ok(p, retry_snap, retry_us) => {
                        if !reuse_pass1 {
                            cache.record_snapshot(&retry_snap);
                        }
                        let kept_snap = if reuse_pass1 { snap } else { retry_snap };
                        (
                            Vec::new(),
                            true,
                            Some(s),
                            Some(*p),
                            kept_snap,
                            mir_us.saturating_add(retry_us),
                        )
                    }
                    CompileOutcome::Err(stubbed, retry_snap, retry_us) => {
                        if !reuse_pass1 {
                            cache.record_snapshot(&retry_snap);
                        }
                        let real: Vec<_> = stubbed
                            .iter()
                            .filter(|d| d.span.end <= src.len())
                            .cloned()
                            .collect();
                        let kept = if !real.is_empty() { real } else { ds };
                        let kept_snap = if reuse_pass1 { snap } else { retry_snap };
                        (
                            kept,
                            true,
                            Some(s),
                            None,
                            kept_snap,
                            mir_us.saturating_add(retry_us),
                        )
                    }
                }
            } else {
                (ds, false, None, None, snap, mir_us)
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
        imports,
        mir_us,
        snapshot,
    })
}

#[cfg(test)]
mod tests;
