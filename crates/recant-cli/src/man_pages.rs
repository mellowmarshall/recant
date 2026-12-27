#![doc = "Roff `man(7)` page renderers for `recant`, `recant-emu`, `recant-fmt`, and `recant-lsp`."]

use crate::args_flags::{COMMANDS, flag_summary};
use crate::exit::EXITS;
use crate::man::Tool;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const COMMAND_NOTES: &[(&str, &str)] = &[
    (
        "targets",
        "recant targets [\\-\\-json] emits a table or a recant.targets.v1 object.\n\
         Only rows with commands accept \\-\\-target\\-arch. RTWO is a physical preset only.\n",
    ),
    (
        "lint",
        "Passing \\- instead of a path reads one source from standard input\n\
         (once, not with \\-\\-fix); after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names standard input in the output and resolves its imports from the\n\
         directory of PATH.\n",
    ),
    (
        "cost",
        "Passing \\- instead of a file costs one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in the report and resolves its imports and its\n\
         project from the directory of PATH.\n",
    ),
    (
        "mir",
        "Passing \\- instead of a file reads one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics and refusals and resolves its\n\
         imports from the directory of PATH.\n",
    ),
    (
        "bindgen",
        "Passing \\- instead of a file binds one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics, refusals and JSON and resolves\n\
         its imports from the directory of PATH.\n",
    ),
    (
        "build",
        "Passing \\- instead of a file builds one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics, statistics and JSON and resolves\n\
         its imports and its project from the directory of PATH.\n",
    ),
    (
        "cgen",
        "Passing \\- instead of a file emits C99 from standard input.\n\
         After \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics and resolves its imports and\n\
         its project from the directory of PATH.\n",
    ),
    (
        "run",
        "Passing \\- instead of a file runs one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics and refusals and resolves its\n\
         imports from the directory of PATH.\n",
    ),
    (
        "profile",
        "Passing \\- instead of a file profiles one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics, refusals, tables and JSON and resolves\n\
         its imports and its project from the directory of PATH.\n",
    ),
    (
        "analyze",
        "Passing \\- instead of a file analyzes one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics, refusals, tables and JSON and resolves\n\
         its imports and its project from the directory of PATH.\n",
    ),
    (
        "fuzz",
        "Passing \\- instead of a file fuzzes one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics, refusals and replay commands\n\
         and resolves its imports and its project from the directory of PATH.\n",
    ),
    (
        "bench",
        "Passing \\- instead of a file benchmarks one source from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that source in diagnostics, refusals, reports and JSON and resolves\n\
         its imports and its project from the directory of PATH.\n",
    ),
    (
        "harness",
        "Passing \\- instead of a file gates one candidate from standard input;\n\
         after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that candidate in diagnostics, verdicts, budgets and JSON and\n\
         resolves its imports and its project from the directory of PATH.\n",
    ),
    (
        "debug",
        "Passing \\- instead of a file debugs one program from standard input\n\
         (requires \\-\\-commands or \\-\\-script FILE); after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that program in diagnostics, refusals, source locations and JSON\n\
         and resolves its imports and its project from the directory of PATH.\n",
    ),
    (
        "diff",
        "Passing \\- for BASE or TARGET (at most one) compares one source from\n\
         standard input; after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that side in diagnostics, refusals, reports and JSON and resolves\n\
         its imports and its project from the directory of PATH.\n",
    ),
    (
        "check",
        "Passing \\- instead of a path checks one source from standard input\n\
         (once, after the files); after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names standard input in the output and resolves its imports from the\n\
         directory of PATH.\n",
    ),
    (
        "doc",
        "Passing \\- instead of a path documents, checks or doc-tests one source\n\
         from standard input (once, after files); after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that module in output, diagnostics and doc-tests and resolves\n\
         its imports, intra-doc links and project from the directory of PATH.\n",
    ),
    (
        "test",
        "Passing \\- instead of a path tests, lists or doc-tests one source\n\
         from standard input (once, after files); after \\-\\- it is a file named \\-.\n\
         .BI \\-\\-stdin\\-filepath \" PATH\"\n\
         names that module in reports, lists and doc-tests and resolves\n\
         its imports, budgets and project from the directory of PATH.\n",
    ),
];

fn escape_roff(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for (i, line) in s.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line.starts_with('.') || line.starts_with('\'') {
            out.push_str("\\&");
        }
        for ch in line.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '-' => out.push_str("\\-"),
                _ => out.push(ch),
            }
        }
    }
    out
}

fn header(tool: Tool, tagline: &str) -> String {
    let upper = tool.name().to_ascii_uppercase();
    format!(
        ".TH \"{upper}\" \"1\" \"\" \"recant {VERSION}\" \"Recant Manual\"\n\
         .SH NAME\n\
         {} \\- {}\n",
        escape_roff(tool.name()),
        escape_roff(tagline)
    )
}

fn append_preformatted(out: &mut String, heading: &str, text: &str) {
    out.push_str(".SH ");
    out.push_str(heading);
    out.push_str("\n.nf\n");
    out.push_str(&escape_roff(text));
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(".fi\n");
}

pub(crate) fn render_recant() -> String {
    let mut out = header(
        Tool::Recant,
        "reversible compiler driver, verifier, and thermodynamic analyzer",
    );
    out += ".SH SYNOPSIS\n\
            .B recant\n\
            .I COMMAND\n\
            .RI [ OPTIONS ]\n\
            .RI [ FILE ...]\n\
            .br\n\
            .B recant\n\
            .B \\-\\-help\n\
            .SH DESCRIPTION\n\
            .B recant\n\
            parses, checks, proves, compiles, executes, profiles, and analyzes Recant\n\
            (.rc) reversible programs against the Recant laws L1\\-L13 and the PISA\\-T\n\
            reversible architecture.\n\
            .SH COMMANDS\n";
    for spec in COMMANDS {
        out += &format!(
            ".TP\n.B {}\n{}\n",
            escape_roff(spec.name),
            escape_roff(spec.summary)
        );
        if spec.name == "spatial" {
            out += ".nf\n";
            out += &escape_roff(crate::spatial::args::USAGE);
            out += ".fi\n";
        }
        if let Some((_, note)) = COMMAND_NOTES.iter().find(|(name, _)| *name == spec.name) {
            out += note;
        }
    }
    out += ".SH OPTIONS\n\
            .TP\n\
            .BR \\-h \", \" \\-\\-help\n\
            Print command usage and exit status codes.\n";
    let mut seen: Vec<&str> = Vec::new();
    for spec in COMMANDS {
        for raw in spec.flags {
            let (flag, takes_val) = match raw.strip_suffix('=') {
                Some(f) => (f, true),
                None => (*raw, false),
            };
            if seen.contains(&flag) {
                continue;
            }
            seen.push(flag);
            let label = if takes_val {
                format!(".BI {} \" VALUE\"", escape_roff(flag))
            } else {
                format!(".B {}", escape_roff(flag))
            };
            out += &format!(".TP\n{label}\n{}\n", escape_roff(flag_summary(flag)));
        }
    }
    append_preformatted(&mut out, "DEBUGGER", crate::debug::help());
    append_preformatted(&mut out, "REPL", crate::repl::help());
    out += ".SH EXIT STATUS\n";
    for (exit, desc) in EXITS {
        out += &format!(".TP\n.B {}\n{}\n", exit as u8, escape_roff(desc));
    }
    out += ".SH SEE ALSO\n\
            .BR recant\\-emu (1),\n\
            .BR recant\\-fmt (1),\n\
            .BR recant\\-lsp (1)\n";
    out
}

pub(crate) fn render_emu() -> String {
    let mut out = header(
        Tool::Emu,
        "assemble, execute, check, and debug PISA-T assembly programs",
    );
    out += ".SH SYNOPSIS\n\
            .B recant\\-emu\n\
            .RB [ \\-\\-trace\n\
            .RB [ \\-\\-trace\\-limit\n\
            .IR N ]]\n\
            .RB [ \\-\\-backward ]\n\
            .RB [ \\-\\-steps\n\
            .IR N ]\n\
            .RB [ \\-\\-stats ]\n\
            .RB [ \\-\\-json ]\n\
            .RB [ \\-\\-reg\n\
            .IR rN=V\n\
            .RB ...]\n\
            .RB [ \\-\\-mem\n\
            .IR A=V\n\
            .RB ...]\n\
            .RB [ \\-\\-input\n\
            .IR W,W,... ]\n\
            .RB [ \\-\\-zero\\-burn ]\n\
            .RB [ \\-\\-check \" | \" \\-\\-disasm \" | \" \\-\\-round\\-trip ]\n\
            .RB [ \\-\\-stdin\\-filepath\n\
            .IR PATH ]\n\
            .RB [ \\-\\- ]\n\
            .IR FILE.s \" | \" \\-\n\
            .br\n\
            .B recant\\-emu\n\
            .B \\-\\-debug\n\
            .RB [ \\-\\-script\n\
            .I FILE\n\
            .RB \"| \" \\-\\-commands\n\
            .IR STR ]\n\
            .RB [ \\-\\-steps\n\
            .IR N ]\n\
            .RB [ \\-\\-reg\n\
            .IR rN=V\n\
            .RB ...]\n\
            .RB [ \\-\\-mem\n\
            .IR A=V\n\
            .RB ...]\n\
            .RB [ \\-\\-input\n\
            .IR W,W,... ]\n\
            .RB [ \\-\\-zero\\-burn ]\n\
            .RB [ \\-\\-stdin\\-filepath\n\
            .IR PATH ]\n\
            .RB [ \\-\\- ]\n\
            .IR FILE.s \" | \" \\-\n\
            .SH DESCRIPTION\n\
            .B recant\\-emu\n\
            assembles PISA\\-T reversible assembly files and executes them forward or\n\
            backward, verifies reversibility and .expect directives, disassembles\n\
            encoded words, reports execution statistics or JSON, or runs an\n\
            interactive reversible debugger.\n\
            Passing \\- instead of FILE.s reads the assembly from standard input.\n\
            .SH OPTIONS\n\
            .TP\n.B \\-\\-trace\nPrint one execution line per step.\n\
            .TP\n.BI \\-\\-trace\\-limit \" N\"\nKeep at most N trace events (positive integer; requires \\-\\-trace).\n\
            .TP\n.B \\-\\-backward\nStart execution in the backward direction (overrides .dir).\n";
    out += &format!(
        ".TP\n.BI \\-\\-steps \" N\"\nStop after at most N steps (default {}).\n",
        recant_emu::step::DEFAULT_STEPS
    );
    out += ".TP\n.B \\-\\-stats\nPrint executed instruction counts by ISA family, peak parked registers, memory writes, and output words.\n\
            .TP\n.B \\-\\-json\nEmit structured JSON output for run, \\-\\-check, \\-\\-disasm, or \\-\\-round\\-trip.\n\
            .TP\n.BI \\-\\-reg \" rN=V\"\nOverride initial register rN with decimal, signed, or 0x hex value V (repeatable; r0 must be 0).\n\
            .TP\n.BI \\-\\-mem \" A=V\"\nOverride initial data memory word at address A with value V (repeatable).\n\
            .TP\n.BI \\-\\-input \" W,W,...\"\nReplace the input word stream with comma\\-separated values.\n\
            .TP\n.B \\-\\-check\nRun forward, back\\-run, and verify .expect directives.\n\
            .TP\n.B \\-\\-disasm\nPrint the assembled program and exit.\n\
            .TP\n.B \\-\\-round\\-trip\nRun to stop, reverse direction, and verify exact restoration of initial state.\n\
            .TP\n.B \\-\\-zero\\-burn\nRefuse any assembled program containing a BURN instruction before running, checking, round\\-tripping, disassembling, or debugging.\n\
            .TP\n.B \\-\\-debug\nRead reversible debugger commands from standard input.\n\
            .TP\n.BI \\-\\-script \" FILE\"\nRead debugger commands from FILE (implies \\-\\-debug). When FILE is \\-, read debugger commands from standard input in non\\-interactive script mode.\n\
            .TP\n.BI \\-\\-commands \" STR\"\nRun debugger commands from STR, split on semicolons or newlines, with # comments (implies \\-\\-debug; conflicts with \\-\\-script).\n\
            .TP\n.BI \\-\\-stdin\\-filepath \" PATH\"\nName standard input (\\-) as PATH in diagnostics, \\-\\-check errors, and \\-\\-zero\\-burn refusals (requires \\-).\n\
            .TP\n.B \\-\\-\nEnd of options: the next argument is the path of the assembly file, even when it is \\-.\n\
            .TP\n.B \\-\nRead the assembly from standard input. Standard input cannot also supply debugger commands: \\- conflicts with \\-\\-debug and \\-\\-script \\- unless \\-\\-commands or \\-\\-script FILE supplies the commands.\n\
            .TP\n.B \\-\\-version\nPrint the version and exit (only as the sole argument).\n\
            .TP\n.BR \\-h \", \" \\-\\-help\nShow usage summary and exit.\n";
    append_preformatted(&mut out, "DEBUGGER", recant_emu::debug::HELP);
    out += ".SH EXIT STATUS\n\
            .TP\n.B 0\nExecution, disassembly, debug session, round\\-trip, or check succeeded.\n\
            .TP\n.B 1\nUsage error, assembly failure, IO error, or failed check or round\\-trip.\n\
            .SH SEE ALSO\n\
            .BR recant (1),\n\
            .BR recant\\-fmt (1),\n\
            .BR recant\\-lsp (1)\n";
    out
}

pub(crate) fn render_fmt() -> String {
    let mut out = header(
        Tool::Fmt,
        "canonical source formatter for Recant (.rc) files",
    );
    out += ".SH SYNOPSIS\n\
            .B recant\\-fmt\n\
            .RB [ \\-\\-check | \\-\\-diff | \\-\\-stdout ]\n\
            .RB [ \\-\\-json ]\n\
            .RB [ \\-\\-stdin\\-filepath\n\
            .IR PATH ]\n\
            .RI [ PATH ...]\n\
            .SH DESCRIPTION\n\
            .B recant\\-fmt\n\
            formats Recant (.rc) source files in place, checks formatting in CI,\n\
            prints unified diffs, or writes formatted output to standard output.\n\
            Passing \\- reads source from standard input. Omitting PATH formats\n\
            \\&.rc files under the current directory.\n\
            .SH OPTIONS\n\
            .TP\n.B \\-\\-check\nVerify formatting without modifying files; print unformatted paths to stderr.\n\
            .TP\n.B \\-\\-diff\nPrint a unified diff with three context lines for each changed input to stdout without rewriting files.\n\
            .TP\n.B \\-\\-stdout\nWrite formatted source to standard output instead of rewriting files.\n\
            .TP\n.B \\-\\-json\nWrite one recant.fmt.v1 JSON report to stdout with schema, mode (write, check, or diff), clean, checked, changed, and files; each file has path and changed, and a diff when it changed under \\-\\-diff. Changed paths and raw diffs are not printed. Without \\-\\-check or \\-\\-diff, changed files are rewritten first. Cannot be combined with \\-\\-stdout, or with \\- unless \\-\\-check or \\-\\-diff is given.\n\
            .TP\n.BI \\-\\-stdin\\-filepath \" PATH\"\nName standard input (\\-) in \\-\\-check lines, \\-\\-diff headers, \\-\\-json paths, and error messages; requires \\-, which may appear once.\n\
            .TP\n.B \\-\\-\nTreat all following arguments as paths.\n\
            .TP\n.B \\-\\-version\nPrint the version and exit (only as the sole argument).\n\
            .TP\n.BR \\-h \", \" \\-\\-help\nShow usage summary and exit.\n\
            .SH EXIT STATUS\n\
            .TP\n.B 0\nAll inputs were formatted or already conformant.\n\
            .TP\n.B 1\nAt least one input requires formatting under \\-\\-check or \\-\\-diff.\n\
            .TP\n.B 2\nUsage error, IO failure, or syntax diagnostic in an input file.\n\
            .SH SEE ALSO\n\
            .BR recant (1),\n\
            .BR recant\\-emu (1),\n\
            .BR recant\\-lsp (1)\n";
    out
}

pub(crate) fn render_lsp() -> String {
    let mut out = header(Tool::Lsp, "Language Server Protocol server for Recant");
    out += ".SH SYNOPSIS\n\
            .B recant\\-lsp\n\
            .RB [ \\-\\-stdio \" | \" \\-\\-version \" | \" \\-\\-help ]\n\
            .SH DESCRIPTION\n\
            .B recant\\-lsp\n\
            serves Recant language intelligence over standard input and standard output\n\
            using JSON\\-RPC Language Server Protocol framing, providing live syntax,\n\
            well\\-formedness, secrecy, charge, and energy diagnostics, hover details,\n\
            and workspace navigation.\n\
            .SH OPTIONS\n\
            .TP\n.B \\-\\-stdio\nServe LSP over standard input and standard output. This is the default when no argument is given.\n\
            .TP\n.B \\-\\-version\nPrint the version and exit.\n\
            .TP\n.BR \\-h \", \" \\-\\-help\nShow usage summary and exit.\n\
            .PP\n\
            At most one argument is accepted; all other configuration is exchanged over LSP stdio.\n\
            .SH CAPABILITIES\n\
            .TP\n.B Document sync and diagnostics\n\
            textDocument/didOpen, incremental textDocument/didChange, textDocument/didClose,\n\
            workspace/didChangeWatchedFiles, push textDocument/publishDiagnostics, and LSP 3.17\n\
            pull diagnostics (textDocument/diagnostic and workspace/diagnostic).\n\
            .TP\n.B Navigation and hierarchy\n\
            textDocument/definition, textDocument/typeDefinition, textDocument/implementation,\n\
            textDocument/references, textDocument/documentHighlight, textDocument/documentSymbol,\n\
            workspace/symbol, textDocument/documentLink, textDocument/prepareCallHierarchy,\n\
            callHierarchy/incomingCalls, callHierarchy/outgoingCalls, textDocument/foldingRange,\n\
            and textDocument/selectionRange.\n\
            .TP\n.B Assistance and refactoring\n\
            textDocument/hover, textDocument/signatureHelp, textDocument/completion,\n\
            textDocument/inlayHint, textDocument/codeLens, textDocument/codeAction,\n\
            workspace/executeCommand, textDocument/prepareRename, textDocument/rename,\n\
            and textDocument/linkedEditingRange.\n\
            .TP\n.B Formatting and semantic tokens\n\
            textDocument/formatting, textDocument/rangeFormatting, textDocument/onTypeFormatting,\n\
            textDocument/semanticTokens/full, textDocument/semanticTokens/full/delta,\n\
            and textDocument/semanticTokens/range.\n\
            .SH EXIT STATUS\n\
            .TP\n.B 0\nClean LSP shutdown and exit notification received, or \\-\\-version or \\-\\-help printed.\n\
            .TP\n.B 1\nProtocol framing error, IO failure, or unexpected exit before shutdown.\n\
            .TP\n.B 2\nCommand\\-line usage error: unknown flag, positional argument, or more than one argument.\n\
            .SH SEE ALSO\n\
            .BR recant (1),\n\
            .BR recant\\-emu (1),\n\
            .BR recant\\-fmt (1)\n";
    out
}
