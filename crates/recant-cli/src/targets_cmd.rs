#![doc = "Architecture discovery for people and tools, in CLI registry order."]

use crate::args_netlist;
use crate::exit::Exit;
use crate::stages;
use crate::target_arch::{Arch, TARGETS, Target};
use recant_mir::target::TargetArch;
use recant_netlist::physical_spec::{PhysicalTargetSpec, Waveform};
use recant_syntax::render::string;
use std::fmt::Write;

pub(crate) const PROVENANCE_LEGEND: &str = "[A] marks the analytical R-MIR static model. [I] UNCALIBRATED marks physical preset estimates.";

fn default_target() -> &'static str {
    TARGETS
        .iter()
        .find(|t| t.arch.map(Arch::model) == Some(TargetArch::default()))
        .expect("registered default architecture")
        .name
}

impl Target {
    fn commands(&self) -> &'static [&'static str] {
        match self.arch {
            None => &[],
            Some(arch) if args_netlist::backend(arch).is_some() => {
                &["cost", "opt", "netlist", "run", "build", "cgen"]
            }
            Some(_) => &["cost", "opt", "run", "build", "cgen"],
        }
    }

    fn provenance(&self) -> &'static str {
        match self.physical {
            Some(_) => PhysicalTargetSpec::PROVENANCE,
            None => "[A]",
        }
    }

    fn json(&self) -> String {
        let spec = self.physical.map(PhysicalTargetSpec::new);
        let aliases = self.arch.map(|a| string(a.alias())).unwrap_or_default();
        let model = self
            .arch
            .map_or_else(|| "null".into(), |a| string(a.model().name()));
        let phases = spec.map_or_else(|| "null".into(), |s| s.phase_count.to_string());
        let optical = spec.is_some_and(|s| s.waveform == Waveform::PassiveOptical);
        let adiabatic = spec.is_some_and(|s| s.family().is_some());
        let commands = self
            .commands()
            .iter()
            .map(|s| string(s))
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "    {{\"name\":{},\"aliases\":[{aliases}],\"model\":{model},\"phase_count\":{phases},\
             \"family\":{},\"optical\":{optical},\"adiabatic\":{adiabatic},\
             \"commands\":[{commands}],\"provenance\":{}}}",
            string(self.name),
            string(self.family),
            string(self.provenance()),
        )
    }
}

fn targets_json() -> String {
    let rows = TARGETS.iter().map(Target::json).collect::<Vec<_>>();
    format!(
        "{{\n  \"schema\": \"recant.targets.v1\",\n  \"default_target\": {},\n  \"targets\": [\n{}\n  ]\n}}\n",
        string(default_target()),
        rows.join(",\n"),
    )
}

fn targets_table() -> String {
    let mut out = format!("Default target: {}\n", default_target());
    let mut row =
        |name: &str, alias: &str, phases: &str, family: &str, commands: &str, source: &str| {
            let _ = writeln!(
                out,
                "{name:<7}  {alias:<15}  {phases:>6}  {family:<24}  {commands:<31}  {source}"
            );
        };
    row(
        "Target",
        "Alias",
        "Phases",
        "Family",
        "Commands",
        "Provenance",
    );
    for t in TARGETS {
        let alias = t.arch.map_or("-", Arch::alias);
        let phases = t.physical.map_or_else(
            || "-".into(),
            |p| PhysicalTargetSpec::new(p).phase_count.to_string(),
        );
        let commands = if t.commands().is_empty() {
            "physical preset only".into()
        } else {
            t.commands().join(",")
        };
        row(t.name, alias, &phases, t.family, &commands, t.provenance());
    }
    let _ = writeln!(out, "{PROVENANCE_LEGEND}");
    out.push_str(
        "opt means --opt (required for run, build and cgen). netlist indicates direct synthesis.\n",
    );
    out
}

pub(crate) fn command(json: bool) -> Result<Exit, Exit> {
    let text = if json {
        targets_json()
    } else {
        targets_table()
    };
    stages::say(&text)?;
    Ok(Exit::Ok)
}
