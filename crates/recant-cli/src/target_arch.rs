#![doc = "CLI target names, hardware variants and shared R-MIR optimization."]

use crate::exit::Exit;
use crate::stages;
use recant_mir::ir::Module;
use recant_mir::target::TargetArch;
use recant_opt::target_opt::{TargetOptConfig, optimize_for_target};

const NAMES: &[&str] = &[
    "pisa",
    "pisa-t",
    "2lal",
    "adiabatic-2lal",
    "s2lal",
    "adiabatic-s2lal",
    "optical",
    "optical-mzi",
    "native",
    "native-host",
    "all",
];

pub(crate) fn names(cost: bool) -> &'static [&'static str] {
    if cost {
        NAMES
    } else {
        &NAMES[..NAMES.len() - 1]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arch {
    Pisa,
    Lal2,
    S2lal,
    Optical,
    Native,
}

impl Arch {
    pub(crate) fn parse(raw: &str, cost: bool) -> Result<Self, String> {
        match raw {
            "pisa" | "pisa-t" => Ok(Self::Pisa),
            "2lal" | "adiabatic-2lal" => Ok(Self::Lal2),
            "s2lal" | "adiabatic-s2lal" => Ok(Self::S2lal),
            "optical" | "optical-mzi" => Ok(Self::Optical),
            "native" | "native-host" => Ok(Self::Native),
            _ => Err(format!(
                "--target-arch: unknown architecture {raw:?} (expected {})",
                names(cost).join(", ")
            )),
        }
    }

    pub(crate) fn model(self) -> TargetArch {
        match self {
            Self::Pisa => TargetArch::PisaT,
            Self::Lal2 | Self::S2lal => TargetArch::Adiabatic2Lal,
            Self::Optical => TargetArch::OpticalMzi,
            Self::Native => TargetArch::NativeHost,
        }
    }
}

/// Preserve the default certificate pipeline unless a specific target was requested.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lowering {
    pub(crate) opt: bool,
    pub(crate) target: Option<TargetArch>,
    pub(crate) audit: bool,
}

impl From<bool> for Lowering {
    fn from(opt: bool) -> Self {
        Self {
            opt,
            ..Self::default()
        }
    }
}

impl Lowering {
    pub(crate) fn apply(self, m: Module) -> Result<Module, Exit> {
        if !self.opt {
            return Ok(m);
        }
        let Some(target) = self.target else {
            return Ok(crate::certify::optimized(&m));
        };
        let (out, _) =
            optimize_for_target(&m, target, &TargetOptConfig::default()).map_err(|e| {
                stages::fail(Exit::Compile, format!("--opt --target-arch {target}: {e}"))
            })?;
        Ok(out)
    }
}
