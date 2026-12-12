use crate::analyze_deny;
use crate::args::{CheckCmd, EnergyOpts};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::profile_energy;
use crate::project;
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
use recant_syntax::manifest::Manifest;
use std::path::{Path, PathBuf};

pub(crate) struct Snapshot {
    pub(crate) contracted: Contracted,
    pub(crate) module: Module,
    pub(crate) map: SourceMap,
    pub(crate) host_layout: Option<CapturedLayout>,
    pub(crate) manifest: Option<Manifest>,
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
            file,
            src,
            &self.module,
            &self.map,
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
        let (id, root) = locate(file, unnamed_stdin, self.manifest.as_ref());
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
                let (id, root) = locate(file, unnamed_stdin, self.manifest.as_ref());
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
}

pub(crate) struct PreparedCheck {
    pub(crate) ds: Vec<Diagnostic>,
    pub(crate) library: bool,
    pub(crate) stub: Option<&'static str>,
    pub(crate) manifest: Option<Manifest>,
    pub(crate) snapshot: Option<Snapshot>,
}

struct CompilePass {
    contracted: Contracted,
    module: Module,
    map: SourceMap,
    host_layout: Option<CapturedLayout>,
}

fn compile_once(
    path: &Path,
    text: &str,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
    manifest: Option<Manifest>,
    known_manifests: &[Manifest],
    capture_layout: bool,
) -> Result<Result<CompilePass, (Vec<Diagnostic>, ImportSnapshot)>, Exit> {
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
    let parsed = match contracts::parse_file_configured(path, text, &opts) {
        Ok(p) => p,
        Err(err) => return Ok(Err((err.diagnostics, err.imports))),
    };
    let (module, map) = match lower_contracted(&parsed.contracted) {
        Ok(x) => x,
        Err(ds) => return Ok(Err((ds, parsed.imports))),
    };
    let park_ds = stages::checked(&module, |c| Ok(park::diagnostics(c, &map)))?;
    if !park_ds.is_empty() {
        return Ok(Err((park_ds, parsed.imports)));
    }
    Ok(Ok(CompilePass {
        contracted: parsed.contracted,
        module,
        map,
        host_layout: parsed.host_layout,
    }))
}

pub(crate) fn prepare(
    c: &CheckCmd,
    file: &str,
    src: &str,
    stdin: bool,
) -> Result<PreparedCheck, Exit> {
    let manifest = match project::for_file(file) {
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
        && (c.prove || (!stdin && (src.contains('#') || src.contains("import"))));
    let path = Path::new(file);
    let read_fs = |p: &Path| std::fs::read_to_string(p);
    let first = compile_once(path, src, &read_fs, manifest.clone(), &[], need_layout)?;
    let (ds, library, stub, pass) = match first {
        Ok(p) => (Vec::new(), false, None, Some(p)),
        Err((ds, snap)) => {
            if c.library
                && !ds.is_empty()
                && let Some(s) = crate::source_entry::library_stub(src)
            {
                let shimmed = format!("{src}{s}");
                let read_snap = |p: &Path| snap.read(p);
                match compile_once(
                    path,
                    &shimmed,
                    &read_snap,
                    manifest.clone(),
                    snap.manifests(),
                    need_layout,
                )? {
                    Ok(p) => (Vec::new(), true, Some(s), Some(p)),
                    Err((stubbed, _)) => {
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

pub(crate) fn locate(
    file: &str,
    unnamed_stdin: bool,
    manifest: Option<&Manifest>,
) -> (String, Option<PathBuf>) {
    if unnamed_stdin {
        return crate::cost::located_path_with_manifest(file, true, manifest);
    }
    crate::energy_budget::locate_with_manifest(&anchored(file), manifest)
}

fn anchored(file: &str) -> String {
    let path = Path::new(file);
    let dir = (path.parent().filter(|d| !d.as_os_str().is_empty())).unwrap_or(".".as_ref());
    match (path.exists(), std::fs::canonicalize(dir), path.file_name()) {
        (false, Ok(dir), Some(name)) => dir.join(name).to_string_lossy().into_owned(),
        _ => file.to_owned(),
    }
}

#[cfg(test)]
mod tests;
