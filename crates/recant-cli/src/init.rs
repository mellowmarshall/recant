//! Initialize a Recant project.

use crate::agent_docs_ref;
use crate::init_templates::{AGENT_STARTER_TEST, Template};
use crate::{exit::Exit, stages};
use recant_syntax::edition::{DEFAULT_EDITION, MODERN_EDITION, is_supported};
use recant_syntax::manifest::{FILE, Manifest};
use recant_syntax::render::string;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[doc = "The destination, package name, edition, template, and agent mode of a new project."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    dir: PathBuf,
    name: Option<String>,
    edition: &'static str,
    template: Template,
    agent: bool,
    json: bool,
}

fn value<'a>(flag: &str, parts: &mut impl Iterator<Item = &'a String>) -> Result<&'a str, String> {
    match parts.next() {
        Some(v) if !v.trim().is_empty() && !v.starts_with('-') => Ok(v),
        _ => Err(format!("{flag} requires a value")),
    }
}

fn once<T>(slot: &mut Option<T>, flag: &str, value: T) -> Result<(), String> {
    if slot.replace(value).is_some() {
        return Err(format!("{flag} is given twice"));
    }
    Ok(())
}

fn edition(name: &str) -> Result<&'static str, String> {
    [DEFAULT_EDITION, MODERN_EDITION]
        .into_iter()
        .find(|e| *e == name && is_supported(e))
        .ok_or_else(|| format!("unsupported edition {name:?}: use 2026 or 2027"))
}

pub(crate) fn parse(args: &[String]) -> Result<Option<crate::args::Cmd>, String> {
    if matches!(args, [flag] if matches!(flag.as_str(), "-h" | "--help")) {
        return Ok(None);
    }
    let (mut dir, mut name, mut ed, mut template, mut agent, mut json) =
        (None, None, None, None, None, None);
    let mut positional = false;
    let mut parts = args.iter();
    while let Some(arg) = parts.next() {
        match arg.as_str() {
            "--" if !positional => positional = true,
            "--name" if !positional => {
                once(&mut name, "--name", value("--name", &mut parts)?.to_owned())?;
            }
            "--edition" if !positional => {
                once(
                    &mut ed,
                    "--edition",
                    edition(value("--edition", &mut parts)?)?,
                )?;
            }
            "--template" if !positional => {
                let raw = value("--template", &mut parts)?;
                let t = Template::parse(raw).ok_or_else(|| {
                    format!(
                        "unknown template {raw:?}: use {}",
                        Template::NAMES.join(", ")
                    )
                })?;
                once(&mut template, "--template", t)?;
            }
            "--agent" if !positional => once(&mut agent, "--agent", ())?,
            "--json" if !positional => once(&mut json, "--json", ())?,
            flag if !positional && flag.starts_with('-') => {
                return Err(format!("init takes no flag {flag:?}"));
            }
            path if dir.is_none() => dir = Some(PathBuf::from(path)),
            path => return Err(format!("a second project directory {path:?}")),
        }
    }
    let agent = agent.is_some();
    let template = template.unwrap_or(Template::Minimal);
    let edition = ed.unwrap_or(if agent {
        MODERN_EDITION
    } else {
        template.default_edition()
    });
    if agent && edition != MODERN_EDITION {
        return Err(format!("--agent requires edition \"{MODERN_EDITION}\""));
    }
    if template != Template::Minimal && edition != MODERN_EDITION {
        return Err(format!(
            "template {:?} requires edition \"{MODERN_EDITION}\"",
            template.name()
        ));
    }
    Ok(Some(crate::args::Cmd::Init(Args {
        dir: dir.unwrap_or_else(|| PathBuf::from(".")),
        name,
        edition,
        template,
        agent,
        json: json.is_some(),
    })))
}

fn make_dirs(path: &Path, follow: bool, made: &mut Vec<PathBuf>) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            let is_dir = if follow { path.is_dir() } else { meta.is_dir() };
            return if is_dir {
                Ok(())
            } else {
                Err(format!("{}: not a directory", path.display()))
            };
        }
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) => {}
        Err(e) => return Err(format!("{}: {e}", path.display())),
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        make_dirs(parent, true, made)?;
    }
    match fs::create_dir(path) {
        Ok(()) => {
            made.push(path.to_path_buf());
            Ok(())
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            let is_dir = if follow {
                path.is_dir()
            } else {
                fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
            };
            if is_dir {
                Ok(())
            } else {
                Err(format!("{}: not a directory", path.display()))
            }
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write_new(path: &Path, text: &str) -> Result<(), String> {
    let mut file = File::create_new(path).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            format!("{} already exists", path.display())
        } else {
            format!("{}: {e}", path.display())
        }
    })?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| {
            drop(fs::remove_file(path));
            format!("{}: {e}", path.display())
        })
}

fn package_name(args: &Args) -> Result<String, String> {
    if let Some(name) = &args.name {
        return Ok(name.clone());
    }
    let absolute = std::path::absolute(&args.dir).map_err(|e| e.to_string())?;
    let dir = fs::canonicalize(&absolute).unwrap_or(absolute);
    Ok(dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("recant-project")
        .to_owned())
}

fn scaffold(args: &Args, name: &str) -> Result<Vec<&'static str>, String> {
    let manifest_path = args.dir.join(FILE);
    let quoted = string(name).replace('\u{7f}', "\\u007f");
    let manifest = format!(
        "[package]\nname = {quoted}\nversion = \"0.1.0\"\nedition = \"{}\"\n\n\
         [test]\nroots = [\"src\", \"tests\"]\n",
        args.edition
    );
    Manifest::parse(&manifest_path, &manifest).map_err(|e| e.to_string())?;
    let agents_md = args
        .agent
        .then(|| agent_docs_ref::render_project_agents_md(name));
    let skill_md = args
        .agent
        .then(|| agent_docs_ref::render_project_skill_md(name));
    let mut files = vec![(FILE, manifest.as_str())];
    files.extend(args.template.sources(args.edition).iter().copied());
    if args.agent {
        if !args.template.has_test_file() {
            files.push(("tests/starter.rc", AGENT_STARTER_TEST));
        }
        if let Some(ref text) = agents_md {
            files.push(("AGENTS.md", text.as_str()));
        }
        if let Some(ref text) = skill_md {
            files.push(("SKILL.md", text.as_str()));
        }
    }
    let mut made = Vec::new();
    let mut created = Vec::new();
    let result = make_dirs(&args.dir, true, &mut made)
        .and_then(|()| {
            ["src", "tests"]
                .into_iter()
                .try_for_each(|dir| make_dirs(&args.dir.join(dir), false, &mut made))
        })
        .and_then(|()| {
            files.iter().try_for_each(|(file, text)| {
                let path = args.dir.join(file);
                write_new(&path, text)?;
                created.push(path);
                Ok(())
            })
        });
    if let Err(e) = result {
        created
            .iter()
            .rev()
            .for_each(|path| drop(fs::remove_file(path)));
        made.iter().rev().for_each(|dir| drop(fs::remove_dir(dir)));
        return Err(e);
    }
    let mut names: Vec<&'static str> = files.iter().map(|(file, _)| *file).collect();
    names.sort_unstable();
    Ok(names)
}

fn json(args: &Args, name: &str, files: &[&str]) -> String {
    let files: Vec<String> = files.iter().map(|f| string(f)).collect();
    let agent_field = if args.agent { ",\"agent\":true" } else { "" };
    format!(
        "{{\"schema\":\"recant.init.v1\",\"ok\":true,\"dir\":{},\"name\":{},\"edition\":{},\"template\":{},\"files\":[{}]{agent_field}}}\n",
        string(&args.dir.to_string_lossy()),
        string(name),
        string(args.edition),
        string(args.template.name()),
        files.join(",")
    )
}

pub(crate) fn command(args: &Args) -> Result<Exit, Exit> {
    let name = package_name(args).map_err(|e| stages::fail(Exit::Io, e))?;
    let files = scaffold(args, &name).map_err(|e| stages::fail(Exit::Io, e))?;
    let text = if args.json {
        json(args, &name, &files)
    } else if args.agent {
        format!(
            "Initialized Recant project in {} (template {}, edition {}, agent)\n",
            args.dir.display(),
            args.template.name(),
            args.edition
        )
    } else {
        format!(
            "Initialized Recant project in {} (template {}, edition {})\n",
            args.dir.display(),
            args.template.name(),
            args.edition
        )
    };
    stages::say(&text)?;
    Ok(Exit::Ok)
}
