#![doc = "Argument parsing for `recant run`."]

use crate::args::{Cmd, Engine, input_words, run_opts};

pub(crate) fn parse<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    seen: &[(&str, Option<&str>)],
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
    val: &impl Fn(&str) -> Option<&'a str>,
) -> Result<Cmd, String> {
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let Some(second) = files.get(1) {
        return Err(format!("a second file `{second}`"));
    }
    if let (true, Some(file)) = (stdin, files.first()) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `run` takes one input"
        ));
    }
    if !stdin && files.is_empty() {
        return Err("no input file".into());
    }
    let stdin_filepath = val("--stdin-filepath");
    if get("--stdin-filepath").is_some() {
        if stdin_filepath.is_none_or(str::is_empty) {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    let sets = crate::named_store::sets(
        seen.iter()
            .filter(|(f, _)| *f == "--set")
            .filter_map(|(_, v)| *v),
        get("--store").is_some(),
    )?;
    let check = crate::run_check::mode(get)?;
    let run_val = |f: &str| val(f).filter(|_| !(check.both && f == "--engine"));
    let opts = run_opts(&run_val, get("--backward").is_some(), check.both, true)?;
    if opts.engine == Engine::Native && get("--json").is_some() {
        return Err("--json requires --engine mir or emu".into());
    }
    Ok(Cmd::Run {
        trace: crate::run_trace::parse_limit(
            get("--trace").is_some(),
            run_val("--trace-limit"),
            run_val("--engine"),
        )?,
        json: get("--json").is_some(),
        file: files.pop().unwrap_or_default(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
        opts,
        input: input_words(run_val("--input"))?,
        opt: crate::opt_pebble::Opt::of(get)?,
        sets,
        named: get("--named").is_some(),
        check,
        zero_burn: get("--zero-burn").is_some(),
    })
}
