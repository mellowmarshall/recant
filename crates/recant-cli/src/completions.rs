//! Shell completion generation (`recant completions <bash|zsh|fish>`) derived
//! from [`crate::args_flags::COMMANDS`].

use crate::args_flags::{COMMANDS, CommandSpec, flag_summary, flag_values};
use crate::exit::Exit;
use crate::stages;

/// Usage text for `recant completions` in `recant --help`.
pub const USAGE: &str = "  recant completions <bash|zsh|fish>\n";

/// Target shell for completion generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// GNU Bash programmable completion.
    Bash,
    /// Zsh `#compdef` completion.
    Zsh,
    /// Fish shell `complete` script.
    Fish,
}

/// Parsed `recant completions` command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionsCmd {
    /// Target shell.
    pub shell: Shell,
}

/// Parse arguments after `recant completions`.
pub fn parse(rest: &[String]) -> Result<CompletionsCmd, String> {
    match rest {
        [] => Err("`completions` needs a shell: bash, zsh or fish".into()),
        [shell] => match shell.as_str() {
            "bash" => Ok(CompletionsCmd { shell: Shell::Bash }),
            "zsh" => Ok(CompletionsCmd { shell: Shell::Zsh }),
            "fish" => Ok(CompletionsCmd { shell: Shell::Fish }),
            other => Err(format!("unknown shell `{other}`: bash, zsh or fish")),
        },
        [_, extra, ..] => Err(format!("`completions` takes one shell, not `{extra}`")),
    }
}

/// Execute `recant completions`.
pub fn command(c: &CompletionsCmd) -> Result<Exit, Exit> {
    stages::say(&generate(c.shell))?;
    Ok(Exit::Ok)
}

/// Generate a completion script for `shell`.
pub fn generate(shell: Shell) -> String {
    match shell {
        Shell::Bash => bash(),
        Shell::Zsh => zsh(),
        Shell::Fish => fish(),
    }
}

fn flag_name(raw: &str) -> (&str, bool) {
    match raw.strip_suffix('=') {
        Some(name) => (name, true),
        None => (raw, false),
    }
}

fn takes_files(cmd: &str) -> bool {
    !matches!(cmd, "laws" | "editions" | "targets" | "doctor" | "repl")
}

/// What a value-taking flag completes to, in every shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ValueKind {
    /// One of a fixed set of words.
    Choices(&'static [&'static str]),
    /// A directory path.
    Dir,
    /// A file path.
    File,
    /// Free text or a number: nothing is offered, and never a file name.
    Free,
}

/// Classify the value of `flag` on `cmd`.
fn value_kind(cmd: &str, flag: &str) -> ValueKind {
    let vals = flag_values(cmd, flag);
    if !vals.is_empty() {
        return ValueKind::Choices(vals);
    }
    match flag {
        "--project" | "--corpus" => ValueKind::Dir,
        "--out" if matches!(cmd, "doc" | "man") => ValueKind::Dir,
        "-o" | "--out" | "--budgets" | "--params" | "--vectors" | "--load" | "--script"
        | "--stdin-filepath" | "--cmos-rv32" | "--baseline" | "--save-baseline" | "--emit-rc"
        | "--against" | "--verify-ort" => ValueKind::File,
        _ => ValueKind::Free,
    }
}

/// Bash lines that complete a path with `compgen -<action>`, with file name
/// quoting and directory slashes turned on where bash allows it.
fn bash_paths(indent: &str, action: char) -> String {
    format!(
        "{indent}compopt -o filenames 2>/dev/null || true\n\
         {indent}COMPREPLY=($(compgen -{action} -- \"$cur\"))\n"
    )
}

fn bash() -> String {
    let subcommands: Vec<&str> = COMMANDS.iter().map(|c| c.name).collect();
    let mut out = String::from(
        "# bash completion for recant\n\
         _recant_completions() {\n\
           local cur prev cmd i\n\
           COMPREPLY=()\n\
           cur=\"${COMP_WORDS[COMP_CWORD]}\"\n\
           prev=\"${COMP_WORDS[COMP_CWORD-1]}\"\n\
           cmd=\"\"\n\
           for ((i = 1; i < COMP_CWORD; i++)); do\n\
             case \"${COMP_WORDS[i]}\" in\n\
               -*)\n\
                 ;;\n\
               *)\n\
                 cmd=\"${COMP_WORDS[i]}\"\n\
                 break\n\
                 ;;\n\
             esac\n\
           done\n\
           if [[ -z \"$cmd\" ]]; then\n",
    );
    out += &format!(
        "    COMPREPLY=($(compgen -W \"{} --help -h help\" -- \"$cur\"))\n\
           return 0\n\
         fi\n\
         case \"$cmd\" in\n",
        subcommands.join(" ")
    );
    for spec in COMMANDS {
        bash_command(&mut out, spec);
    }
    out += "  esac\n\
            }\n\
            complete -F _recant_completions recant\n";
    out
}

fn bash_command(out: &mut String, spec: &CommandSpec) {
    *out += &format!("    {})\n", spec.name);
    let value_flags: Vec<&str> = spec
        .flags
        .iter()
        .filter_map(|raw| raw.strip_suffix('='))
        .collect();
    if !value_flags.is_empty() {
        *out += "      case \"$prev\" in\n";
        for flag in value_flags {
            *out += &format!("        {flag})\n");
            *out += &match value_kind(spec.name, flag) {
                ValueKind::Choices(vals) => format!(
                    "          COMPREPLY=($(compgen -W \"{}\" -- \"$cur\"))\n",
                    vals.join(" ")
                ),
                ValueKind::Dir => bash_paths("          ", 'd'),
                ValueKind::File => bash_paths("          ", 'f'),
                ValueKind::Free => "          COMPREPLY=()\n".into(),
            };
            *out += "          return 0\n          ;;\n";
        }
        *out += "      esac\n";
    }
    let all_flags: Vec<&str> = spec.flags.iter().map(|raw| flag_name(raw).0).collect();
    if !all_flags.is_empty() {
        *out += &format!(
            "      if [[ \"$cur\" == -* ]]; then\n\
               COMPREPLY=($(compgen -W \"{}\" -- \"$cur\"))\n\
               return 0\n\
             fi\n",
            all_flags.join(" ")
        );
    }
    if spec.name == "spatial" {
        *out += "      if [[ \"${COMP_WORDS[2]}\" == bench || \"${COMP_WORDS[2]}\" == signoff ]]; then return 0; fi\n";
        *out += "      if (( COMP_CWORD > 2 )); then\n";
        *out += &bash_paths("        ", 'f');
        *out += "        return 0\n      fi\n";
    }
    if !spec.choices.is_empty() {
        *out += &format!(
            "      COMPREPLY=($(compgen -W \"{}\" -- \"$cur\"))\n",
            spec.choices.join(" ")
        );
    } else if takes_files(spec.name) {
        *out += &bash_paths("      ", 'f');
    }
    *out += "      ;;\n";
}

fn escape_single(s: &str) -> String {
    s.replace('\'', "'\\''")
}

fn escape_zsh_desc(s: &str) -> String {
    escape_single(s)
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace(':', "\\:")
}

fn zsh() -> String {
    let mut out = String::from(
        "#compdef recant\n\n\
         _recant() {\n\
           local context state state_descr line\n\
           local -a commands\n\
           commands=(\n",
    );
    for spec in COMMANDS {
        out += &format!("    '{}:{}'\n", spec.name, escape_zsh_desc(spec.summary));
    }
    out += "    'help:Show CLI usage and exit codes'\n\
            )\n\
            _arguments -C \\\n\
              '(-h --help)'{-h,--help}'[Show CLI usage and exit codes]' \\\n\
              '1:command:->cmd' \\\n\
              '*::arg:->args'\n\
            case \"$state\" in\n\
              cmd)\n\
                _describe -t commands 'recant command' commands\n\
                ;;\n\
              args)\n\
                case \"$words[1]\" in\n";
    for spec in COMMANDS {
        zsh_command(&mut out, spec);
    }
    out += "      esac\n\
                  ;;\n\
              esac\n\
            }\n\n\
            _recant \"$@\"\n";
    out
}

fn zsh_command(out: &mut String, spec: &CommandSpec) {
    *out += &format!("        {})\n          _arguments", spec.name);
    for raw in spec.flags {
        let (flag, takes_val) = flag_name(raw);
        let desc = escape_zsh_desc(flag_summary(flag));
        if takes_val {
            let action = match value_kind(spec.name, flag) {
                ValueKind::Choices(vals) => format!(":value:({})", vals.join(" ")),
                ValueKind::Dir => ":dir:_directories".into(),
                ValueKind::File => ":value:_files".into(),
                ValueKind::Free if flag == "--commands" => ":commands:".into(),
                ValueKind::Free => ":value:".into(),
            };
            *out += &format!(" \\\n            '{flag}[{desc}]{action}'");
        } else {
            *out += &format!(" \\\n            '{flag}[{desc}]'");
        }
    }
    if !spec.choices.is_empty() {
        *out += &format!(" \\\n            '1:target:({})'", spec.choices.join(" "));
    } else if takes_files(spec.name) {
        *out += " \\\n            '*:file:_files'";
    }
    if spec.name == "spatial" {
        *out += " \\\n            '2:file:_files'";
    }
    *out += "\n          ;;\n";
}

fn fish() -> String {
    let mut out = String::from(
        "# fish completion for recant\n\
         complete -c recant -f -n '__fish_use_subcommand' -s h -l help -d 'Show CLI usage and exit codes'\n\
         complete -c recant -f -n '__fish_use_subcommand' -a 'help' -d 'Show CLI usage and exit codes'\n",
    );
    for spec in COMMANDS {
        out += &format!(
            "complete -c recant -f -n '__fish_use_subcommand' -a '{}' -d '{}'\n",
            spec.name,
            escape_single(spec.summary)
        );
    }
    for spec in COMMANDS {
        let cond = format!("__fish_seen_subcommand_from {}", spec.name);
        for choice in spec.choices {
            out += &format!("complete -c recant -f -n '{cond}' -a '{choice}'\n");
        }
        if spec.name == "spatial" {
            out += "complete -c recant -F -n '__fish_seen_subcommand_from spatial; and __fish_seen_subcommand_from check mir run cgen retime abi netlist'\n";
        }
        let no_files = spec.choices.is_empty() && !takes_files(spec.name);
        if no_files {
            out += &format!("complete -c recant -f -n '{cond}'\n");
        }
        let file_value = if no_files { "-r -F" } else { "-r" };
        for raw in spec.flags {
            let (flag, takes_val) = flag_name(raw);
            let opt = if let Some(long) = flag.strip_prefix("--") {
                format!("-l {long}")
            } else if let Some(short) = flag.strip_prefix('-') {
                format!("-s {short}")
            } else {
                continue;
            };
            let desc = escape_single(flag_summary(flag));
            if takes_val {
                let value = match value_kind(spec.name, flag) {
                    ValueKind::Choices(vals) => format!("-x -a '{}'", vals.join(" ")),
                    ValueKind::Dir => "-x -a '(__fish_complete_directories)'".into(),
                    ValueKind::File => file_value.into(),
                    ValueKind::Free => "-r -f".into(),
                };
                out += &format!("complete -c recant -n '{cond}' {opt} {value} -d '{desc}'\n");
            } else {
                out += &format!("complete -c recant -n '{cond}' {opt} -d '{desc}'\n");
            }
        }
    }
    out
}
