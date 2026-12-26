use crate::args::{Engine, RunOpts};
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, store, word, words};

pub(crate) const FLAGS: &[&str] = &[
    "--store=",
    "--set=",
    "--input=",
    "--backward",
    "--fuel=",
    "--budget=",
    "--opt",
    "--zero-burn",
    "--max-events=",
    "--stdin-filepath=",
    "--commands=",
    "--script=",
    "--json",
    "--rpc",
    "--named",
];

#[doc = "Options for an interactive or scripted trace session."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub(crate) file: String,
    pub(crate) stdin: bool,
    pub(crate) stdin_filepath: Option<String>,
    pub(crate) run: RunOpts,
    pub(crate) sets: Vec<(String, String)>,
    pub(crate) input: Vec<u32>,
    pub(crate) opt: bool,
    pub(crate) max_events: usize,
    pub(crate) commands: Option<String>,
    pub(crate) script: Option<String>,
    pub(crate) json: bool,
    pub(crate) rpc: bool,
    pub(crate) named: bool,
    pub(crate) zero_burn: bool,
}

impl Args {
    pub(crate) fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }
}

fn is_flag_token(token: &str) -> bool {
    matches!(token, "--" | "-h" | "--help")
        || FLAGS.iter().any(|f| f.trim_end_matches('=') == token)
}

pub(crate) fn parse(args: &[String]) -> Result<Args, String> {
    let mut values = std::collections::BTreeMap::new();
    let mut sets = Vec::new();
    let mut file = None;
    let mut stdin_count = 0usize;
    let mut files_only = false;
    let mut args = args.iter();
    while let Some(a) = args.next() {
        if a == "--" && !files_only {
            files_only = true;
        } else if !files_only && a == "-" {
            stdin_count += 1;
        } else if !files_only && a.starts_with('-') {
            let flag = FLAGS
                .iter()
                .find(|f| f.trim_end_matches('=') == a)
                .ok_or_else(|| format!("debug takes no flag `{a}`"))?;
            let value = if flag.ends_with('=') {
                let v = args
                    .next()
                    .ok_or_else(|| format!("{a} needs a value"))?
                    .as_str();
                if a == "--stdin-filepath" && is_flag_token(v) {
                    return Err("--stdin-filepath needs a value".into());
                }
                v
            } else {
                ""
            };
            if a == "--set" {
                sets.push(value);
            } else if values.insert(a.as_str(), value).is_some() {
                return Err(format!("{a} is given twice"));
            }
        } else if file.replace(a.clone()).is_some() {
            return Err(format!("a second file `{a}`"));
        }
    }
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let (true, Some(file)) = (stdin, &file) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `debug` takes one input"
        ));
    }
    if !stdin && file.is_none() {
        return Err("no input file".into());
    }
    let stdin_filepath = values.get("--stdin-filepath").copied();
    if let Some(path) = stdin_filepath {
        if path.is_empty() {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    let num = |flag, default| {
        values
            .get(flag)
            .map_or(Ok(default), |v| word(v).map_err(|e| format!("{flag}: {e}")))
    };
    let max_events = values.get("--max-events").map_or(Ok(100_000), |v| {
        v.parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| "--max-events must be a positive integer".to_string())
    })?;
    let script = values.get("--script").map(|v| (*v).to_owned());
    if script.as_deref() == Some("") {
        return Err("--script needs a file".into());
    }
    let commands = values.get("--commands").map(|v| (*v).to_owned());
    if script.is_some() && commands.is_some() {
        return Err("--script and --commands cannot be combined".into());
    }
    let json = values.contains_key("--json");
    let rpc = values.contains_key("--rpc");
    if rpc && json {
        return Err("--rpc and --json cannot be combined".into());
    }
    if rpc && commands.is_some() {
        return Err("--rpc and --commands cannot be combined".into());
    }
    let commands_from_stdin = commands.is_none() && matches!(script.as_deref(), None | Some("-"));
    if stdin && commands_from_stdin {
        return Err(
            "stdin cannot supply both the program and debugger commands: pass --commands or --script FILE"
                .into(),
        );
    }
    let sets = crate::named_store::sets(sets, values.contains_key("--store"))?;
    for (path, _) in &sets {
        crate::named_store::parse_path(path).map_err(|e| format!("--set `{path}`: {e}"))?;
    }
    Ok(Args {
        file: file.unwrap_or_default(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
        run: RunOpts {
            store: values.get("--store").map(|v| store(v)).transpose()?,
            backward: values.contains_key("--backward"),
            engine: Engine::Mir,
            fuel: num("--fuel", DEFAULT_FUEL)?,
            budget: num("--budget", DEFAULT_BUDGET)?,
            steps: 0,
        },
        sets,
        input: words(values.get("--input").copied().unwrap_or_default())?,
        opt: values.contains_key("--opt"),
        max_events,
        commands,
        script,
        json,
        rpc,
        named: values.contains_key("--named"),
        zero_burn: values.contains_key("--zero-burn"),
    })
}
