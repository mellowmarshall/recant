#![doc = "Input discovery, stdin loading, and project parameter resolution for `recant doc`."]

use crate::cost;
use crate::doc::Args;
use crate::exit::Exit;
use crate::profile_energy;
use crate::stages::fail;
use recant_energy::Params;
use recant_mir::cost::Events;
use recant_syntax::manifest::Manifest;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(crate) struct Source {
    pub(crate) label: String,
    pub(crate) parse_path: PathBuf,
    pub(crate) canon: Option<PathBuf>,
    pub(crate) rel: String,
    pub(crate) src: Option<String>,
    pub(crate) manifest: Option<Option<Manifest>>,
}

pub(crate) struct Loaded {
    pub(crate) sources: Vec<Source>,
    pub(crate) canon_map: HashMap<PathBuf, String>,
    pub(crate) params: Params,
    pub(crate) base_label: String,
}

pub(crate) fn valid_stdin_filepath(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('-')
        && !matches!(path.rsplit(['/', '\\']).next(), Some("" | "." | ".."))
        && Path::new(path).file_name().is_some()
}

fn read_stdin(display: &str) -> Result<String, Exit> {
    std::io::read_to_string(std::io::stdin().lock()).map_err(|e| {
        let label = if display == "-" {
            "stdin".to_owned()
        } else {
            format!("{display} (stdin)")
        };
        fail(Exit::Io, format!("{label}: {e}"))
    })
}

fn resolve_virtual_path(raw: &str) -> Option<PathBuf> {
    let path = Path::new(raw);
    let file_name = path.file_name()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy())
        .unwrap_or(std::borrow::Cow::Borrowed("."));
    Some(crate::args_path::resolve_path(&parent)?.join(file_name))
}

fn canonicalize_or_virtual(raw: &str) -> Option<PathBuf> {
    fs::canonicalize(raw)
        .ok()
        .or_else(|| resolve_virtual_path(raw))
}

pub(crate) fn load(args: &Args) -> Result<Loaded, Exit> {
    let disk_files = if args.paths.is_empty() {
        Vec::new()
    } else {
        discover(&args.paths, !args.stdin)?
    };
    let stdin_name = args.stdin_filepath.as_deref().unwrap_or("-");
    let stdin_canon = args
        .stdin_filepath
        .as_deref()
        .and_then(canonicalize_or_virtual);
    let stdin_manifest = if args.stdin {
        Some(crate::project::configuration(stdin_name)?)
    } else {
        None
    };

    let mut entries: Vec<(bool, String, PathBuf, Option<PathBuf>)> = disk_files
        .into_iter()
        .map(|(raw, canon)| {
            let label = raw.to_string_lossy().into_owned();
            (false, label, raw, Some(canon))
        })
        .collect();
    if args.stdin {
        let parse_path = match args.stdin_filepath.as_deref() {
            Some(path) => PathBuf::from(path),
            None => PathBuf::new(),
        };
        if let Some(canon) = &stdin_canon
            && let Some(slot) = entries
                .iter_mut()
                .find(|(_, _, _, existing)| existing.as_ref() == Some(canon))
        {
            *slot = (true, stdin_name.to_owned(), parse_path, Some(canon.clone()));
        } else {
            entries.push((true, stdin_name.to_owned(), parse_path, stdin_canon));
        }
    }

    let (params_path, root_manifest) = manifest_params(args, &entries, stdin_manifest.as_ref())?;
    let (params, _) = profile_energy::params(&crate::args::EnergyOpts {
        params: params_path,
        cmos_ops: None,
        cmos_rv32: None,
    })?;
    let (_, base_label) =
        cost::priced(&params, &Events::default()).map_err(|e| fail(Exit::Usage, e))?;

    let stdin_src = if args.stdin {
        Some(read_stdin(stdin_name)?)
    } else {
        None
    };

    let rels = assign_rel_paths(&entries);
    let canon_map: HashMap<PathBuf, String> = entries
        .iter()
        .zip(&rels)
        .filter_map(|((_, _, _, canon), rel)| canon.as_ref().map(|c| (c.clone(), rel.clone())))
        .collect();

    let mut known: Vec<Manifest> = Vec::new();
    for m in stdin_manifest
        .as_ref()
        .and_then(|m| m.as_ref())
        .into_iter()
        .chain(root_manifest.as_ref())
    {
        if !known.iter().any(|k| k.path() == m.path()) {
            known.push(m.clone());
        }
    }
    let mut sources = Vec::with_capacity(entries.len());
    for ((is_stdin, label, parse_path, canon), rel) in entries.into_iter().zip(rels) {
        let (src, manifest) = if is_stdin {
            (stdin_src.clone(), stdin_manifest.clone())
        } else {
            let dir = parse_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let found = Manifest::discover_reusing(dir, &known).ok();
            if let Some(Some(m)) = &found
                && !known.iter().any(|k| k.path() == m.path())
            {
                known.push(m.clone());
            }
            (None, found)
        };
        sources.push(Source {
            label,
            parse_path,
            canon,
            rel,
            src,
            manifest,
        });
    }
    Ok(Loaded {
        sources,
        canon_map,
        params,
        base_label,
    })
}

fn manifest_params(
    args: &Args,
    entries: &[(bool, String, PathBuf, Option<PathBuf>)],
    stdin_manifest: Option<&Option<Manifest>>,
) -> Result<(Option<String>, Option<Manifest>), Exit> {
    if args.params.is_some() || args.check || args.test {
        return Ok((args.params.clone(), None));
    }
    if entries.len() == 1
        && entries[0].0
        && let Some(preloaded) = stdin_manifest
    {
        let path = crate::project::defaults(preloaded.as_ref(), None, |m| m.energy.params.as_ref())
            .map_err(|e| fail(Exit::Usage, e))?;
        return Ok((path, preloaded.clone()));
    }
    let dirs: Vec<&Path> = entries
        .iter()
        .filter_map(|(_, _, _, canon)| {
            canon
                .as_deref()
                .map(|c| c.parent().unwrap_or_else(|| Path::new("")))
        })
        .collect();
    let root = if dirs.is_empty() {
        PathBuf::from(".")
    } else {
        common_dir(&dirs)
    };
    let existing: Vec<Manifest> = stdin_manifest
        .and_then(|m| m.as_ref())
        .cloned()
        .into_iter()
        .collect();
    let manifest = Manifest::discover_reusing(&root, &existing)
        .map_err(|e| fail(Exit::Diagnostics, e.to_string()))?;
    let path = crate::project::defaults(manifest.as_ref(), None, |m| m.energy.params.as_ref())
        .map_err(|e| fail(Exit::Usage, e))?;
    Ok((path, manifest))
}

fn discover(args: &[String], require_non_empty: bool) -> Result<Vec<(PathBuf, PathBuf)>, Exit> {
    let mut found = BTreeSet::new();
    for arg in args {
        walk(Path::new(arg), true, &mut found)?;
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in found {
        let canon = fs::canonicalize(&path)
            .map_err(|e| fail(Exit::Io, format!("{}: {e}", path.display())))?;
        if seen.insert(canon.clone()) {
            out.push((path, canon));
        }
    }
    if out.is_empty() && require_non_empty {
        return Err(fail(
            Exit::Usage,
            "no .rc files found in the selected paths",
        ));
    }
    Ok(out)
}

fn walk(path: &Path, explicit: bool, out: &mut BTreeSet<PathBuf>) -> Result<(), Exit> {
    let kind = fs::symlink_metadata(path)
        .map_err(|e| fail(Exit::Io, format!("{}: {e}", path.display())))?
        .file_type();
    let rc = path.extension().is_some_and(|e| e == "rc");
    if kind.is_symlink() && !explicit && !rc {
        return Ok(());
    }
    let target = if kind.is_symlink() {
        fs::metadata(path)
            .map_err(|e| fail(Exit::Io, format!("{}: {e}", path.display())))?
            .file_type()
    } else {
        kind
    };
    if target.is_dir() {
        let excluded = path
            .file_name()
            .is_some_and(|n| n == "target" || n.as_encoded_bytes().starts_with(b"."));
        if !explicit && (kind.is_symlink() || excluded) {
            return Ok(());
        }
        let mut children: Vec<PathBuf> = fs::read_dir(path)
            .map_err(|e| fail(Exit::Io, format!("{}: {e}", path.display())))?
            .map(|e| e.map(|de| de.path()))
            .collect::<Result<_, _>>()
            .map_err(|e| fail(Exit::Io, format!("{}: {e}", path.display())))?;
        children.sort();
        for child in children {
            walk(&child, false, out)?;
        }
    } else if target.is_file() && rc {
        out.insert(path.to_owned());
    } else if explicit {
        return Err(fail(
            Exit::Usage,
            format!("{}: expected a .rc file or directory", path.display()),
        ));
    }
    Ok(())
}

fn assign_rel_paths(entries: &[(bool, String, PathBuf, Option<PathBuf>)]) -> Vec<String> {
    let parents: Vec<&Path> = entries
        .iter()
        .filter_map(|(_, _, _, canon)| {
            canon
                .as_deref()
                .map(|c| c.parent().unwrap_or_else(|| Path::new("")))
        })
        .collect();
    let common = common_dir(&parents);
    entries
        .iter()
        .map(|(_, label, _, canon)| match canon {
            Some(canon) => {
                let rel = canon.strip_prefix(&common).unwrap_or(canon.as_path());
                rel.to_string_lossy()
                    .replace('\\', "/")
                    .trim_start_matches('/')
                    .to_string()
            }
            None => Path::new(label)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "-".to_owned()),
        })
        .collect()
}

fn common_dir(dirs: &[&Path]) -> PathBuf {
    let Some((first, rest)) = dirs.split_first() else {
        return PathBuf::new();
    };
    let mut comps: Vec<Component<'_>> = first.components().collect();
    for d in rest {
        let other: Vec<Component<'_>> = d.components().collect();
        let keep = comps.iter().zip(&other).take_while(|(a, b)| a == b).count();
        comps.truncate(keep);
    }
    comps.into_iter().collect()
}

pub(crate) fn extract_imports(
    tree: &recant_syntax::engine::Cst,
    toks: &[recant_syntax::lexer::Token],
    parse_path: &Path,
    link_base: &Path,
    manifest: Option<&Option<Manifest>>,
    canon_map: &HashMap<PathBuf, String>,
) -> Vec<crate::doc::ImportDoc> {
    use crate::doc_extract::{header_kids, kid, strip_quotes, tok_text};
    use recant_syntax::grammar::Rule;
    let parent = link_base.parent().unwrap_or_else(|| Path::new(""));
    header_kids(tree, Rule::ImportDeclaration)
        .into_iter()
        .filter_map(|imp| {
            let lit = kid(imp, Rule::StringLiteral)?;
            let raw = strip_quotes(&toks.get(lit.start)?.text)?;
            let path = match manifest {
                Some(m) => {
                    recant_syntax::resolve_import_with_manifest(parse_path, m.as_ref(), &raw)
                }
                None => recant_syntax::resolve_import(link_base, &raw),
            }
            .unwrap_or_else(|_| parent.join(&raw));
            let target = canonicalize_or_virtual(&path.to_string_lossy())
                .and_then(|p| canon_map.get(&p).cloned());
            Some(crate::doc::ImportDoc {
                alias: kid(imp, Rule::Identifier).map(|n| tok_text(toks, n)),
                raw,
                target,
            })
        })
        .collect()
}
