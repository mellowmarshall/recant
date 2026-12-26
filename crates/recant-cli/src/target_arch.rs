#![doc = "CLI target names, hardware variants and shared R-MIR optimization."]

use crate::exit::Exit;
use crate::stages;
use recant_mir::ir::Module;
use recant_mir::target::TargetArch;
use recant_netlist::physical_spec::PhysicalTarget;
use recant_opt::target_opt::{TargetOptConfig, optimize_for_target};

/// A discoverable architecture. Only targets with an R-MIR selector accept
/// `--target-arch`. A physical preset supplies the clock and evidence status.
pub(crate) struct Target {
    pub(crate) name: &'static str,
    pub(crate) arch: Option<Arch>,
    pub(crate) physical: Option<PhysicalTarget>,
    pub(crate) family: &'static str,
}

pub(crate) const TARGETS: &[Target] = &[
    Target {
        name: "pisa",
        arch: Some(Arch::Pisa),
        physical: None,
        family: "PISA-T reversible ISA",
    },
    Target {
        name: "2lal",
        arch: Some(Arch::Lal2),
        physical: Some(PhysicalTarget::Adiabatic2Lal4Phase),
        family: "2LAL adiabatic CMOS",
    },
    Target {
        name: "s2lal",
        arch: Some(Arch::S2lal),
        physical: Some(PhysicalTarget::AdiabaticS2Lal8Phase),
        family: "S2LAL adiabatic CMOS",
    },
    Target {
        name: "rtwo",
        arch: None,
        physical: Some(PhysicalTarget::RtwoResonantMesh8Tap),
        family: "RTWO resonant ring",
    },
    Target {
        name: "optical",
        arch: Some(Arch::Optical),
        physical: Some(PhysicalTarget::OpticalMziPassive),
        family: "Passive optical MZI mesh",
    },
    Target {
        name: "native",
        arch: Some(Arch::Native),
        physical: None,
        family: "Native CPU (C99)",
    },
];

pub(crate) fn names(cost: bool) -> &'static [&'static str] {
    static NAMES: recant_meter::Once<Vec<&str>> = recant_meter::Once::new();
    let values = NAMES.get_or_init(|| {
        TARGETS
            .iter()
            .filter_map(|t| t.arch.map(|arch| [t.name, arch.alias()]))
            .flatten()
            .chain(["all"])
            .collect()
    });
    if cost {
        values
    } else {
        &values[..values.len() - 1]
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
        TARGETS
            .iter()
            .find_map(|target| {
                let arch = target.arch?;
                (raw == target.name || raw == arch.alias()).then_some(arch)
            })
            .ok_or_else(|| {
                format!(
                    "--target-arch: unknown architecture {raw:?} (expected {})",
                    names(cost).join(", ")
                )
            })
    }

    pub(crate) fn alias(self) -> &'static str {
        match self {
            Self::S2lal => "adiabatic-s2lal",
            _ => self.model().name(),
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
