use crate::args::CheckCmd;
use crate::check_gate::{self, Diagnosed, Gate, budgets_json, proofs_json};
use crate::check_snapshot::Input;
use crate::exit::Exit;
use crate::lint::files::discover;
use crate::sarif::{self, OutputFormat};
use crate::stages;
use recant_syntax::laws::strings;
use recant_syntax::render::{json_all, string};

pub(crate) fn command(c: &CheckCmd) -> Result<Exit, Exit> {
    let mut inputs: Vec<(String, bool)> = Vec::new();
    if !c.files.is_empty() {
        let paths = discover(&c.files)?;
        inputs.extend(paths.iter().map(|p| (p.display().to_string(), false)));
    }
    if c.stdin {
        let name = c.stdin_filepath.as_deref().unwrap_or("-");
        inputs.push((name.to_owned(), true));
    }
    if inputs.is_empty() {
        return Err(stages::fail(Exit::Usage, "no .rc files found"));
    }
    let (mut checked, mut failed) = (0, 0);
    let (mut objects, mut results) = (Vec::new(), Vec::new());
    for (file, stdin) in &inputs {
        let input = match stdin {
            true => Input::read_stdin(file, c.stdin_filepath.is_none())?,
            false => Input::read_file(file)?,
        };
        let src = input.src.as_str();
        let d = check_gate::diagnose_input(c, &input)?;
        if c.format == OutputFormat::Human {
            stages::report(file, &d.ds, src);
        }
        let g = check_gate::gate(c, file, src, &d)?;
        checked += 1;
        failed += usize::from(!g.ok);
        match c.format {
            OutputFormat::Human if d.gated(c) => stages::say(&check_gate::human(file, &g))?,
            OutputFormat::Human => {}
            OutputFormat::Json => objects.push(file_json(c, file, src, &d, &g)),
            OutputFormat::Sarif => results.extend(sarif::check_results(
                file,
                src,
                &d.ds,
                g.proofs.as_ref(),
                g.budgets.as_ref(),
            )),
        }
        if c.fail_fast && !g.ok {
            break;
        }
    }
    let skipped = inputs.len() - checked;
    let passed = checked - failed;
    let text = match c.format {
        OutputFormat::Human => {
            let noun = ["files", "file"][usize::from(checked == 1)];
            let rest = match skipped {
                0 => String::new(),
                n => format!(" ({n} skipped)"),
            };
            format!("Checked {checked} {noun}: {passed} ok, {failed} failed{rest}\n")
        }
        OutputFormat::Json => format!(
            "{{\"ok\":{},\"files_checked\":{checked},\"files_passed\":{passed},\"files_failed\":{failed},\"stopped_early\":{},\"files\":[{}]}}\n",
            failed == 0,
            skipped > 0,
            objects.join(",")
        ),
        OutputFormat::Sarif => sarif::render(&results),
    };
    stages::say(&text)?;
    Ok([Exit::Ok, Exit::Diagnostics][usize::from(failed > 0)])
}

fn file_json(c: &CheckCmd, file: &str, src: &str, d: &Diagnosed, g: &Gate) -> String {
    format!(
        "{{\"file\":{},\"ok\":{},\"library\":{},\"laws_checked\":{},\"diagnostics\":{},\"proofs\":{},\"budgets\":{}}}",
        string(file),
        g.ok,
        d.library,
        strings(&g.laws),
        json_all(&d.ds, src).replace('\n', ""),
        proofs_json(c, g),
        g.budgets.as_ref().map_or("null".to_string(), budgets_json),
    )
}
