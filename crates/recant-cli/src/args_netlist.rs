//! Arguments for `recant netlist` (`crate::netlist_cmd`), parsed through
//! `crate::args::parse`: each flag at most once, one `.rc` input file, and
//! `-o` guarded against overwriting the input.

use crate::target_arch::Arch;
use recant_netlist::verilog::is_top_module_name;

#[doc = "Usage line for `recant --help`."]
pub const USAGE: &str = "  recant netlist FILE.rc [--target cmos|optical] [--target-arch ARCH] [--opt] [--width W] [--zero v1,v2]\n                     [--top NAME] [--verify] [--multi-arch-report] [--signoff] [--json | --markdown] [-o OUT]\n";

#[doc = "Flags accepted by `recant netlist`; a trailing `=` marks a value flag."]
pub const FLAGS: &[&str] = &[
    "--target-arch=",
    "--opt",
    "--multi-arch-report",
    "--signoff",
    "--markdown",
    "--target=",
    "--width=",
    "--zero=",
    "--top=",
    "--verify",
    "--json",
    "-o=",
];

#[doc = "Netlist synthesis target backend."]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    #[doc = "Scheduled 2LAL CMOS structural Verilog (default)."]
    #[default]
    Cmos,
    #[doc = "Optical/photonic Clements rectangular MZI mesh."]
    Optical,
    /// S2LAL SPICE with eight power clocks.
    S2lal,
}

/// Direct synthesis backends, independent of the optional extraction model.
pub(crate) fn backend(arch: Arch) -> Option<Target> {
    match arch {
        Arch::Lal2 => Some(Target::Cmos),
        Arch::S2lal => Some(Target::S2lal),
        Arch::Optical => Some(Target::Optical),
        Arch::Pisa | Arch::Native => None,
    }
}

#[doc = "Parsed `recant netlist` command."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetlistCmd {
    #[doc = "Input `.rc` source path."]
    pub file: String,
    #[doc = "Synthesis target (`cmos` or `optical`)."]
    pub target: Target,
    /// R-MIR optimization model when selected.
    pub arch: Option<recant_mir::target::TargetArch>,
    /// Apply R-MIR optimization before synthesis.
    pub opt: bool,
    /// Compare resources and check timing across all eligible backends.
    pub report: bool,
    #[doc = "Word width in bits (`1..=32`, default `32`)."]
    pub width: usize,
    #[doc = "Store variables fixed to 0 at start (ancillas)."]
    pub zero: Vec<String>,
    #[doc = "Optional explicit top module name (defaults to file stem)."]
    pub top: Option<String>,
    #[doc = "Verify forward and reverse netlist outputs against `// run:` vectors."]
    pub verify: bool,
    #[doc = "Emit one structured JSON object on stdout."]
    pub json: bool,
    #[doc = "Optional output file path (defaults to stdout)."]
    pub out: Option<String>,
}

#[doc = "Build a [`NetlistCmd`] from its input file and parsed flag values."]
pub fn parse<'a>(
    file: String,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
    val: &impl Fn(&str) -> Option<&'a str>,
) -> Result<NetlistCmd, String> {
    let opt = get("--opt").is_some();
    let arch = val("--target-arch")
        .map(|v| Arch::parse(v, false))
        .transpose()?;
    let report = get("--multi-arch-report").is_some() || get("--signoff").is_some();
    if get("--markdown").is_some() && (!report || get("--json").is_some()) {
        return Err(
            "--markdown needs --multi-arch-report or --signoff and conflicts with --json".into(),
        );
    }
    if val("--target").is_some() && arch.is_some() {
        return Err("choose either --target or --target-arch".into());
    }
    if report && val("--target").is_some() {
        return Err("--target conflicts with --signoff and --multi-arch-report".into());
    }
    if report && arch.is_some() && !opt {
        return Err("--target-arch requires --opt with --signoff or --multi-arch-report".into());
    }
    let target = match val("--target") {
        None => match arch.and_then(backend) {
            Some(target) => target,
            None if arch.is_some() && !opt => {
                return Err("pisa and native require --opt on netlist".into());
            }
            None => Target::Cmos,
        },
        Some("cmos") => Target::Cmos,
        Some("optical") => Target::Optical,
        Some(other) => {
            return Err(format!(
                "--target: unknown target {other:?} (expected cmos or optical)"
            ));
        }
    };
    let width = match val("--width") {
        Some(raw) => {
            if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!(
                    "--width: invalid value {raw:?} (expected integer 1..=32)"
                ));
            }
            let w: usize = raw
                .parse()
                .map_err(|_| format!("--width: invalid value {raw:?} (expected integer 1..=32)"))?;
            if w == 0 || w > 32 {
                return Err(format!("--width: {w} is out of range 1..=32"));
            }
            w
        }
        None => 32,
    };
    let mut zero = Vec::new();
    if let Some(raw) = val("--zero") {
        if raw.is_empty() {
            return Err("--zero value cannot be empty".into());
        }
        for name in raw.split(',') {
            if name.is_empty() {
                return Err(format!("empty variable name in --zero {raw:?}"));
            }
            if zero.iter().any(|existing: &String| existing == name) {
                return Err(format!("duplicate --zero variable {name:?}"));
            }
            zero.push(name.to_string());
        }
    }
    let top = match val("--top") {
        Some(name) => {
            if !is_top_module_name(name) {
                return Err(format!("invalid Verilog top module name {name:?}"));
            }
            Some(name.to_string())
        }
        None => None,
    };
    let out = match val("-o") {
        Some("") => return Err("-o needs a file path".into()),
        Some(p) => Some(p.to_string()),
        None => None,
    };
    Ok(NetlistCmd {
        file,
        arch: arch.map(Arch::model),
        opt,
        report,
        target,
        width,
        zero,
        top,
        verify: get("--verify").is_some(),
        json: get("--json").is_some(),
        out,
    })
}
