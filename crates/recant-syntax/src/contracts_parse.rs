#![doc = "Configured single-pass file parsing and library-stub retry helpers for [`crate::contracts`]."]

use crate::contracts::{
    CapturedLayout, Found, ImportSnapshot, ParseFileError, ParseFileOptions, ParsedFile,
};
use recant_ast::check::check;
use recant_ast::contracts::Contracted;
use recant_ast::diag::{Code, Diagnostic};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub(crate) fn parse_file_configured_with_maps(
    path: &Path,
    src: &str,
    opts: &ParseFileOptions<'_>,
    shared_manifests: Option<&HashMap<PathBuf, crate::manifest::Manifest>>,
    shared_bad_manifests: Option<&HashMap<PathBuf, crate::manifest::Error>>,
) -> Result<ParsedFile, Box<ParseFileError>> {
    let parse_pass = |text: &str,
                      read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
                      known: Vec<crate::manifest::Manifest>,
                      bad: HashMap<PathBuf, crate::manifest::Error>| {
        crate::parse::parse_file_contracted_configured(
            path,
            text,
            read,
            opts.has_virtual,
            opts.capture_layout,
            opts.capture_doc,
            opts.manifest.clone(),
            known,
            shared_manifests,
            shared_bad_manifests,
            bad,
            crate::ParseParallelConfig { threads: 1 },
        )
    };
    let finish_stub = |mut parsed: ParsedFile, prev: ImportSnapshot| {
        if let Some(surface) = &mut parsed.doc_surface {
            crate::doc_surface::trim_stub(surface, src.len());
        }
        parsed.imports.merge(prev);
        parsed.used_stub = true;
        parsed
    };
    let merged_known = |snap: &ImportSnapshot| {
        let mut known = opts.known_manifests.to_vec();
        for m in snap.manifests() {
            if !known.iter().any(|k| k.path() == m.path()) {
                known.push(m.clone());
            }
        }
        known
    };
    let retry_with_stub =
        |orig_ds: Vec<Diagnostic>, first_snap: ImportSnapshot| match opts.library_stub {
            Some(_) if opts.keep_orig_err && orig_ds.iter().any(|d| d.code == Code::Import) => {
                Err(Box::new(ParseFileError {
                    diagnostics: orig_ds,
                    imports: first_snap,
                }))
            }
            Some(stub) => {
                let stubbed = format!("{src}{stub}");
                let read = |p: &Path| first_snap.lookup(p).unwrap_or_else(|| (opts.read)(p));
                let known = merged_known(&first_snap);
                let bad = first_snap.bad_manifests().clone();
                match parse_pass(&stubbed, &read, known, bad).and_then(finish_parsed_file_snap) {
                    Ok(parsed) => Ok(finish_stub(parsed, first_snap)),
                    Err(mut retry_err) => {
                        retry_err.imports.merge(first_snap);
                        if opts.keep_orig_err {
                            retry_err.diagnostics = orig_ds;
                        }
                        Err(retry_err)
                    }
                }
            }
            None => Err(Box::new(ParseFileError {
                diagnostics: orig_ds,
                imports: first_snap,
            })),
        };
    match parse_pass(
        src,
        opts.read,
        opts.known_manifests.to_vec(),
        HashMap::new(),
    ) {
        Ok((program, found, edition)) => {
            let checked = {
                let _check = crate::phases::check_guard();
                check(&program)
            };
            match checked {
                Ok(_) => Ok(pack_parsed_file(program, found, edition)),
                Err(orig_ds) => retry_with_stub(orig_ds, found.imported_sources),
            }
        }
        Err(err) => retry_with_stub(err.diagnostics, err.imports),
    }
}

fn finish_parsed_file_snap(
    (program, found, edition): (recant_ast::ast::Program, Found, &'static str),
) -> Result<ParsedFile, Box<ParseFileError>> {
    let checked = {
        let _check = crate::phases::check_guard();
        check(&program)
    };
    if let Err(diagnostics) = checked {
        return Err(Box::new(ParseFileError {
            diagnostics,
            imports: found.imported_sources,
        }));
    }
    Ok(pack_parsed_file(program, found, edition))
}

pub(crate) fn finish_parsed_file(
    (program, found, edition): (recant_ast::ast::Program, Found, &'static str),
) -> Result<ParsedFile, Vec<Diagnostic>> {
    check(&program)?;
    Ok(pack_parsed_file(program, found, edition))
}

pub(crate) fn pack_parsed_file(
    program: recant_ast::ast::Program,
    found: Found,
    edition: &'static str,
) -> ParsedFile {
    let imports = found.imported_sources;
    let host_layout = found.host_layout;
    let doc_surface = found.doc_surface;
    let contracted = Contracted {
        program,
        edition,
        contracts: found.list,
        denied: found.denied,
        budgets: found.budgets,
        origins: found.origins,
        borrows: found.borrows,
        declared: found.declared,
        enum_tags: found.enum_tags,
        arrays: found.arrays,
        loops: found.loops,
    };
    ParsedFile {
        contracted,
        host_layout,
        doc_surface,
        imports,
        used_stub: false,
    }
}

pub(crate) fn finish_layout_parse(
    (program, found, edition): (recant_ast::ast::Program, Found, &'static str),
) -> Result<(Contracted, Option<CapturedLayout>, ImportSnapshot), Vec<Diagnostic>> {
    let parsed = finish_parsed_file((program, found, edition))?;
    Ok((parsed.contracted, parsed.host_layout, parsed.imports))
}
