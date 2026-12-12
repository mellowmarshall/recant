#![doc = "Input discovery, stdin loading, shared source/manifest caching, and project parameter resolution for `recant doc`."]

use crate::cost;
use crate::doc::Args;
use crate::doc_cache::{DocCache, canonicalize_or_virtual, resolve_virtual_path};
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
    pub(crate) display_path: Option<PathBuf>,
    pub(crate) lookup_key: Option<PathBuf>,
    pub(crate) rel: String,
    pub(crate) src: Option<String>,
    pub(crate) manifest: Option<Option<Manifest>>,
}

pub(crate) struct Loaded {
    pub(crate) sources: Vec<Source>,
    pub(crate) canon_map: HashMap<PathBuf, String>,
    pub(crate) cache: DocCache,
    pub(crate) params: Params,
    pub(crate) base_label: String,
}

struct Entry {
    is_stdin: bool,
    label: String,
    parse_path: PathBuf,
    display_path: Option<PathBuf>,
    lookup_key: Option<PathBuf>,
}

pub(crate) fn valid_stdin_filepath(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('-')
        && !path.contains('\0')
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

fn dir_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

pub(crate) fn load(args: &Args) -> Result<Loaded, Exit> {
    if let Some(path) = args.stdin_filepath.as_deref()
        && fs::metadata(path).is_ok_and(|m| m.is_dir())
    {
        return Err(fail(
            Exit::Usage,
            format!("{path}: expected a file path, found a directory"),
        ));
    }

    let stdin_name = args.stdin_filepath.as_deref().unwrap_or("-");
    let stdin_virtual = args
        .stdin_filepath
        .as_deref()
        .and_then(resolve_virtual_path);
    let stdin_lookup = args
        .stdin_filepath
        .as_deref()
        .and_then(canonicalize_or_virtual);

    let disk_files = if args.paths.is_empty() {
        Vec::new()
    } else {
        discover(&args.paths, !args.stdin, stdin_virtual.as_deref())?
    };

    let mut entries: Vec<Entry> = disk_files
        .into_iter()
        .map(|(raw, canon)| Entry {
            is_stdin: false,
            label: raw.to_string_lossy().into_owned(),
            parse_path: raw,
            display_path: Some(canon.clone()),
            lookup_key: Some(canon),
        })
        .collect();
    if args.stdin {
        let parse_path = args
            .stdin_filepath
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_default();
        let entry = Entry {
            is_stdin: true,
            label: stdin_name.to_owned(),
            parse_path,
            display_path: stdin_virtual.clone(),
            lookup_key: stdin_lookup.clone(),
        };
        if let Some(slot) = entries.iter_mut().find(|e| {
            (stdin_lookup.is_some() && e.lookup_key == stdin_lookup)
                || (stdin_virtual.is_some() && e.display_path == stdin_virtual)
        }) {
            *slot = entry;
        } else {
            entries.push(entry);
        }
    }

    let rels = assign_rel_paths(&entries);
    check_unique_outputs(&entries, &rels)?;

    let mut known: Vec<Manifest> = Vec::new();
    let mut entry_manifests: Vec<Option<Manifest>> = Vec::with_capacity(entries.len());
    let mut stdin_manifest: Option<Option<Manifest>> = None;
    for entry in &entries {
        let dir = if entry.parse_path.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir_of(&entry.parse_path)
        };
        let found = Manifest::discover_reusing(dir, &known)
            .map_err(|e| fail(Exit::Diagnostics, e.to_string()))?;
        if let Some(m) = &found
            && !known.iter().any(|k| k.path() == m.path())
        {
            known.push(m.clone());
        }
        if entry.is_stdin {
            stdin_manifest = Some(found.clone());
        }
        entry_manifests.push(found);
    }

    let params_path = manifest_params(args, &entries, stdin_manifest.as_ref(), &mut known)?;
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

    let mut canon_map: HashMap<PathBuf, String> = HashMap::new();
    for (entry, rel) in entries.iter().zip(&rels) {
        if let Some(p) = &entry.lookup_key {
            canon_map.insert(p.clone(), rel.clone());
        }
        if let Some(p) = &entry.display_path {
            canon_map.insert(p.clone(), rel.clone());
        }
    }

    let mut cache = DocCache::default();
    for m in known {
        cache.insert_manifest(m);
    }
    let mut sources = Vec::with_capacity(entries.len());
    for ((entry, rel), manifest) in entries.into_iter().zip(rels).zip(entry_manifests) {
        let src = if entry.is_stdin {
            if args.stdin_filepath.is_some()
                && let Some(text) = &stdin_src
            {
                cache.insert_source(
                    &entry.parse_path,
                    entry.display_path.as_deref(),
                    entry.lookup_key.as_deref(),
                    text.clone(),
                );
            }
            stdin_src.clone()
        } else {
            None
        };
        sources.push(Source {
            label: entry.label,
            parse_path: entry.parse_path,
            display_path: entry.display_path,
            lookup_key: entry.lookup_key,
            rel,
            src,
            manifest: Some(manifest),
        });
    }
    Ok(Loaded {
        sources,
        canon_map,
        cache,
        params,
        base_label,
    })
}

fn check_unique_outputs(entries: &[Entry], rels: &[String]) -> Result<(), Exit> {
    let mut pages: HashMap<String, &str> = HashMap::new();
    for (entry, rel) in entries.iter().zip(rels) {
        let page = crate::doc_render::mod_file(rel, "md");
        if let Some(prev) = pages.insert(page.clone(), entry.label.as_str()) {
            return Err(fail(
                Exit::Usage,
                format!(
                    "duplicate documentation output `{page}` for `{prev}` and `{}`; pass a distinct `--stdin-filepath`",
                    entry.label
                ),
            ));
        }
    }
    Ok(())
}

fn manifest_params(
    args: &Args,
    entries: &[Entry],
    stdin_manifest: Option<&Option<Manifest>>,
    known: &mut Vec<Manifest>,
) -> Result<Option<String>, Exit> {
    if args.params.is_some() || args.check || args.test {
        return Ok(args.params.clone());
    }
    let from_manifest = |manifest: Option<&Manifest>| {
        crate::project::defaults(manifest, None, |m| m.energy.params.as_ref())
            .map_err(|e| fail(Exit::Usage, e))
    };
    if entries.len() == 1
        && entries[0].is_stdin
        && let Some(preloaded) = stdin_manifest
    {
        return from_manifest(preloaded.as_ref());
    }
    let dirs: Vec<&Path> = entries
        .iter()
        .filter_map(|e| {
            e.display_path
                .as_deref()
                .map(|c| c.parent().unwrap_or_else(|| Path::new("")))
        })
        .collect();
    let root = if dirs.is_empty() {
        PathBuf::from(".")
    } else {
        common_dir(&dirs)
    };
    let manifest = Manifest::discover_reusing(&root, known)
        .map_err(|e| fail(Exit::Diagnostics, e.to_string()))?;
    if let Some(m) = &manifest
        && !known.iter().any(|k| k.path() == m.path())
    {
        known.push(m.clone());
    }
    if let Some(path) = from_manifest(manifest.as_ref())? {
        return Ok(Some(path));
    }
    if args.stdin_filepath.is_some()
        && let Some(preloaded) = stdin_manifest
    {
        return from_manifest(preloaded.as_ref());
    }
    Ok(None)
}

fn discover(
    args: &[String],
    require_non_empty: bool,
    stdin_virtual: Option<&Path>,
) -> Result<Vec<(PathBuf, PathBuf)>, Exit> {
    let mut found = BTreeSet::new();
    for arg in args {
        walk(Path::new(arg), true, stdin_virtual, &mut found)?;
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

fn walk(
    path: &Path,
    explicit: bool,
    stdin_virtual: Option<&Path>,
    out: &mut BTreeSet<PathBuf>,
) -> Result<(), Exit> {
    if let Some(target_virtual) = stdin_virtual
        && resolve_virtual_path(&path.to_string_lossy()).as_deref() == Some(target_virtual)
    {
        return Ok(());
    }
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
            walk(&child, false, stdin_virtual, out)?;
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

fn rel_components(path: &Path) -> String {
    path.components()
        .filter_map(|c| match c {
            Component::Normal(seg) => Some(seg.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn assign_rel_paths(entries: &[Entry]) -> Vec<String> {
    let parents: Vec<&Path> = entries
        .iter()
        .filter_map(|e| {
            e.display_path
                .as_deref()
                .map(|c| c.parent().unwrap_or_else(|| Path::new("")))
        })
        .collect();
    let common = common_dir(&parents);
    entries
        .iter()
        .map(|e| match &e.display_path {
            Some(display) => {
                let rel = display.strip_prefix(&common).unwrap_or(display.as_path());
                rel_components(rel)
            }
            None => Path::new(&e.label)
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
            let has_virtual = |p: &Path| {
                canon_map.contains_key(p)
                    || resolve_virtual_path(&p.to_string_lossy())
                        .is_some_and(|v| canon_map.contains_key(&v))
            };
            let path = match manifest {
                Some(m) => recant_syntax::resolve_import_with_manifest_overlay(
                    parse_path,
                    m.as_ref(),
                    &raw,
                    &has_virtual,
                ),
                None => recant_syntax::resolve_import(link_base, &raw),
            }
            .unwrap_or_else(|_| parent.join(&raw));
            let text = path.to_string_lossy();
            let target = resolve_virtual_path(&text)
                .and_then(|p| canon_map.get(&p).cloned())
                .or_else(|| {
                    canonicalize_or_virtual(&text).and_then(|p| canon_map.get(&p).cloned())
                });
            Some(crate::doc::ImportDoc {
                alias: kid(imp, Rule::Identifier).map(|n| tok_text(toks, n)),
                raw,
                target,
            })
        })
        .collect()
}
