#![doc = "Deterministic, bounded contract and reversible execution fuzzing without a solver."]

use crate::args_test::Engines;
use crate::exit::Exit;
use crate::named_store::Set;
use crate::stages;
use recant_syntax::contracts;
use std::path::Path;

#[path = "fuzz_corpus.rs"]
mod corpus;
#[path = "fuzz_drive.rs"]
mod drive;
#[path = "fuzz_engine.rs"]
mod engine;
#[path = "fuzz_enums.rs"]
mod enums;
#[path = "fuzz_opt.rs"]
mod opt;
#[path = "fuzz_report.rs"]
mod report;
#[path = "fuzz_shrink.rs"]
mod shrink;
#[path = "fuzz_types.rs"]
mod types;

#[doc = "The fuzz command's input, deterministic seed, bounds and output format."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    file: String,
    stdin: bool,
    stdin_filepath: Option<String>,
    iterations: u32,
    seed: u64,
    engine: Engines,
    max_steps: u32,
    json: bool,
    opt: bool,
    replay: Option<Vec<u32>>,
    named_replay: Option<String>,
    sets: Vec<Set>,
    named: bool,
    corpus: Option<String>,
    no_shrink: bool,
    max_attempts: Option<u64>,
    zero_burn: bool,
}

impl Args {
    pub(super) fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }
}

pub(crate) fn parse(args: &[String]) -> Result<Args, String> {
    let mut out = Args {
        file: String::new(),
        stdin: false,
        stdin_filepath: None,
        iterations: 256,
        seed: 0x5245_4341_4e54_0001,
        engine: Engines::Both,
        max_steps: 100_000,
        json: false,
        opt: false,
        replay: None,
        named_replay: None,
        sets: Vec::new(),
        named: false,
        corpus: None,
        no_shrink: false,
        max_attempts: None,
        zero_burn: false,
    };
    let mut sets = Vec::new();
    let mut file = None;
    let mut stdin_count = 0usize;
    let mut seen = Vec::new();
    let mut files_only = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" && !files_only {
            files_only = true;
            continue;
        }
        if !files_only && a == "-" {
            stdin_count += 1;
            if stdin_count > 1 {
                return Err("stdin `-` cannot be given twice".into());
            }
            continue;
        }
        if files_only || !a.starts_with('-') {
            if file.replace(a.clone()).is_some() {
                return Err(format!("a second file {a}"));
            }
            continue;
        }
        if a == "--set" {
            sets.push(it.next().ok_or("--set needs a value")?.clone());
            continue;
        }
        if seen.contains(a) {
            return Err(format!("{a} is given twice"));
        }
        seen.push(a.clone());
        if matches!(
            a.as_str(),
            "--json" | "--opt" | "--named" | "--no-shrink" | "--zero-burn"
        ) {
            out.json |= a == "--json";
            out.zero_burn |= a == "--zero-burn";
            out.opt |= a == "--opt";
            out.named |= a == "--named";
            out.no_shrink |= a == "--no-shrink";
            continue;
        }
        if !matches!(
            a.as_str(),
            "--iterations"
                | "--seed"
                | "--engine"
                | "--max-steps"
                | "--replay"
                | "--corpus"
                | "--max-attempts"
                | "--stdin-filepath"
        ) {
            return Err(format!("fuzz takes no flag {a}"));
        }
        let v = it.next().ok_or_else(|| format!("{a} needs a value"))?;
        if a == "--stdin-filepath" {
            if v.is_empty() {
                return Err("--stdin-filepath needs a non-empty PATH".into());
            }
            out.stdin_filepath = Some(v.clone());
            continue;
        }
        if a == "--replay" && v.trim_start().starts_with('{') {
            types::validate_named_replay(v)?;
            out.named_replay = Some(v.clone());
            continue;
        }
        if a == "--replay" {
            out.replay = Some(
                v.split(',')
                    .map(recant_ast::runs::word)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| format!("--replay: {e}"))?,
            );
            continue;
        }
        if a == "--corpus" {
            if v.is_empty() {
                return Err("--corpus needs a directory".into());
            }
            out.corpus = Some(v.clone());
            continue;
        }
        if a == "--engine" {
            out.engine = match v.as_str() {
                "mir" => Engines::Mir,
                "emu" => Engines::Emu,
                "both" => Engines::Both,
                _ => return Err(format!("unknown engine {v}: mir, emu or both")),
            };
            continue;
        }
        let n = match v.strip_prefix("0x").or(v.strip_prefix("0X")) {
            Some(hex) => u64::from_str_radix(hex, 16),
            None => v.parse(),
        }
        .map_err(|_| format!("{a} needs an unsigned integer"))?;
        if a == "--seed" {
            out.seed = n;
        } else if a == "--max-attempts" {
            if n == 0 {
                return Err("--max-attempts needs at least 1".into());
            }
            out.max_attempts = Some(n);
        } else {
            let n = u32::try_from(n)
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("{a} needs an integer in 1..=4294967295"))?;
            match a.as_str() {
                "--iterations" => out.iterations = n,
                _ => out.max_steps = n,
            }
        }
    }
    out.stdin = stdin_count == 1;
    if let (true, Some(file)) = (out.stdin, file.as_deref()) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `fuzz` takes one input"
        ));
    }
    if !out.stdin && file.is_none() {
        return Err("no input file".into());
    }
    if out.stdin_filepath.is_some() && !out.stdin {
        return Err("--stdin-filepath requires stdin `-`".into());
    }
    out.file = file.unwrap_or_default();
    out.sets = crate::named_store::sets(sets.iter().map(String::as_str), false)?;
    let replay = out.replay.is_some() || out.named_replay.is_some();
    let conflicts = [
        ("--set", !out.sets.is_empty()),
        ("--corpus", out.corpus.is_some()),
        ("--no-shrink", out.no_shrink),
        ("--max-attempts", out.max_attempts.is_some()),
    ];
    if let Some((flag, _)) = conflicts.iter().find(|(_, used)| replay && *used) {
        return Err(format!("{flag} cannot be combined with --replay"));
    }
    if replay {
        out.iterations = 1;
    }
    Ok(out)
}

pub(crate) fn command(a: &Args) -> Result<Exit, Exit> {
    let name = a.path();
    let (src, manifest) = if a.stdin {
        let m = crate::project::configuration(name)?;
        if let Some(dir) = &a.corpus {
            corpus::check_dir(dir).map_err(|e| stages::fail(Exit::Usage, e))?;
        }
        (crate::check_gate::read_stdin()?, Some(m))
    } else {
        (stages::read(&a.file)?, None)
    };
    let parsed = match manifest {
        Some(m) => contracts::parse_file_with_layout_manifest(Path::new(name), &src, true, m),
        None => contracts::parse_file_with_layout_result(Path::new(name), &src, true),
    };
    let (contracted, layout, imports) = parsed.map_err(|ds| {
        stages::report(name, &ds, &src);
        Exit::Diagnostics
    })?;
    let (module, map) = recant_mir::lower::lower_contracted(&contracted).map_err(|ds| {
        stages::report(name, &ds, &src);
        Exit::Diagnostics
    })?;
    let ds = stages::checked_links(&module, |c| {
        Ok(recant_mir::park::diagnostics_links(c, &map))
    })?;
    if !ds.is_empty() {
        stages::report(name, &ds, &src);
        return Err(Exit::Diagnostics);
    }
    let optimized = a.opt.then(|| crate::certify::optimized(&module));
    let found = drive::run(
        a,
        &src,
        &contracted,
        layout,
        &imports,
        &module,
        optimized.as_ref(),
    )
    .map_err(|drive::Stop(exit, e)| stages::fail(exit, e))?;
    stages::say(&report::text(
        &found.args,
        &found.tally,
        found.failure.as_ref(),
    ))?;
    Ok(match found.failure {
        None => Exit::Ok,
        Some(_) => Exit::Diagnostics,
    })
}

#[doc = "The bounds of an in-process fuzz run over a session's source."]
pub(crate) struct Session {
    pub(crate) iterations: u32,
    pub(crate) seed: u64,
    pub(crate) engine: Engines,
    pub(crate) max_steps: u32,
    pub(crate) opt: bool,
}

#[doc = "A finished in-process fuzz run: its verdict and its human and JSON reports."]
pub(crate) struct SessionFuzz {
    pub(crate) passed: bool,
    pub(crate) text: String,
    pub(crate) json: String,
}

pub(crate) fn session(file: &Path, src: &str, s: &Session) -> Result<SessionFuzz, String> {
    let shown = |ds: Vec<recant_ast::diag::Diagnostic>| {
        ds.iter()
            .map(|d| format!("{} {}: {}", d.code.id(), d.code.name(), d.message))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (contracted, layout, imports) =
        contracts::parse_file_with_layout_result(file, src, true).map_err(shown)?;
    let (module, map) = recant_mir::lower::lower_contracted(&contracted).map_err(shown)?;
    let checked = recant_mir::wf::check_links(&module)
        .map_err(|_| "the lowered R-MIR is not well formed (a compiler bug)".to_string())?;
    let ds = recant_mir::park::diagnostics_links(&checked, &map);
    if !ds.is_empty() {
        return Err(shown(ds));
    }
    let optimized = s.opt.then(|| crate::certify::optimized(&module));
    let mut a = parse(&["--".into(), file.to_string_lossy().into_owned()])?;
    a.iterations = s.iterations;
    a.seed = s.seed;
    a.engine = s.engine;
    a.max_steps = s.max_steps;
    a.opt = s.opt;
    a.named = true;
    let found = drive::run(
        &a,
        src,
        &contracted,
        layout,
        &imports,
        &module,
        optimized.as_ref(),
    )
    .map_err(|drive::Stop(_, e)| e)?;
    let mut a = found.args;
    let text = report::text(&a, &found.tally, found.failure.as_ref());
    a.json = true;
    Ok(SessionFuzz {
        passed: found.failure.is_none(),
        text,
        json: report::text(&a, &found.tally, found.failure.as_ref()),
    })
}
