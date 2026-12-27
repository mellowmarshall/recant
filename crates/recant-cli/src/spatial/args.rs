use recant_mir::spatial::LinkKind;
use std::collections::BTreeSet;

pub(crate) const ACTIONS: &[&str] = &[
    "check", "mir", "run", "cgen", "bench", "retime", "abi", "netlist", "signoff",
];
pub(crate) const FLAGS: &[&str] = &[
    "--json",
    "--store=",
    "--reverse",
    "--roundtrip",
    "--fabric=",
    "--out=",
    "--pipeline=",
    "--budget=",
    "--markdown",
];
pub(crate) const FABRICS: &[&str] = &["wire", "hybrid_bond", "serdes", "wdm"];
pub(crate) const PIPELINES: &[&str] = &[
    "fft8_q15",
    "fir_q15",
    "chacha20_arx",
    "haar_lift",
    "rev_transformer",
];
pub(crate) const USAGE: &str = "  recant spatial check FILE.rc|- [--json]
  recant spatial mir FILE.rc|- [--store W,W,...] [--json]
  recant spatial run FILE.rc|- [--store W,W,...] [--reverse | --roundtrip]
                     [--fabric wire|hybrid_bond|serdes|wdm] [--json]
  recant spatial cgen FILE.rc|- [--out FILE] [--json]
  recant spatial bench [--pipeline NAME] [--json | --markdown]
  recant spatial retime FILE.rc|- [--budget N] [--store W,W,...] [--json | --markdown]
  recant spatial abi FILE.rc|- --out DIR [--json]
  recant spatial netlist FILE.rc|- --out DIR [--json]
  recant spatial signoff [--fabric wire|hybrid_bond|serdes|wdm] [--json | --markdown]
    Retime limits total FIFO words. The default is the deadlock-free minimum.
    ABI and netlist use the source stem (spatial for stdin) and require new files.
    Use the full flat store (default all zeros, limit 16777216 words).
    Reverse starts at the end store.
    Pipelines: fft8_q15, fir_q15, chacha20_arx, haar_lift, rev_transformer.
";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Direction {
    #[default]
    Forward,
    Reverse,
    Roundtrip,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Check,
    Mir,
    Run,
    Cgen,
    Bench,
    Retime,
    Abi,
    Netlist,
    Signoff,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub(super) action: Action,
    pub(super) file: String,
    pub(super) stdin: bool,
    pub(super) json: bool,
    pub(super) store: Option<Vec<u32>>,
    pub(super) direction: Direction,
    pub(super) fabric: Option<LinkKind>,
    pub(super) out: Option<String>,
    pub(super) budget: Option<usize>,
    pub(super) pipeline: Option<String>,
    pub(super) markdown: bool,
}

pub(crate) fn parse(args: &[String]) -> Result<Option<Args>, String> {
    let (name, rest) = args.split_first().ok_or("spatial needs an action")?;
    let action = match name.as_str() {
        "-h" | "--help" if rest.is_empty() => return Ok(None),
        "check" => Action::Check,
        "mir" => Action::Mir,
        "run" => Action::Run,
        "cgen" => Action::Cgen,
        "bench" => Action::Bench,
        "retime" => Action::Retime,
        "abi" => Action::Abi,
        "netlist" => Action::Netlist,
        "signoff" => Action::Signoff,
        _ => return Err(format!("unknown spatial action '{name}'")),
    };
    if matches!(rest, [flag] if flag == "-h" || flag == "--help") {
        return Ok(None);
    }
    let needs_file = !matches!(action, Action::Bench | Action::Signoff);
    let mut parsed = Args {
        action,
        file: String::new(),
        stdin: false,
        json: false,
        store: None,
        direction: Direction::Forward,
        fabric: None,
        out: None,
        budget: None,
        pipeline: None,
        markdown: false,
    };
    let mut seen = BTreeSet::new();
    let mut files_only = false;
    let mut iter = rest.iter();
    while let Some(token) = iter.next() {
        if !files_only && token == "--" {
            files_only = true;
            continue;
        }
        if files_only || !token.starts_with('-') || token == "-" {
            if !needs_file || !parsed.file.is_empty() || token.is_empty() {
                return Err(format!("unexpected argument '{token}' for spatial {name}"));
            }
            parsed.stdin = !files_only && token == "-";
            parsed.file = token.clone();
            continue;
        }
        let flag = token.as_str();
        if !seen.insert(flag) {
            return Err(format!("repeated flag {flag}"));
        }
        let mut value = || {
            iter.next()
                .filter(|v| !v.is_empty() && !v.starts_with('-'))
                .map(String::as_str)
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match (&parsed.action, flag) {
            (_, "--json") => parsed.json = true,
            (Action::Mir | Action::Run | Action::Retime, "--store") => {
                parsed.store =
                    Some(recant_ast::runs::store(value()?).map_err(|e| format!("--store: {e}"))?);
            }
            (Action::Run, "--reverse" | "--roundtrip") => {
                if parsed.direction != Direction::Forward {
                    return Err("--reverse and --roundtrip are mutually exclusive".into());
                }
                parsed.direction = if flag == "--reverse" {
                    Direction::Reverse
                } else {
                    Direction::Roundtrip
                };
            }
            (Action::Run | Action::Signoff, "--fabric") => {
                let key = value()?;
                parsed.fabric = Some(LinkKind::parse(key).ok_or_else(|| {
                    format!("unknown fabric '{key}', expected {}", FABRICS.join(", "))
                })?);
            }
            (Action::Retime, "--budget") => {
                parsed.budget = Some(
                    value()?
                        .parse()
                        .map_err(|_| "--budget needs a nonnegative FIFO word count")?,
                );
            }
            (Action::Cgen | Action::Abi | Action::Netlist, "--out") => {
                parsed.out = Some(value()?.to_owned())
            }
            (Action::Bench | Action::Retime | Action::Signoff, "--markdown") => {
                parsed.markdown = true
            }
            (Action::Bench, "--pipeline") => {
                let key = value()?;
                if !PIPELINES.contains(&key) {
                    return Err(format!(
                        "unknown pipeline '{key}', expected {}",
                        PIPELINES.join(", ")
                    ));
                }
                parsed.pipeline = Some(key.to_owned());
            }
            _ => return Err(format!("spatial {name} takes no flag '{flag}'")),
        }
    }
    if needs_file && parsed.file.is_empty() {
        return Err(format!("spatial {name} needs a file"));
    }
    if matches!(parsed.action, Action::Abi | Action::Netlist) && parsed.out.is_none() {
        return Err(format!("spatial {name} needs --out DIR"));
    }
    if parsed.json && parsed.markdown {
        return Err("--json and --markdown are mutually exclusive".into());
    }
    crate::args_path::guard_output(parsed.out.as_deref(), parsed.stdin, &parsed.file, None)?;
    Ok(Some(parsed))
}
