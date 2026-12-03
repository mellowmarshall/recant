//! Initialize a Recant project.

use crate::{exit::Exit, stages};
use recant_syntax::edition::DEFAULT_EDITION;
use recant_syntax::manifest::{FILE, Manifest};
use recant_syntax::render::string;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const MAIN: &str = "// run: [0] -> [1]\n// run: [4294967295] -> [0]\n\n\
x\n\nprocedure main\n  ensures x == old(x) + 1\n  x += 1\n";

/// The destination and optional package name for an initialized project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    dir: PathBuf,
    name: Option<String>,
}

pub(crate) fn parse(args: &[String]) -> Result<Option<crate::args::Cmd>, String> {
    if matches!(args, [flag] if matches!(flag.as_str(), "-h" | "--help")) {
        return Ok(None);
    }
    let mut dir = None;
    let mut name = None;
    let mut positional = false;
    let mut parts = args.iter();
    while let Some(arg) = parts.next() {
        match arg.as_str() {
            "--" if !positional => positional = true,
            "--name" if !positional && name.is_none() => {
                let value = parts.next().ok_or("--name requires a package name")?;
                if value.trim().is_empty() || value.starts_with('-') {
                    return Err("--name requires a package name".into());
                }
                name = Some(value.clone());
            }
            "--name" if !positional => return Err("--name is given twice".into()),
            flag if !positional && flag.starts_with('-') => {
                return Err(format!("init takes no flag {flag:?}"));
            }
            path if dir.is_none() => dir = Some(PathBuf::from(path)),
            path => return Err(format!("a second project directory {path:?}")),
        }
    }
    Ok(Some(crate::args::Cmd::Init(Args {
        dir: dir.unwrap_or_else(|| PathBuf::from(".")),
        name,
    })))
}

fn make_dir(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            if fs::symlink_metadata(path)?.is_dir() {
                Ok(())
            } else {
                Err(e)
            }
        }
        other => other,
    }
}

fn create(path: &Path) -> Result<File, String> {
    File::create_new(path).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            format!("{} already exists", path.display())
        } else {
            format!("{}: {e}", path.display())
        }
    })
}

fn scaffold(args: &Args) -> Result<(), String> {
    let manifest_path = args.dir.join(FILE);
    match fs::symlink_metadata(&manifest_path) {
        Ok(_) => return Err(format!("{} already exists", manifest_path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", manifest_path.display())),
    }
    let absolute = std::path::absolute(&args.dir).map_err(|e| e.to_string())?;
    let default_dir = fs::canonicalize(&absolute).unwrap_or(absolute);
    let name = args
        .name
        .as_deref()
        .or_else(|| default_dir.file_name().and_then(|n| n.to_str()))
        .unwrap_or("recant-project");
    let name = string(name).replace('\u{7f}', "\\u007f");
    let manifest = format!(
        "[package]\nname = {name}\nversion = \"0.1.0\"\nedition = \"{DEFAULT_EDITION}\"\n\n\
         [test]\nroots = [\"src\", \"tests\"]\n"
    );
    Manifest::parse(&manifest_path, &manifest).map_err(|e| e.to_string())?;
    fs::create_dir_all(&args.dir).map_err(|e| format!("{}: {e}", args.dir.display()))?;
    for dir in ["src", "tests"] {
        let path = args.dir.join(dir);
        make_dir(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    let mut config = create(&manifest_path)?;
    let source = args.dir.join("src/main.rc");
    let result = create(&source).and_then(|mut file| {
        let result = file
            .write_all(MAIN.as_bytes())
            .map_err(|e| format!("{}: {e}", source.display()))
            .and_then(|()| {
                config
                    .write_all(manifest.as_bytes())
                    .map_err(|e| format!("{}: {e}", manifest_path.display()))
            });
        drop(file);
        if result.is_err() {
            let _ = fs::remove_file(&source);
        }
        result
    });
    drop(config);
    if result.is_err() {
        let _ = fs::remove_file(&manifest_path);
    }
    result
}

pub(crate) fn command(args: &Args) -> Result<Exit, Exit> {
    scaffold(args).map_err(|e| stages::fail(Exit::Io, e))?;
    stages::say(&format!(
        "Initialized Recant project in {}\n",
        args.dir.display()
    ))?;
    Ok(Exit::Ok)
}
