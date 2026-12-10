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
    "--commands=",
    "--script=",
    "--json",
    "--named",
];

#[doc = "Options for an interactive or scripted trace session."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub(crate) file: String,
    pub(crate) run: RunOpts,
    pub(crate) sets: Vec<(String, String)>,
    pub(crate) input: Vec<u32>,
    pub(crate) opt: bool,
    pub(crate) max_events: usize,
    pub(crate) commands: Option<String>,
    pub(crate) script: Option<String>,
    pub(crate) json: bool,
    pub(crate) named: bool,
    pub(crate) zero_burn: bool,
}

pub(crate) fn parse(args: &[String]) -> Result<Args, String> {
    let mut values = std::collections::BTreeMap::new();
    let mut sets = Vec::new();
    let mut file = None;
    let mut files_only = false;
    let mut args = args.iter();
    while let Some(a) = args.next() {
        if a == "--" && !files_only {
            files_only = true;
        } else if !files_only && a.starts_with('-') && a != "-" {
            let flag = FLAGS
                .iter()
                .find(|f| f.trim_end_matches('=') == a)
                .ok_or_else(|| format!("debug takes no flag `{a}`"))?;
            let value = if flag.ends_with('=') {
                args.next()
                    .ok_or_else(|| format!("{a} needs a value"))?
                    .as_str()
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
    if script.is_some() && values.contains_key("--commands") {
        return Err("--script and --commands cannot be combined".into());
    }
    Ok(Args {
        file: file.ok_or("no input file")?,
        run: RunOpts {
            store: values.get("--store").map(|v| store(v)).transpose()?,
            backward: values.contains_key("--backward"),
            engine: Engine::Mir,
            fuel: num("--fuel", DEFAULT_FUEL)?,
            budget: num("--budget", DEFAULT_BUDGET)?,
            steps: 0,
        },
        sets: crate::named_store::sets(sets, values.contains_key("--store"))?,
        input: words(values.get("--input").copied().unwrap_or_default())?,
        opt: values.contains_key("--opt"),
        max_events,
        commands: values.get("--commands").map(|v| (*v).to_owned()),
        script,
        json: values.contains_key("--json"),
        named: values.contains_key("--named"),
        zero_burn: values.contains_key("--zero-burn"),
    })
}
