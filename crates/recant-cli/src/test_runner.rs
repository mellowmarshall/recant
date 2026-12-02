#![doc = "Discovery and execution of project test vectors."]

use crate::args_test::{Engines, TestCmd};
use crate::check_gate::{Budgets, budgeted};
use crate::check_prove::{Proofs, prove_file};
use crate::exit::Exit;
use crate::{energy_budget, stages, test_runner_json};
use recant_backend::{Compiled, compile_mem};
use recant_emu::machine::Dir as EmuDir;
use recant_emu::step::DEFAULT_STEPS;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_syntax::runs::{Outcome, Run, runs};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(crate) struct FileResult {
    pub path: String,
    pub library: bool,
    pub check_ok: bool,
    pub vectors_total: usize,
    pub vectors_passed: usize,
    pub errors: Vec<String>,
    pub proofs: Option<Proofs>,
    pub budgets: Option<Budgets>,
}

impl FileResult {
    pub fn passed(&self) -> bool {
        self.check_ok
            && self.errors.is_empty()
            && self.proofs.as_ref().is_none_or(Proofs::ok)
            && self.budgets.as_ref().is_none_or(|b| b.refusals.is_empty())
    }
}

fn walk(
    path: &Path,
    explicit: bool,
    paths: &mut BTreeSet<PathBuf>,
    errors: &mut Vec<String>,
) -> std::io::Result<()> {
    let kind = fs::symlink_metadata(path)?.file_type();
    let rc = path.extension().is_some_and(|e| e == "rc");
    if kind.is_symlink() && !explicit && !rc {
        return Ok(());
    }
    let target = if kind.is_symlink() {
        fs::metadata(path)?.file_type()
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
        for entry in fs::read_dir(path)? {
            let child = entry?.path();
            if let Err(e) = walk(&child, false, paths, errors) {
                errors.push(format!("{}: {e}", child.display()));
            }
        }
    } else if target.is_file() && rc {
        paths.insert(path.to_owned());
    } else if explicit {
        errors.push(format!(
            "{}: expected a .rc file or directory",
            path.display()
        ));
    }
    Ok(())
}

fn discover(c: &TestCmd, errors: &mut Vec<String>) -> Vec<String> {
    let mut paths = BTreeSet::new();
    for arg in &c.paths {
        if let Err(e) = walk(Path::new(arg), true, &mut paths, errors) {
            errors.push(format!("{arg}: {e}"));
        }
    }
    let mut seen = HashSet::new();
    let mut selected = Vec::new();
    for path in paths {
        let Some(name) = path.to_str() else {
            errors.push(format!("{path:?}: the path is not UTF-8"));
            continue;
        };
        if c.filter.as_ref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        match fs::canonicalize(&path) {
            Ok(key) => {
                if seen.insert(key) {
                    selected.push(name.to_owned());
                }
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    errors.sort();
    if selected.is_empty() && errors.is_empty() {
        errors.push("no .rc files matched the selected paths and filter".into());
    }
    selected
}

pub(crate) fn command(c: &TestCmd) -> Result<Exit, Exit> {
    let mut errors = Vec::new();
    let paths = discover(c, &mut errors);
    let mut files = Vec::new();
    let mut budget_programs = HashSet::new();
    if let Some(budgets) = &c.budgets {
        match energy_budget::read(budgets, true) {
            Ok(entries) => budget_programs.extend(entries.into_iter().map(|b| b.program)),
            Err(e) => errors.push(e),
        }
        if let Some(params) = &c.params {
            let opts = crate::args::EnergyOpts {
                params: Some(params.clone()),
                cmos_ops: None,
                cmos_rv32: None,
            };
            if let Err(e) = crate::profile_energy::params(&opts) {
                errors.push(format!("could not load parameters {params} ({e:?})"));
            }
        }
    }
    for path in paths {
        let mut file = FileResult {
            path,
            ..FileResult::default()
        };
        if let Err(e) = test_file(c, &mut file, &budget_programs) {
            file.errors.push(e);
        }
        files.push(file);
    }
    let passed = errors.is_empty() && files.iter().all(FileResult::passed);
    stages::say(&test_runner_json::report(c, &files, &errors, passed))?;
    Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
}

fn test_file(
    c: &TestCmd,
    file: &mut FileResult,
    budget_programs: &HashSet<String>,
) -> Result<(), String> {
    let path = &file.path;
    let mut src = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let lower = |src: &str| {
        recant_syntax::parse_file(Path::new(path), src)
            .and_then(|p| recant_mir::lower::lower_mapped(&p))
    };
    let mut module = lower(&src);
    if module.is_err() {
        let tokens = recant_syntax::lexer::lex(&src).tokens;
        if !tokens
            .windows(2)
            .any(|pair| pair[0].text == "procedure" && pair[1].text == "main")
        {
            file.library = true;
            src.push_str("\nprocedure main\n  skip\n");
            module = lower(&src);
        }
    }
    let diagnostics = |ds: &[recant_syntax::diag::Diagnostic]| {
        recant_syntax::render::human_all(ds, &src)
            .trim_end()
            .to_owned()
    };
    let (module, map) = module.map_err(|ds| diagnostics(&ds))?;
    let checked = recant_mir::wf::check(&module).map_err(|e| format!("R-MIR: {e:?}"))?;
    let ds = recant_mir::park::diagnostics(&checked, &map);
    if !ds.is_empty() {
        return Err(diagnostics(&ds));
    }
    file.check_ok = true;
    let mut compiled = BTreeMap::new();
    let mut lines = Vec::new();
    for (line_no, line) in src
        .lines()
        .enumerate()
        .filter(|(_, l)| l.starts_with("// run:"))
    {
        file.vectors_total += 1;
        let mut failures = Vec::new();
        match runs(line) {
            Err(e) => failures.push(e),
            Ok(parsed) => {
                for r in parsed {
                    if file.library {
                        failures.push("a run line needs a procedure main".into());
                    } else {
                        vector(&checked, &mut compiled, &r, c.engine, &mut failures);
                    }
                    lines.push(r);
                }
            }
        }
        if failures.is_empty() {
            file.vectors_passed += 1;
        }
        for error in failures {
            file.errors.push(format!(
                "line {} vector {}: {error}",
                line_no + 1,
                file.vectors_total
            ));
        }
    }
    if c.prove {
        file.proofs = Some(prove_file(path, &src, &lines));
    }
    if let Some(budgets) = &c.budgets
        && budget_programs.contains(&energy_budget::locate(path).0)
    {
        if file.library {
            return Err(format!(
                "{budgets}: budget names a library without a program entry point"
            ));
        }
        file.budgets = Some(
            budgeted(path, budgets, c.params.as_deref(), false)
                .map_err(|e| format!("budget check failed for {budgets} ({e:?})"))?,
        );
    }
    Ok(())
}

fn inverse(r: &Run) -> Outcome {
    if r.horizon {
        Outcome::Stop(Stop::Horizon.name().into())
    } else {
        Outcome::Ok(r.start.clone())
    }
}

fn compare(engine: &str, direction: &str, want: &Outcome, got: String) -> Result<(), String> {
    if got == want.to_string() {
        Ok(())
    } else {
        Err(format!("{engine} {direction}: want {want}, got {got}"))
    }
}

fn vector(
    checked: &Checked,
    compiled: &mut BTreeMap<u32, Result<Compiled, String>>,
    r: &Run,
    engines: Engines,
    failures: &mut Vec<String>,
) {
    let m = checked.module();
    let Some(msize) = r
        .start
        .len()
        .checked_sub(m.vars.len())
        .filter(|&words| words == 0 || stages::uses_memory(m))
        .and_then(|n| u32::try_from(n).ok())
    else {
        failures.push(format!(
            "start store has {} words for {} variables",
            r.start.len(),
            m.vars.len()
        ));
        return;
    };
    let fuel_stop = matches!(&r.want, Outcome::Stop(s) if s == Stop::Fuel.name());
    if engines != Engines::Emu || fuel_stop {
        let mir = |dir, from: &[u32]| stages::result(run(checked, dir, r.fuel, r.budget, from)).0;
        let forward = compare("mir", "forward", &r.want, mir(Dir::Forward, &r.start));
        if let Err(e) = forward {
            failures.push(e);
        } else if let Outcome::Ok(end) = &r.want
            && let Err(e) = compare("mir", "backward", &inverse(r), mir(Dir::Backward, end))
        {
            failures.push(e);
        }
    }
    if engines == Engines::Mir {
        return;
    }
    let build = compiled
        .entry(msize)
        .or_insert_with(|| compile_mem(checked, msize).map_err(|e| e.to_string()));
    let b = match build {
        Ok(b) => b,
        Err(e) => {
            failures.push(format!("emu compile: {e}"));
            return;
        }
    };
    if let Err(e) = emulator(checked, b, r, fuel_stop) {
        failures.push(e);
    }
}

fn emulator(c: &Checked, b: &Compiled, r: &Run, fuel_stop: bool) -> Result<(), String> {
    let start = b.load(&r.start, EmuDir::Forward);
    if fuel_stop {
        let mut steps = 1u32;
        let out = b.run_seen(start, DEFAULT_STEPS, |_| steps += 1);
        let (got, exit) = stages::emulated(b, out, DEFAULT_STEPS);
        if !matches!(exit, Exit::Ok | Exit::Stop) {
            return Err(format!("emu forward: could not verify SFuel parity: {got}"));
        }
        let reference = run(c, Dir::Forward, steps, steps, &r.start);
        let want = match reference {
            Ok(end) => Outcome::Ok(end),
            Err(Stop::Fuel) => {
                return Err("emu forward: MIR reference still stops with SFuel".into());
            }
            Err(stop) => Outcome::Stop(stop.name().into()),
        };
        return compare("emu", "forward", &want, got);
    }
    let out = b.run(start, DEFAULT_STEPS);
    compare(
        "emu",
        "forward",
        &r.want,
        stages::emulated(b, out, DEFAULT_STEPS).0,
    )?;
    if let Outcome::Ok(end) = &r.want {
        let out = b.run(b.load(end, EmuDir::Backward), DEFAULT_STEPS);
        compare(
            "emu",
            "backward",
            &inverse(r),
            stages::emulated(b, out, DEFAULT_STEPS).0,
        )?;
    }
    Ok(())
}
