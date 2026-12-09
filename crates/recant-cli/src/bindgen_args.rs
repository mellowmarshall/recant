#![doc = "Argument parsing for `recant bindgen`."]

use super::{go_layout, ident};
use std::collections::{BTreeMap, BTreeSet};

#[doc = "The bindgen command's arguments."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub(super) file: String,
    pub(super) lang: String,
    pub(super) out: Option<String>,
    pub(super) name: String,
    pub(super) opt: bool,
    pub(super) consts: bool,
    pub(super) check: bool,
    pub(super) json: bool,
    pub(super) zero_burn: bool,
    pub(super) diff: bool,
}

#[doc = "Parse bindgen's file and flags, rejecting duplicates and unknown options."]
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut file = None;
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
            if !matches!(a.as_str(), "--lang" | "--out" | "--name") {
                return Err(format!("unknown bindgen option `{a}`"));
            }
            let value = it
                .next()
                .filter(|v| !v.starts_with("--"))
                .ok_or_else(|| format!("{a} needs a value"))?;
            if options.insert(a.as_str(), value.clone()).is_some() {
                return Err(format!("duplicate option {a}"));
            }
        } else if file.replace(a.clone()).is_some() {
            return Err("bindgen takes exactly one file".into());
        }
    }
    let file = file.ok_or("bindgen needs FILE.rc")?;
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
    if out
        .as_ref()
        .is_some_and(|p| crate::args::same_file(p, &file))
    {
        return Err("--out must not replace the input file".into());
    }
    Ok(Args {
        file,
        lang,
        out,
        name,
        opt: switches.contains("--opt"),
        consts: switches.contains("--consts"),
        check,
        json: switches.contains("--json"),
        zero_burn: switches.contains("--zero-burn"),
        diff,
    })
}
