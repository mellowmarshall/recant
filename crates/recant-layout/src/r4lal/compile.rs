#![doc = "One-shot compiler from Recant source to checked GDSII, post-route SPICE, and A-STA."]

use std::collections::{BTreeMap, BTreeSet};

use recant_netlist::asta_types::{AstaReport, NetRc};
use recant_netlist::r4lal::R4lalNetlist;
use recant_netlist::r4lal_lower::lower_rc_source_r4lal;
use recant_netlist::r4lal_spice::wire_port_bases;
use recant_onnx::silicon::{SiliconOptions, SiliconProgram};

use crate::r4lal::assemble::{Top, assemble};
use crate::r4lal::core::{Core, build_core};
use crate::r4lal::foundry_lvs::{Plates, reference};
use crate::r4lal::htree::MIN_BALLAST_F;
use crate::r4lal::library::CellLibrary;
use crate::r4lal::lvs;
use crate::r4lal::post_spice::{ClockView, emit};
use crate::r4lal::rc::{Mesh, meshes};
use crate::r4lal::signoff::{ClockTreeRc, SignoffSetup, WireMap, network, reduce};
use crate::r4lal::spice_in::SpiceLib;
use crate::r4lal::verify::{Checked, Expected, ExpectedPin, PhysicalCheck, check_gds};

const BALANCE_PASSES: usize = 4;
const BALANCE_GOAL: f64 = 1e-3;

#[doc = "A `.rc` program and the word width to synthesize."]
#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    #[doc = "Design name; also the GDSII top structure and SPICE subcircuit name."]
    pub name: &'a str,
    #[doc = "Recant source text."]
    pub text: &'a str,
    #[doc = "Word width in bits."]
    pub width: usize,
    #[doc = "Variables that start at zero."]
    pub zero: &'a [&'a str],
}

#[doc = "Everything the compiler emits for one design."]
#[derive(Clone, Debug)]
pub struct SiliconBuild {
    #[doc = "Lowered reversible netlist."]
    pub net: R4lalNetlist,
    #[doc = "Hierarchical GDSII stream."]
    pub gds: Vec<u8>,
    #[doc = "Post-route hierarchical SPICE netlist."]
    pub spice: String,
    #[doc = "The same netlist with each clock mesh replaced by its Elmore-matched star, for long transients."]
    pub sim_spice: String,
    #[doc = "Flat reference for the unmodified foundry LVS deck; MIM plates are isolated because that deck cannot connect them."]
    pub lvs_reference: String,
    #[doc = "Flat reference with MIM plates tied to `p0..p3` and `vss` as drawn."]
    pub lvs_reference_tied: String,
    #[doc = "Checks run on the emitted GDSII bytes."]
    pub check: PhysicalCheck,
    #[doc = "Per-phase clock-tree RC extracted from the polygons."]
    pub clock: [ClockTreeRc; 4],
    #[doc = "A-STA report."]
    pub asta: AstaReport,
    #[doc = "Macro width in micrometres."]
    pub width_um: f64,
    #[doc = "Macro height in micrometres."]
    pub height_um: f64,
    #[doc = "Worst extracted signal rail capacitance across routed nets, in farads."]
    pub worst_rail_cap_f: f64,
    #[doc = "Placed library cells, including keepers and boundary stubs."]
    pub placed_cells: usize,
    #[doc = "Arithmetic overflow contract (`exact_no_overflow`, `exact_bounded_input`, or `modular_wrap`)."]
    pub arithmetic: &'static str,
    #[doc = "Bounded signed INT8 input range `[lo, hi]` when `exact_bounded_input` is active."]
    pub input_range: Option<(i32, i32)>,
}

impl SiliconBuild {
    #[doc = "Error naming the first failed scratch, physical, or timing check, if any."]
    pub fn verdict(&self) -> Result<(), String> {
        if !self.net.zero_garbage || self.net.dirty_scratch_bits != 0 {
            return Err(format!(
                "{}: dirty scratch outputs (zero_garbage={}, dirty_scratch_bits={})",
                self.net.name, self.net.zero_garbage, self.net.dirty_scratch_bits
            ));
        }
        if !self.check.is_clean() {
            let first = self.check.drc.first().map(|v| format!("{v:?}"));
            let issue = self.check.issues.first().cloned();
            return Err(format!(
                "{}: {} {}",
                self.net.name,
                self.check.summary(),
                first.or(issue).unwrap_or_default()
            ));
        }
        match self.asta.violations.first() {
            Some(v) => Err(format!(
                "{}: A-STA {:?}: {}",
                self.net.name, v.kind, v.detail
            )),
            None => Ok(()),
        }
    }
}

fn wire_map(net: &R4lalNetlist, core: &Core) -> WireMap {
    let bases = wire_port_bases(net);
    let mut out = WireMap::new();
    for p in &core.placed.pieces {
        for end in [&p.from, &p.to] {
            let inst = &core.placed.insts[end.inst];
            let key = if inst.port_base.is_some() {
                let tag = if p.high { "h" } else { "l" };
                (None, format!("{}_{tag}", bases[p.wire]))
            } else {
                (Some(end.inst), end.port.clone())
            };
            out.insert(key, (p.wire, p.high));
        }
    }
    out
}

fn expected_pins(
    core: &Core,
    lib: &CellLibrary,
    top: &Top,
    wires: &WireMap,
    names: &[String],
) -> Result<Vec<ExpectedPin>, String> {
    let rail = |w: usize, high: bool| format!("{}_{}", names[w], if high { "h" } else { "l" });
    let mut out = Vec::new();
    for a in &top.attaches {
        let net = match (a.inst, wires.get(&(a.inst, a.port.clone()))) {
            (_, Some(&(w, high))) => rail(w, high),
            (None, None) => a.port.clone(),
            (Some(i), None) => {
                let phase = core.placed.insts[i].phase.ok_or("clock pin on a stub")?;
                let shift = if a.port == "phi_prev" { 3 } else { 0 };
                format!("p{}", (phase + shift) % 4)
            }
        };
        out.push(ExpectedPin {
            net,
            l: a.l,
            x: (a.rect.x0 + a.rect.x1) / 2,
            y: (a.rect.y0 + a.rect.y1) / 2,
        });
    }
    for inst in &core.placed.insts {
        for port in ["vss", "vdd"] {
            let pins = lib.cells[&inst.role].pins.get(port);
            for pin in pins.into_iter().flatten() {
                let (x, y) = top.origin(core, inst, &lib.tech);
                out.push(ExpectedPin {
                    net: port.to_string(),
                    l: pin.l,
                    x: x + lib.tech.at(pin.node.x.into()),
                    y: y + lib.tech.at(pin.node.y.into()),
                });
            }
        }
    }
    Ok(out)
}

fn spread(caps: &[f64; 4]) -> f64 {
    let hi = caps.iter().copied().fold(0.0, f64::max);
    let lo = caps.iter().copied().fold(f64::INFINITY, f64::min);
    (hi - lo) / hi
}

#[doc = "Compile Recant source to a checked GF180MCU macro."]
pub fn compile_rc(
    source: &Source<'_>,
    lib: &CellLibrary,
    setup: &SignoffSetup,
) -> Result<SiliconBuild, String> {
    let (_, net) = lower_rc_source_r4lal(source.name, source.text, source.width, source.zero)
        .map_err(|e| e.to_string())?;
    compile_netlist(net, lib, setup)
}

#[doc = "Compile an ONNX protobuf model directly into a checked GF180MCU macro."]
pub fn compile_onnx(
    name: &str,
    bytes: &[u8],
    opts: SiliconOptions,
    extra_zero: &[&str],
    lib: &CellLibrary,
    setup: &SignoffSetup,
) -> Result<(SiliconProgram, SiliconBuild), String> {
    let prog = recant_onnx::silicon::import(bytes, opts).map_err(|e| e.to_string())?;
    let mut zero: Vec<&str> = prog.zero_vars.iter().map(String::as_str).collect();
    for &z in extra_zero {
        if !zero.contains(&z) {
            zero.push(z);
        }
    }
    let source = Source {
        name,
        text: &prog.source,
        width: prog.width,
        zero: &zero,
    };
    let mut build = compile_rc(&source, lib, setup)?;
    let arith = prog.arithmetic_label();
    build.arithmetic = arith;
    build.input_range = (arith == "exact_bounded_input").then_some(prog.input_range);
    build.asta.arithmetic = Some(arith.to_string());
    Ok((prog, build))
}

struct Routed<'a> {
    lib: &'a CellLibrary,
    core: Core,
    wires: WireMap,
    names: Vec<String>,
    top: Top,
    mesh: Vec<Mesh>,
    clock: [ClockTreeRc; 4],
    nets: BTreeMap<usize, NetRc>,
}

fn implement<'a>(
    net: &R4lalNetlist,
    name: &str,
    lib: &'a CellLibrary,
    setup: &SignoffSetup,
) -> Result<Routed<'a>, String> {
    let core = build_core(net, lib)?;
    let wires = wire_map(net, &core);
    let names = wire_port_bases(net);
    let io = [
        &net.inputs,
        &net.scratch_inputs,
        &net.outputs,
        &net.scratch_outputs,
    ];
    let ports: BTreeSet<usize> = io.into_iter().flatten().copied().collect();
    let mut ballast = [MIN_BALLAST_F; 4];
    let mut passes = 0;
    loop {
        let top = assemble(name, &core, lib, &names, &ports, ballast)?;
        let mesh = meshes(&lib.tech, &top.wiring, &top.attaches);
        let (clock, nets) = reduce(&top.attaches, &mesh, &wires)?;
        let rough = setup.run(net, &network(&clock, &nets))?;
        let caps = rough.balance.nominal_cap_f;
        passes += 1;
        if spread(&caps) < BALANCE_GOAL || passes == BALANCE_PASSES {
            return Ok(Routed {
                lib,
                core,
                wires,
                names,
                top,
                mesh,
                clock,
                nets,
            });
        }
        let level = caps.iter().copied().fold(0.0, f64::max);
        let raised: [f64; 4] = std::array::from_fn(|p| ballast[p] + level - caps[p]);
        let low = raised.iter().copied().fold(f64::INFINITY, f64::min);
        ballast = raised.map(|b| b - low + MIN_BALLAST_F);
    }
}

impl Routed<'_> {
    fn check(&self, net: &R4lalNetlist, gds: &[u8], schematic: &str) -> Result<Checked, String> {
        let pins = expected_pins(&self.core, self.lib, &self.top, &self.wires, &self.names)?;
        let phase_of = |n: &str| -> Option<usize> {
            if let Some(p) = n.strip_prefix('p') {
                return p.parse().ok().filter(|p| *p < 4);
            }
            let base = n.strip_suffix("_h").or_else(|| n.strip_suffix("_l"))?;
            let w = self.names.iter().position(|b| b == base)?;
            Some(net.wires[w].phase.index())
        };
        let t = &self.lib.tech;
        let expected = Expected {
            schematic,
            pins: &pins,
            plates: &self.top.plates,
        };
        check_gds(t, gds, &self.top.name, &expected, phase_of)
    }

    fn couple(&mut self, anti_f: &BTreeMap<String, f64>) {
        let anti = |n: &str| anti_f.get(n).copied().unwrap_or(0.0);
        for (p, c) in self.clock.iter_mut().enumerate() {
            c.c_anti_f = anti(&format!("p{p}"));
        }
        for (w, rc) in &mut self.nets {
            let base = &self.names[*w];
            rc.c_anti_f = anti(&format!("{base}_h")).max(anti(&format!("{base}_l")));
        }
    }
}

#[doc = "Compile an already lowered R4LAL-2W netlist to a checked GF180MCU macro."]
pub fn compile_netlist(
    net: R4lalNetlist,
    lib: &CellLibrary,
    setup: &SignoffSetup,
) -> Result<SiliconBuild, String> {
    if net.terminal_stage() == 0 {
        return Err("the design has no gates to place".into());
    }
    let name = net.name.to_ascii_lowercase();
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(format!("design name {name:?} must be alphanumeric"));
    }
    let mut routed = implement(&net, &name, lib, setup)?;
    let schematic = lib.schematic(&net, &name);
    let checked = routed.check(&net, &routed.top.gds, &schematic)?;
    routed.couple(&checked.anti_f);
    let mut asta = setup.run(&net, &network(&routed.clock, &routed.nets))?;
    asta.arithmetic = Some("modular_wrap".to_string());
    let (core, top) = (&routed.core, &routed.top);
    let view = |clock| emit(&net, lib, core, &top.attaches, &routed.mesh, &name, clock);
    let (spice, sim_spice) = (view(ClockView::Mesh)?, view(ClockView::Star)?);
    let mut check = checked.report;
    let want = SpiceLib::parse(&schematic)?.flatten(&name)?;
    for text in [&spice, &sim_spice] {
        let extracted = SpiceLib::parse(text)?.flatten(&name)?;
        if let Err(e) = lvs::compare(&extracted, &want) {
            check.issues.push(format!("post-route SPICE: {e}"));
        }
    }
    let lvs_view = |view| reference(&lib.tech, &name, &want, &top.plates, view);
    let worst_rail_cap_f = routed
        .nets
        .values()
        .map(|rc| rc.c_wire_f)
        .fold(0.0_f64, f64::max);
    Ok(SiliconBuild {
        spice,
        sim_spice,
        lvs_reference: lvs_view(Plates::Isolated),
        lvs_reference_tied: lvs_view(Plates::Tied),
        check,
        clock: routed.clock,
        asta,
        width_um: top.width_um,
        height_um: top.height_um,
        worst_rail_cap_f,
        placed_cells: core.placed.insts.len(),
        arithmetic: "modular_wrap",
        input_range: None,
        gds: routed.top.gds,
        net,
    })
}

#[cfg(test)]
#[path = "compile_tests.rs"]
mod tests;
