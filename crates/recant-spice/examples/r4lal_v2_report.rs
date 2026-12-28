#![doc = "Generate deterministic JSON and Markdown reports for the R4LAL-v2 dual-node signoff harness."]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use recant_spice::r4lal_v2::{build_offline_canonical_suite, suite_to_json, suite_to_markdown};

fn normalized_output_key(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    if let (Some(parent), Some(name)) = (abs.parent(), abs.file_name())
        && let Ok(canon_parent) = fs::canonicalize(parent)
    {
        return canon_parent.join(name);
    }
    abs
}

fn main() -> ExitCode {
    let mut live = false;
    let mut json_out: Option<PathBuf> = None;
    let mut md_out: Option<PathBuf> = None;
    let mut dump_label: Option<String> = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--live" => live = true,
            "--offline" => live = false,
            "--dump-deck" => {
                let Some(lbl) = args.next() else {
                    eprintln!("missing label after --dump-deck");
                    return ExitCode::from(2);
                };
                dump_label = Some(lbl);
            }
            "--json" => {
                let Some(p) = args.next() else {
                    eprintln!("missing path after --json");
                    return ExitCode::from(2);
                };
                json_out = Some(PathBuf::from(p));
            }
            "--md" => {
                let Some(p) = args.next() else {
                    eprintln!("missing path after --md");
                    return ExitCode::from(2);
                };
                md_out = Some(PathBuf::from(p));
            }
            other => {
                eprintln!("unknown argument: {other}");
                return ExitCode::from(2);
            }
        }
    }

    if let (Some(j), Some(m)) = (&json_out, &md_out)
        && (j == m || normalized_output_key(j) == normalized_output_key(m))
    {
        eprintln!("--json and --md output paths must be distinct");
        return ExitCode::from(2);
    }

    if let Some(lbl) = dump_label {
        let Some(spec) = recant_spice::r4lal_v2::canonical_v2_specs()
            .into_iter()
            .find(|s| s.label == lbl)
        else {
            eprintln!("unknown preset label: {lbl}");
            return ExitCode::from(2);
        };
        match recant_spice::r4lal_v2::build_symbolic_v2_deck(&spec) {
            Ok(built) => {
                print!("{}", built.text);
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("deck build failed: {err}");
                return ExitCode::from(1);
            }
        }
    }

    let suite = if live {
        let mut cmos_refs = Vec::new();
        for spec in recant_spice::r4lal_v2::canonical_cmos_specs() {
            match recant_spice::r4lal_v2::run_cmos_ref_ngspice(&spec) {
                Ok(m) => cmos_refs.push(recant_spice::r4lal_v2::CmosRefResult {
                    spec,
                    metrics: Some(m),
                }),
                Err(err) => {
                    eprintln!("cmos_ref `{}` failed: {err}", spec.label);
                    return ExitCode::from(1);
                }
            }
        }
        let mut cases = Vec::new();
        for spec in recant_spice::r4lal_v2::canonical_v2_specs() {
            match recant_spice::r4lal_v2::run_v2_ngspice(&spec) {
                Ok(m) => cases.push(recant_spice::r4lal_v2::V2CaseResult {
                    spec,
                    metrics: Some(m),
                }),
                Err(err) => {
                    eprintln!("v2 case `{}` failed: {err}", spec.label);
                    return ExitCode::from(1);
                }
            }
        }
        recant_spice::r4lal_v2::evaluate_suite(cases, cmos_refs)
    } else {
        build_offline_canonical_suite()
    };
    let suite = match suite {
        Ok(s) => s,
        Err(err) => {
            eprintln!("r4lal_v2_report failed: {err}");
            return ExitCode::from(1);
        }
    };

    let json = suite_to_json(&suite);
    let md = suite_to_markdown(&suite);

    if let Some(path) = json_out
        && let Err(err) = fs::write(&path, &json)
    {
        eprintln!("failed to write {}: {err}", path.display());
        return ExitCode::from(1);
    }
    if let Some(path) = md_out {
        if let Err(err) = fs::write(&path, &md) {
            eprintln!("failed to write {}: {err}", path.display());
            return ExitCode::from(1);
        }
    } else {
        print!("{md}");
    }

    if live && !suite.verdict.passed {
        eprintln!("suite failed verdict: {:?}", suite.verdict.failures);
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}
