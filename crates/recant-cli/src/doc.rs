//! `recant doc` (#1118): static documentation generator for Recant modules,
//! extracting `//!` and `///` doc comments, declarations, `secret` qualifiers,
//! formal contracts, attributes, and inferred `recant-mir::cost` energy bounds.

use crate::doc_extract;
use crate::doc_input;
use crate::doc_json;
use crate::doc_render;
use crate::exit::Exit;
use crate::stages::{self, fail};
use recant_syntax::manifest::Manifest;
use std::fs;
use std::path::{Path, PathBuf};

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
    "--stdin-filepath=",
];

pub(crate) const USAGE: &str =
    "  recant doc [PATH...] [--out DIR] [--format md|html|both] [--params PARAMS] [--json]
             [--stdin-filepath PATH] (inputs: PATH|-...)
             Generate Markdown, HTML or JSON documentation from .rc files (default .),
             including //! and /// comments, contracts, secrecy, attributes and energy bounds.
             Intra-doc links [`Name`], [`Type::Item`], [`alias::Item`] and [label][`Target`]
             link to their items. Without --params, recant.toml [energy].params applies.
             - reads one source from stdin (once, after files); after -- it is a file named -.
             --stdin-filepath PATH names stdin and resolves its imports, links and project.
  recant doc [PATH...] [--check] [--deny-missing-docs] [--params PARAMS] [--json]
             [--test [--engine mir|emu|both] [--opt] [--zero-burn]] [--stdin-filepath PATH]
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
    pub(crate) stdin: bool,
    pub(crate) stdin_filepath: Option<String>,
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
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<Args, String> {
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    let val = |f| get(f).flatten();
    let stdin_filepath = val("--stdin-filepath");
    if get("--stdin-filepath").is_some() {
        let Some(path) = stdin_filepath.filter(|p| doc_input::valid_stdin_filepath(p)) else {
            return Err("--stdin-filepath needs a non-empty file path".into());
        };
        let _ = path;
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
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
    if paths.is_empty() && !stdin {
        paths.push(".".into());
    }
    Ok(Args {
        paths,
        stdin,
        stdin_filepath: stdin_filepath.map(String::from),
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
    pub(crate) parse_path: PathBuf,
    pub(crate) manifest: Option<Option<Manifest>>,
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
        events: [u64; recant_mir::cost::CLASS_COUNT],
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
    let mut loaded = doc_input::load(args)?;
    let mut modules = Vec::with_capacity(loaded.sources.len());
    for source in loaded.sources {
        modules.push(doc_extract::extract_module(
            source,
            &loaded.canon_map,
            &loaded.params,
            &mut loaded.cache,
        )?);
    }
    let set = DocSet {
        label: loaded.base_label,
        modules,
    };
    if args.check || args.test {
        return crate::doc_check::command(args, &set, &mut loaded.cache);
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

fn validate_rel_segments(rel: &str) -> Result<Vec<&str>, Exit> {
    if rel.is_empty() || rel.contains(['\\', '\0']) {
        return Err(fail(
            Exit::Usage,
            format!("invalid documentation output path `{rel}`"),
        ));
    }
    let mut segs = Vec::new();
    let mut clean = PathBuf::new();
    for seg in rel.split('/') {
        if matches!(seg, "" | "." | "..") {
            return Err(fail(
                Exit::Usage,
                format!("invalid documentation output path `{rel}`"),
            ));
        }
        segs.push(seg);
        clean.push(seg);
    }
    if segs.is_empty()
        || !clean
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return Err(fail(
            Exit::Usage,
            format!("invalid documentation output path `{rel}`"),
        ));
    }
    Ok(segs)
}

fn check_existing_dest(root: &Path, rel: &str, segs: &[&str]) -> Result<PathBuf, Exit> {
    let (file_seg, parent_segs) = segs.split_last().ok_or_else(|| {
        fail(
            Exit::Usage,
            format!("invalid documentation output path `{rel}`"),
        )
    })?;
    let mut cur = root.to_path_buf();
    let mut missing = false;
    for seg in parent_segs {
        cur.push(seg);
        if missing {
            continue;
        }
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(fail(
                        Exit::Usage,
                        format!("documentation output path `{rel}` traverses a symlink"),
                    ));
                }
                if !meta.file_type().is_dir() {
                    return Err(fail(
                        Exit::Io,
                        format!("{}: not a directory", cur.display()),
                    ));
                }
                let canon = fs::canonicalize(&cur)
                    .map_err(|e| fail(Exit::Io, format!("{}: {e}", cur.display())))?;
                if !canon.starts_with(root) {
                    return Err(fail(
                        Exit::Usage,
                        format!("documentation output path `{rel}` escapes output directory"),
                    ));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing = true,
            Err(e) => return Err(fail(Exit::Io, format!("{}: {e}", cur.display()))),
        }
    }
    cur.push(file_seg);
    if !missing {
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(fail(
                    Exit::Usage,
                    format!("documentation output path `{rel}` refuses to write through a symlink"),
                ));
            }
            Ok(meta) if !meta.file_type().is_file() => {
                return Err(fail(
                    Exit::Io,
                    format!("{}: expected a regular file", cur.display()),
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(Exit::Io, format!("{}: {e}", cur.display()))),
        }
    }
    Ok(cur)
}

fn create_safe_parents(root: &Path, rel: &str, segs: &[&str]) -> Result<(), Exit> {
    let (_, parent_segs) = segs.split_last().ok_or_else(|| {
        fail(
            Exit::Usage,
            format!("invalid documentation output path `{rel}`"),
        )
    })?;
    let mut cur = root.to_path_buf();
    for seg in parent_segs {
        cur.push(seg);
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(fail(
                    Exit::Usage,
                    format!("documentation output path `{rel}` traverses a symlink"),
                ));
            }
            Ok(meta) if !meta.file_type().is_dir() => {
                return Err(fail(
                    Exit::Io,
                    format!("{}: not a directory", cur.display()),
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&cur)
                    .map_err(|e| fail(Exit::Io, format!("{}: {e}", cur.display())))?;
            }
            Err(e) => return Err(fail(Exit::Io, format!("{}: {e}", cur.display()))),
        }
    }
    Ok(())
}

fn write_tree(dir: &Path, format: Format, json: bool, set: &DocSet) -> Result<(), Exit> {
    let mut entries: Vec<(String, String)> = Vec::new();
    if matches!(format, Format::Md | Format::Both) {
        entries.push(("index.md".into(), doc_render::render_index_md(set)));
        for m in &set.modules {
            entries.push((
                doc_render::mod_file(&m.path, "md"),
                doc_render::render_module_md(m, set),
            ));
        }
    }
    if matches!(format, Format::Html | Format::Both) {
        entries.push(("index.html".into(), doc_render::render_index_html(set)));
        for m in &set.modules {
            entries.push((
                doc_render::mod_file(&m.path, "html"),
                doc_render::render_module_html(m, set),
            ));
        }
    }
    if json {
        entries.push(("doc.json".into(), doc_json::render(set)));
    }
    let validated: Vec<Vec<&str>> = entries
        .iter()
        .map(|(rel, _)| validate_rel_segments(rel))
        .collect::<Result<_, _>>()?;
    let mut seen_rel = std::collections::HashSet::new();
    for (rel, _) in &entries {
        if !seen_rel.insert(rel.as_str()) {
            return Err(fail(
                Exit::Usage,
                format!("duplicate documentation output path `{rel}`"),
            ));
        }
    }
    fs::create_dir_all(dir).map_err(|e| fail(Exit::Io, format!("{}: {e}", dir.display())))?;
    let root =
        fs::canonicalize(dir).map_err(|e| fail(Exit::Io, format!("{}: {e}", dir.display())))?;
    let mut dests = Vec::with_capacity(entries.len());
    for ((rel, _), segs) in entries.iter().zip(&validated) {
        dests.push(check_existing_dest(&root, rel, segs)?);
    }
    for (((rel, body), segs), dest) in entries.iter().zip(&validated).zip(&dests) {
        create_safe_parents(&root, rel, segs)?;
        if fs::symlink_metadata(dest).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(fail(
                Exit::Usage,
                format!("documentation output path `{rel}` refuses to write through a symlink"),
            ));
        }
        fs::write(dest, body).map_err(|e| fail(Exit::Io, format!("{}: {e}", dest.display())))?;
    }
    Ok(())
}

impl ImportDoc {
    pub(crate) fn label(&self) -> String {
        self.alias
            .as_ref()
            .map_or_else(|| self.raw.clone(), |a| format!("{} as {a}", self.raw))
    }
}
