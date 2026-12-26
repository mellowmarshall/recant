#![doc = "Argument parsing for `recant bindgen`."]

use super::{abi::Target, go_layout, ident};
use std::collections::{BTreeMap, BTreeSet};

#[doc = "The bindgen command's arguments."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub(super) file: String,
    pub(super) lang: String,
    pub(super) target: Target,
    pub(super) out: Option<String>,
    pub(super) name: String,
    pub(super) opt: bool,
    pub(super) consts: bool,
    pub(super) check: bool,
    pub(super) json: bool,
    pub(super) zero_burn: bool,
    pub(super) diff: bool,
    #[doc = "The source is standard input (`-` before `--`), and `file` is `-`."]
    pub(super) stdin: bool,
    #[doc = "The path `--stdin-filepath` gives standard input."]
    pub(super) stdin_filepath: Option<String>,
}

impl Args {
    #[doc = "The name of the source: `file`, or for standard input its `--stdin-filepath`, else `-`."]
    pub(super) fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }
}

#[doc = "Parse bindgen's file and flags, rejecting duplicates and unknown options."]
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut file: Option<String> = None;
    let mut stdin_count = 0usize;
    let mut options = BTreeMap::new();
    let mut switches = BTreeSet::new();
    let mut files_only = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" && !files_only {
            files_only = true;
        } else if !files_only
            && matches!(
                a.as_str(),
                "--opt" | "--consts" | "--check" | "--json" | "--zero-burn" | "--diff"
            )
        {
            if !switches.insert(a.as_str()) {
                return Err(format!("duplicate option {a}"));
            }
        } else if !files_only && a.starts_with('-') && a != "-" {
            if !matches!(
                a.as_str(),
                "--lang" | "--target" | "--out" | "--name" | "--stdin-filepath"
            ) {
                return Err(format!("unknown bindgen option `{a}`"));
            }
            let value = it
                .next()
                .filter(|v| !v.starts_with("--"))
                .ok_or_else(|| format!("{a} needs a value"))?;
            if options.insert(a.as_str(), value.clone()).is_some() {
                return Err(format!("duplicate option {a}"));
            }
        } else if !files_only && a == "-" {
            stdin_count += 1;
        } else if file.replace(a.clone()).is_some() {
            return Err("bindgen takes exactly one file".into());
        }
    }
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let (true, Some(f)) = (stdin, &file) {
        return Err(format!(
            "stdin `-` and the file `{f}` together: `bindgen` takes one input"
        ));
    }
    let file = match file {
        Some(file) => file,
        None if stdin => "-".to_string(),
        None => return Err("bindgen needs FILE.rc".into()),
    };
    let stdin_filepath = options.remove("--stdin-filepath");
    if let Some(path) = &stdin_filepath {
        if path.is_empty() {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    let lang = options.remove("--lang").ok_or(
        "bindgen needs --lang c|rust|python|cpp|go|ts|js (aliases py, c++, typescript, javascript)",
    )?;
    if !matches!(
        lang.as_str(),
        "c" | "rust"
            | "python"
            | "py"
            | "cpp"
            | "c++"
            | "go"
            | "ts"
            | "typescript"
            | "js"
            | "javascript"
    ) {
        return Err("bindgen --lang must be c, rust, python or py, cpp or c++, go, ts or typescript, js or javascript".into());
    }
    let target = match options.remove("--target") {
        Some(raw) => {
            let t = Target::parse(&raw)?;
            if t != Target::Host && !matches!(lang.as_str(), "c" | "rust") {
                return Err("--target is supported only for --lang c and --lang rust".into());
            }
            t
        }
        None => Target::Host,
    };
    let name = options.remove("--name").unwrap_or_else(|| "recant".into());
    if lang == "go" {
        go_layout::package(&name)?;
    } else {
        ident::host_identifier(&name, &lang)?;
    }
    if matches!(lang.as_str(), "cpp" | "c++") && (name.ends_with('_') || name == "std") {
        return Err("C++ namespace must not be std or end with an underscore".into());
    }
    let out = options.remove("--out");
    let check = switches.contains("--check");
    if check && out.is_none() {
        return Err("--check requires --out FILE".into());
    }
    let diff = switches.contains("--diff");
    if diff && !check {
        return Err("--diff requires --check".into());
    }
    let input = if stdin {
        stdin_filepath.as_deref()
    } else {
        Some(file.as_str())
    };
    if let (Some(out), Some(input)) = (out.as_deref(), input)
        && crate::args_path::same_file(out, input)
    {
        return Err("--out must not replace the input file".into());
    }
    Ok(Args {
        file,
        lang,
        target,
        out,
        name,
        opt: switches.contains("--opt"),
        consts: switches.contains("--consts"),
        check,
        json: switches.contains("--json"),
        zero_burn: switches.contains("--zero-burn"),
        diff,
        stdin,
        stdin_filepath,
    })
}
