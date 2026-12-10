use crate::args::Engine;
use recant_ast::runs::{DEFAULT_BUDGET, DEFAULT_FUEL, word};
use recant_emu::step::DEFAULT_STEPS;

#[doc = "The usage line of `recant repl`."]
pub const USAGE: &str = "  recant repl [--load FILE.rc] [--script FILE | --commands \"LINE; ...\"] [--opt] [--engine mir|emu] [--fuel N] [--budget N] [--steps N] [--json]
";

#[doc = "The flags of `recant repl`; a trailing `=` takes a value."]
pub const FLAGS: &[&str] = &[
    "--load=",
    "--commands=",
    "--script=",
    "--opt",
    "--fuel=",
    "--budget=",
    "--engine=",
    "--steps=",
    "--json",
];

#[doc = "Options for an interactive or scripted reversible scratchpad."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub(crate) load: Option<String>,
    pub(crate) commands: Option<String>,
    pub(crate) script: Option<String>,
    pub(crate) opt: bool,
    pub(crate) fuel: u32,
    pub(crate) budget: u32,
    pub(crate) engine: Engine,
    pub(crate) steps: u64,
    pub(crate) json: bool,
}

pub(crate) fn parse(args: &[String]) -> Result<Args, String> {
    let mut values = std::collections::BTreeMap::new();
    let mut args = args.iter();
    while let Some(a) = args.next() {
        let flag = FLAGS
            .iter()
            .find(|f| f.trim_end_matches('=') == a)
            .ok_or_else(|| match a.starts_with('-') {
                true => format!("`repl` takes no flag `{a}`"),
                false => format!("`repl` takes no file `{a}`; use --load {a}"),
            })?;
        let value = match flag.ends_with('=') {
            true => args
                .next()
                .ok_or_else(|| format!("`{a}` needs a value"))?
                .as_str(),
            false => "",
        };
        if values.insert(a.as_str(), value).is_some() {
            return Err(format!("`{a}` is given twice"));
        }
    }
    let num = |flag, default| {
        values
            .get(flag)
            .map_or(Ok(default), |v| word(v).map_err(|e| format!("{flag}: {e}")))
    };
    let engine = match values.get("--engine").copied() {
        None | Some("mir") => Engine::Mir,
        Some("emu") => Engine::Emu,
        Some(e) => return Err(format!("--engine: unknown engine `{e}`: mir or emu")),
    };
    let steps = match values.get("--steps") {
        None => DEFAULT_STEPS,
        Some(v) => u64::from(word(v).map_err(|e| format!("--steps: {e}"))?),
    };
    let script = values.get("--script").map(|v| (*v).to_owned());
    if script.as_deref() == Some("") {
        return Err("--script needs a file".into());
    }
    if script.is_some() && values.contains_key("--commands") {
        return Err("--script and --commands cannot be combined".into());
    }
    Ok(Args {
        load: values.get("--load").map(|v| (*v).to_owned()),
        commands: values.get("--commands").map(|v| (*v).to_owned()),
        script,
        opt: values.contains_key("--opt"),
        fuel: num("--fuel", DEFAULT_FUEL)?,
        budget: num("--budget", DEFAULT_BUDGET)?,
        engine,
        steps,
        json: values.contains_key("--json"),
    })
}
