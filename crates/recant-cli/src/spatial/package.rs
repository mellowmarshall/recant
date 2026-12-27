use super::args::Args;
use crate::{exit::Exit, stages::fail};
use recant_syntax::render::string;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

pub(super) fn stem(args: &Args) -> Result<&str, Exit> {
    if args.stdin {
        return Ok("spatial");
    }
    Path::new(&args.file)
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| fail(Exit::Usage, "expected a source file name"))
}

fn directory(dir: &Path) -> io::Result<()> {
    let mut path = PathBuf::new();
    for part in dir.components() {
        path.push(part);
        if !matches!(part, Component::Normal(_)) {
            continue;
        }
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if !path.symlink_metadata()?.is_dir() {
                    return Err(io::Error::other(format!(
                        "{} is not a directory or is a symlink",
                        path.display()
                    )));
                }
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub(super) fn write(args: &Args, files: &[(String, &str)]) -> Result<String, Exit> {
    let out = args
        .out
        .as_deref()
        .ok_or_else(|| fail(Exit::Usage, "missing --out DIR"))?;
    let dir = Path::new(out);
    if dir.components().any(|c| c == Component::ParentDir) {
        return Err(fail(Exit::Usage, "--out must not contain '..'"));
    }
    directory(dir).map_err(|e| fail(Exit::Io, format!("{out}: {e}")))?;
    let mut created = Vec::new();
    for (name, data) in files {
        let path = dir.join(name);
        let result = File::create_new(&path).and_then(|mut f| {
            created.push(path.clone());
            f.write_all(data.as_bytes())
        });
        if let Err(e) = result {
            for file in created {
                let _ = fs::remove_file(file);
            }
            return Err(fail(Exit::Io, format!("{}: {e}", path.display())));
        }
    }
    let names: Vec<_> = files.iter().map(|(name, _)| name.as_str()).collect();
    Ok(if args.json {
        format!(
            r#""out":{},"files":{}"#,
            string(out),
            recant_syntax::laws::strings(&names)
        )
    } else {
        format!("Wrote {} in {out}", names.join(", "))
    })
}
