#![doc = "Call-stack summaries and atomic flamegraph exports for a single run."]

use std::cmp::Reverse;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use recant_emu::profile_arch::ArchKind;
use recant_emu::profile_stack::{StackCounts, StackPath, StackProfile};

use crate::cli_args::{Input, Opts};

const ESTIMATE: &str = "[I] UNCALIBRATED";

/// PISA counts completed instructions. Both adiabatic targets use the
/// same relative opcode weights in the stack profiler.
pub const TARGETS: [(&str, ArchKind, &str); 5] = [
    ("pisa", ArchKind::PisaT, "[A]"),
    ("2lal", ArchKind::Adiabatic2Lal, ESTIMATE),
    ("s2lal", ArchKind::Adiabatic2Lal, ESTIMATE),
    ("rtwo", ArchKind::Rtwo8Phase, ESTIMATE),
    ("optical", ArchKind::OpticalMzi, ESTIMATE),
];

/// Stable sorting preserves lexical path order for ties.
pub fn top_stacks(p: &StackProfile) -> Vec<(&StackPath, &StackCounts)> {
    let mut rows: Vec<_> = p.paths.iter().collect();
    rows.sort_by_key(|(_, row)| Reverse(row.self_steps));
    rows.truncate(10);
    rows
}

/// Print the same ranked stacks and model totals as the JSON summary.
pub fn print(p: &StackProfile) {
    println!(
        "stack profile: {} steps, max depth {}, final depth {}, {} frames, {} truncated calls",
        p.total_steps,
        p.max_stack_depth,
        p.final_stack_depth,
        p.paths.len(),
        p.truncated_paths
    );
    for (path, row) in top_stacks(p) {
        println!(
            "  {}  self={} inclusive={} calls={}",
            path.join(";"),
            row.self_steps,
            row.inclusive_steps,
            row.calls
        );
    }
    println!("dynamic costs (relative units):");
    for (name, arch, provenance) in TARGETS {
        println!(
            "  {name}: {} {provenance} ({})",
            arch.cost(&p.root().inclusive_opcodes),
            arch.name()
        );
    }
}

/// Resolve the parent even for a new file. Never replace a link, special
/// file or directory with a regular output file.
fn destination(path: &Path) -> io::Result<PathBuf> {
    if path.to_string_lossy().ends_with(std::path::is_separator) {
        return Err(io::Error::other("expected a file name"));
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(io::Error::other("expected a regular file")),
        Ok(meta) if meta.permissions().readonly() => {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("expected a file name"))?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent.canonicalize()?.join(name))
}

struct Staged<'a> {
    path: &'a Path,
    temp: PathBuf,
    published: bool,
}

impl<'a> Staged<'a> {
    fn write(path: &'a Path, data: &str, outputs: &[Option<&Path>]) -> io::Result<Self> {
        let (temp, mut file) = (0..32)
            .find_map(|i| {
                let name = format!(".recant-emu-{}-{i}.tmp", std::process::id());
                if outputs
                    .iter()
                    .flatten()
                    .any(|p| p.file_name() == Some(name.as_ref()))
                {
                    return None;
                }
                let temp = path.with_file_name(name);
                match File::create_new(&temp) {
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => None,
                    result => Some(result.map(|file| (temp, file))),
                }
            })
            .ok_or_else(|| io::Error::other("could not reserve a temporary file"))??;
        let staged = Self {
            path,
            temp,
            published: false,
        };
        file.write_all(data.as_bytes())?;
        file.sync_all()?;
        Ok(staged)
    }

    fn publish(mut self) -> io::Result<()> {
        fs::rename(&self.temp, self.path)?;
        self.published = true;
        Ok(())
    }
}

impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if !self.published {
            let _ = fs::remove_file(&self.temp);
        }
    }
}

/// Check destination types and aliases before executing the program.
pub fn check_paths(o: &Opts) -> Result<(), String> {
    let folded = o.flamegraph_folded.as_deref();
    let svg = o.flamegraph_svg.as_deref();
    if folded.is_none() && svg.is_none() {
        return Ok(());
    }
    let source = match &o.input {
        Input::File(path) => Some(fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?),
        Input::Stdin => None,
    };
    let mut destinations = Vec::new();
    for path in [folded, svg].into_iter().flatten() {
        let dest = destination(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if source.as_ref() == Some(&dest) || destinations.contains(&dest) {
            return Err(format!(
                "{}: input and flamegraphs need distinct paths",
                path.display()
            ));
        }
        destinations.push(dest);
    }
    Ok(())
}

/// Stage both files before publishing either. Each rename is atomic.
pub fn export(o: &Opts, p: &StackProfile) -> Result<(), String> {
    let folded = o.flamegraph_folded.as_deref();
    let svg = o.flamegraph_svg.as_deref();
    let mut staged = Vec::new();
    let stage = |path, data: &str| {
        Staged::write(path, data, &[folded, svg]).map_err(|e| format!("{}: {e}", path.display()))
    };
    if let Some(path) = folded {
        staged.push(stage(path, &p.to_folded_steps())?);
    }
    if let Some(path) = svg {
        staged.push(stage(path, &p.to_flamegraph_svg(ArchKind::PisaT))?);
    }
    for file in staged {
        let path = file.path;
        file.publish()
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}
