//! `recant doc` (#1118): static documentation generator for Recant modules,
//! extracting `//!` and `///` doc comments, declarations, `secret` qualifiers,
//! formal contracts, attributes, and inferred `recant-mir::cost` energy bounds.

use crate::cost;
use crate::doc_extract;
use crate::doc_json;
use crate::doc_render;
use crate::exit::Exit;
use crate::profile_energy;
use crate::stages::{self, fail};
use recant_mir::cost::Events;
use recant_syntax::manifest::Manifest;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(crate) const FLAGS: &[&str] = &[
    "--out=",
    "--format=",
    "--params=",
    "--json",
    "--check",
    "--test",
    "--deny-missing-docs",
    "--engine=",
    "--opt",
    "--zero-burn",
];

pub(crate) const USAGE: &str =
    "  recant doc [PATH...] [--out DIR] [--format md|html|both] [--params PARAMS] [--json]
             Generate Markdown, HTML or JSON documentation from .rc files (default .),
             including //! and /// comments, contracts, secrecy, attributes and energy bounds.
             Intra-doc links [`Name`], [`Type::Item`], [`alias::Item`] and [label][`Target`]
             link to their items. Without --params, recant.toml [energy].params applies.
  recant doc [PATH...] [--check] [--deny-missing-docs] [--params PARAMS] [--json]
             [--test [--engine mir|emu|both] [--opt] [--zero-burn]]
             --check reports broken intra-doc links and doc coverage of modules and items.
             --deny-missing-docs implies --check and fails when a module or item has no docs.
             --test runs fenced recant or rc code blocks in docs: each must check and pass
             its // run: lines; `ignore` skips a block, `no_run` only checks it, `zero_burn`
             requires zero burn/unburn instructions in that block, `compile_fail` requires
             its check to fail and `compile_fail(CODE)` requires it to report each listed
             diagnostic code (unknown modifiers and `compile_fail` + `zero_burn` fail).
             Backtick and tilde fences work.
             --engine (default mir), --opt and --zero-burn run doc-tests as recant test does.
";

/// Output format for `recant doc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Markdown (`index.md` and per-module `.md` files).
    Md,
    /// Self-contained static HTML (`index.html` and per-module `.html` files).
    Html,
    /// Both Markdown and HTML trees.
    Both,
}

/// Parsed arguments for `recant doc`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub(crate) paths: Vec<String>,
    pub(crate) out: Option<String>,
    pub(crate) format: Format,
    pub(crate) params: Option<String>,
    pub(crate) json: bool,
    pub(crate) check: bool,
    pub(crate) test: bool,
    pub(crate) deny_missing: bool,
    pub(crate) engine: crate::args_test::Engines,
    pub(crate) opt: bool,
    pub(crate) zero_burn: bool,
}

pub(crate) fn parse_args<'a>(
    mut paths: Vec<String>,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<Args, String> {
    let val = |f| get(f).flatten();
    let out = val("--out").map(String::from);
    let json = get("--json").is_some();
    let (check, test, deny_missing) = (
        get("--check").is_some(),
        get("--test").is_some(),
        get("--deny-missing-docs").is_some(),
    );
    if !test
        && let Some(flag) = ["--engine", "--opt", "--zero-burn"]
            .into_iter()
            .find(|f| get(f).is_some())
    {
        return Err(format!("`{flag}` requires --test"));
    }
    let engine = match val("--engine") {
        None | Some("mir") => crate::args_test::Engines::Mir,
        Some("emu") => crate::args_test::Engines::Emu,
        Some("both") => crate::args_test::Engines::Both,
        Some(e) => return Err(format!("unknown engine `{e}`: mir, emu or both")),
    };
    if check || test || deny_missing {
        for flag in ["--out", "--format"] {
            if get(flag).is_some() {
                return Err(format!(
                    "`{flag}` cannot be combined with --check, --test or --deny-missing-docs"
                ));
            }
        }
    }
    let format = match val("--format") {
        Some("md") => Format::Md,
        Some("html") => Format::Html,
        Some("both") => Format::Both,
        Some(f) => return Err(format!("unknown format `{f}`: md, html or both")),
        None if out.is_some() => Format::Both,
        None => Format::Md,
    };
    if out.is_none() && !json && format == Format::Both {
        return Err("`--format both` requires `--out DIR`".into());
    }
    if paths.is_empty() {
        paths.push(".".into());
    }
    Ok(Args {
        paths,
        out,
        format,
        params: val("--params").map(String::from),
        json,
        check: check || deny_missing,
        test,
        deny_missing,
        engine,
        opt: get("--opt").is_some(),
        zero_burn: get("--zero-burn").is_some(),
    })
}

pub(crate) struct DocSet {
    pub(crate) label: String,
    pub(crate) modules: Vec<ModuleDoc>,
}

pub(crate) struct ModuleDoc {
    pub(crate) path: String,
    pub(crate) file: String,
    pub(crate) source: String,
    pub(crate) title: String,
    pub(crate) doc: Option<String>,
    pub(crate) edition: Option<String>,
    pub(crate) imports: Vec<ImportDoc>,
    pub(crate) consts: Vec<ConstDoc>,
    pub(crate) aliases: Vec<ConstDoc>,
    pub(crate) structs: Vec<StructDoc>,
    pub(crate) enums: Vec<EnumDoc>,
    pub(crate) arrays: Vec<ArrayDoc>,
    pub(crate) globals: Vec<GlobalDoc>,
    pub(crate) const_fns: Vec<ConstFnDoc>,
    pub(crate) const_asserts: Vec<ConstAssertDoc>,
    pub(crate) procs: Vec<ProcDoc>,
}

pub(crate) struct ConstFnDoc {
    pub(crate) name: String,
    pub(crate) signature: String,
    pub(crate) doc: Option<String>,
    pub(crate) line: u32,
}

pub(crate) struct ConstAssertDoc {
    pub(crate) expr: String,
    pub(crate) message: Option<String>,
    pub(crate) doc: Option<String>,
    pub(crate) line: u32,
}

pub(crate) struct ImportDoc {
    pub(crate) alias: Option<String>,
    pub(crate) raw: String,
    pub(crate) target: Option<String>,
}

pub(crate) struct ConstDoc {
    pub(crate) name: String,
    pub(crate) expr: String,
    pub(crate) value: Option<String>,
    pub(crate) doc: Option<String>,
    pub(crate) line: u32,
}

pub(crate) struct EnumDoc {
    pub(crate) signature: String,
    pub(crate) name: String,
    pub(crate) variants: Vec<String>,
    pub(crate) doc: Option<String>,
    pub(crate) line: u32,
}

pub(crate) struct StructDoc {
    pub(crate) signature: String,
    pub(crate) name: String,
    pub(crate) fields: Vec<FieldDoc>,
    pub(crate) doc: Option<String>,
    pub(crate) line: u32,
}

pub(crate) struct FieldDoc {
    pub(crate) name: String,
    pub(crate) ty: String,
    pub(crate) secret: bool,
}

pub(crate) struct ArrayDoc {
    pub(crate) name: String,
    pub(crate) ty: String,
    pub(crate) elem_ty: String,
    pub(crate) len: String,
    pub(crate) secret: bool,
    pub(crate) doc: Option<String>,
    pub(crate) line: u32,
}

pub(crate) struct GlobalDoc {
    pub(crate) name: String,
    pub(crate) ty: String,
    pub(crate) secret: bool,
    pub(crate) doc: Option<String>,
    pub(crate) line: u32,
}

pub(crate) struct ParamDoc {
    pub(crate) name: String,
    pub(crate) ty: String,
    pub(crate) secret: bool,
    pub(crate) sig: String,
}

pub(crate) struct LoopDoc {
    pub(crate) line: u32,
    pub(crate) invariants: Vec<String>,
    pub(crate) decreases: Option<String>,
}

pub(crate) struct BudgetDoc {
    pub(crate) class: String,
    pub(crate) limit: u64,
}

pub(crate) enum CostDoc {
    Bounded {
        tier: Option<&'static str>,
        events: [u64; 6],
        aj_lo: f64,
        aj_hi: f64,
        label: String,
    },
    Unbounded {
        reason: String,
    },
}

pub(crate) struct ProcDoc {
    pub(crate) name: String,
    pub(crate) signature: String,
    pub(crate) params: Vec<ParamDoc>,
    pub(crate) doc: Option<String>,
    pub(crate) line: u32,
    pub(crate) requires: Vec<String>,
    pub(crate) ensures: Vec<String>,
    pub(crate) loops: Vec<LoopDoc>,
    pub(crate) deny: Vec<String>,
    pub(crate) budgets: Vec<BudgetDoc>,
    pub(crate) cost: Option<CostDoc>,
}

pub(crate) fn command(args: &Args) -> Result<Exit, Exit> {
    let files = discover(&args.paths)?;
    let (params, _) = profile_energy::params(&crate::args::EnergyOpts {
        params: manifest_params(args, &files)?,
        cmos_ops: None,
        cmos_rv32: None,
    })?;
    let (_, base_label) =
        cost::priced(&params, &Events::default()).map_err(|e| fail(Exit::Usage, e))?;
    let rels = assign_rel_paths(&files);
    let canon_map: HashMap<PathBuf, String> = files
        .iter()
        .zip(&rels)
        .map(|((_, canon), rel)| (canon.clone(), rel.clone()))
        .collect();
    let mut modules = Vec::with_capacity(files.len());
    for ((raw, canon), rel) in files.iter().zip(&rels) {
        modules.push(doc_extract::extract_module(
            raw, canon, rel, &canon_map, &params,
        )?);
    }
    let set = DocSet {
        label: base_label,
        modules,
    };
    if args.check || args.test {
        return crate::doc_check::command(args, &set);
    }
    if let Some(dir) = &args.out {
        write_tree(Path::new(dir), args.format, args.json, &set)?;
    }
    if args.json {
        stages::say(&doc_json::render(&set))?;
    } else if args.out.is_none() {
        let text = match args.format {
            Format::Md | Format::Both => doc_render::render_stdout_md(&set),
            Format::Html => doc_render::render_stdout_html(&set),
        };
        stages::say(&text)?;
    }
    Ok(Exit::Ok)
}

fn manifest_params(args: &Args, files: &[(PathBuf, PathBuf)]) -> Result<Option<String>, Exit> {
    if args.params.is_some() || args.check || args.test {
        return Ok(args.params.clone());
    }
    let manifest =
        Manifest::discover(&root(files)).map_err(|e| fail(Exit::Diagnostics, e.to_string()))?;
    crate::project::defaults(manifest.as_ref(), None, |m| m.energy.params.as_ref())
        .map_err(|e| fail(Exit::Usage, e))
}

fn write_tree(dir: &Path, format: Format, json: bool, set: &DocSet) -> Result<(), Exit> {
    let put = |rel: &str, body: String| -> Result<(), Exit> {
        let dest = dir.join(rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| fail(Exit::Io, format!("{}: {e}", parent.display())))?;
        }
        fs::write(&dest, body).map_err(|e| fail(Exit::Io, format!("{}: {e}", dest.display())))
    };
    if matches!(format, Format::Md | Format::Both) {
        put("index.md", doc_render::render_index_md(set))?;
        for m in &set.modules {
            put(
                &doc_render::mod_file(&m.path, "md"),
                doc_render::render_module_md(m, set),
            )?;
        }
    }
    if matches!(format, Format::Html | Format::Both) {
        put("index.html", doc_render::render_index_html(set))?;
        for m in &set.modules {
            put(
                &doc_render::mod_file(&m.path, "html"),
                doc_render::render_module_html(m, set),
            )?;
        }
    }
    if json {
        put("doc.json", doc_json::render(set))?;
    }
    Ok(())
}

fn discover(args: &[String]) -> Result<Vec<(PathBuf, PathBuf)>, Exit> {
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
    if out.is_empty() {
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

fn root(files: &[(PathBuf, PathBuf)]) -> PathBuf {
    let parents: Vec<&Path> = files
        .iter()
        .map(|(_, c)| c.parent().unwrap_or_else(|| Path::new("")))
        .collect();
    common_dir(&parents)
}

fn assign_rel_paths(files: &[(PathBuf, PathBuf)]) -> Vec<String> {
    let common = root(files);
    files
        .iter()
        .map(|(_, canon)| {
            let rel = canon.strip_prefix(&common).unwrap_or(canon.as_path());
            rel.to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
                .to_string()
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

impl ImportDoc {
    pub(crate) fn label(&self) -> String {
        self.alias
            .as_ref()
            .map_or_else(|| self.raw.clone(), |a| format!("{} as {a}", self.raw))
    }
}
