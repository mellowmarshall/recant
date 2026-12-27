mod abi;
pub(crate) mod args;
mod bench;
mod execute;
mod netlist;
mod package;
mod report;
mod retime;
mod signoff;

use crate::exit::Exit;
use crate::stages::{fail, read, report, say};
use args::{Action, Args};
use recant_ast::diag::Diagnostic;
use recant_mir::spatial::SpatialProgram;
use recant_mir::spatial_ast::lower_program;
use recant_syntax::render::{json_all, string};

pub(crate) fn command(args: Args) -> Result<Exit, Exit> {
    let summary = match args.action {
        Action::Bench => Some(bench::render(&args)),
        Action::Signoff => Some(signoff::render(&args)),
        _ => None,
    };
    if let Some(result) = summary {
        say(&result.map_err(|e| fail(Exit::Stop, e))?)?;
        return Ok(Exit::Ok);
    }
    let src = if args.stdin {
        crate::check_gate::read_stdin()?
    } else {
        read(&args.file)?
    };
    let diagnostics = |ds: Vec<Diagnostic>| {
        if args.json {
            return say(&format!("{}\n", json_all(&ds, &src)))
                .err()
                .unwrap_or(Exit::Diagnostics);
        }
        report(&args.file, &ds, &src);
        Exit::Diagnostics
    };
    let graph = recant_syntax::spatial::parse(&src).map_err(&diagnostics)?;
    let ast = recant_syntax::contracts::parse(&src).map_err(diagnostics)?;
    let declarations = recant_mir::spatial_declarations!(ast, graph);
    if args.action == Action::Check {
        say(&report::topology(&declarations, args.json))?;
        return Ok(Exit::Ok);
    }
    let mut lowered =
        lower_program(&ast.program, &declarations).map_err(|e| fail(Exit::Compile, e))?;
    if let Some(link) = args.fabric {
        for channel in &mut lowered.program.topology.channels {
            channel.link = link;
        }
    }
    match args.action {
        Action::Cgen => emit(&lowered.program, args.out.as_deref(), args.json)?,
        Action::Abi => abi::emit(&lowered.program, &args)?,
        Action::Netlist => netlist::emit(&lowered.program, &args)?,
        _ => say(&execute::evaluate(&lowered, &args)?)?,
    }
    Ok(Exit::Ok)
}

fn emit(program: &SpatialProgram, out: Option<&str>, json: bool) -> Result<(), Exit> {
    let source =
        recant_cgen::spatial_mt::emit_spatial_mt(program).map_err(|e| fail(Exit::Compile, e))?;
    let result = if let Some(path) = out {
        std::fs::write(path, &source).map_err(|e| fail(Exit::Io, format!("{path}: {e}")))?;
        if !json {
            return Ok(());
        }
        format!(r#""out":{}"#, string(path))
    } else if json {
        format!(r#""source":{}"#, string(&source))
    } else {
        return say(&source);
    };
    say(&format!(
        "{{\"language\":\"C11\",\"bytes\":{},{result}}}\n",
        source.len()
    ))
}
