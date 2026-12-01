//! OpenROAD scripts: place and route on the ORFS ASAP7 platform, the
//! post-route timing reports and SDF, and the activity-annotated power
//! report. The physical steps follow the ORFS flow order (floorplan,
//! tracks, pins, taps, PDN, global placement, resizing, detailed
//! placement, CTS, hold and setup repair, global and detailed routing,
//! fillers, RC extraction with OpenRCX).

use crate::core::Core;
use crate::design::{self, Gating};
use crate::provenance::PowerInputs;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// File names inside the P&R directory.
pub mod files {
    /// The routed database.
    pub const ODB: &str = "final.odb";
    /// The post-route netlist, without tap, filler and decap cells.
    pub const NETLIST: &str = "final.v";
    /// Extracted parasitics (OpenRCX).
    pub const SPEF: &str = "final.spef";
    /// Constraints as written after CTS (propagated clock).
    pub const SDC: &str = "final.sdc";
    /// Post-route delays, `(min:typ:max)`.
    pub const SDF: &str = "final.sdf";
    /// Worst setup and hold slack and total negative slack.
    pub const SLACK: &str = "slack.rpt";
    /// The worst setup path.
    pub const SETUP_PATH: &str = "setup_path.rpt";
    /// The worst hold path.
    pub const HOLD_PATH: &str = "hold_path.rpt";
    /// Design area and utilization.
    pub const AREA: &str = "area.rpt";
    /// Cell usage by type.
    pub const CELLS: &str = "cells.rpt";
    /// Clock skew.
    pub const SKEW: &str = "skew.rpt";
    /// Detailed-route DRC violations, by marker.
    pub const DRC: &str = "route_drc.rpt";
    /// The P&R log (it has the detailed-route violation count).
    pub const LOG: &str = "pnr.log";
    /// The clock's insertion delay (CV32E40P only).
    pub const LATENCY: &str = "clock_latency.rpt";
}

fn read_libs(s: &mut String, libs: &[&Path]) {
    for l in libs {
        let _ = writeln!(s, "read_liberty {}", l.display());
    }
}

/// Report `cmd` into `file` (OpenSTA's redirect works for every command).
fn report(s: &mut String, file: &str, cmd: &str) {
    let _ = writeln!(
        s,
        "sta::redirect_file_begin {file}\n{cmd}\nsta::redirect_file_end"
    );
}

/// The timing reports, common to the P&R run.
fn timing_reports(s: &mut String) {
    report(
        s,
        files::SLACK,
        "report_worst_slack -max -digits 3\nreport_worst_slack -min -digits 3\nreport_tns -digits 3",
    );
    report(
        s,
        files::SETUP_PATH,
        "report_checks -path_delay max -format full_clock_expanded -digits 3",
    );
    report(
        s,
        files::HOLD_PATH,
        "report_checks -path_delay min -format full_clock_expanded -digits 3",
    );
    report(s, files::SKEW, "report_clock_skew -digits 3");
}

/// Give every tied pin its own tie cell (ORFS's `repair_tie_fanout`):
/// CV32E40P ties the set input of each of its ~2 400 asynchronous-reset
/// flops (`DFFASRHQNx1`) high, and synthesis's one tie cell per constant
/// (`hilomap -singleton`) leaves a net of ~2 500 pins that detailed
/// routing cannot finish. PicoRV32's flow does not run it, so Baseline
/// A's layout does not change.
fn tie_fanout(s: &mut String) {
    for (cell, port) in [(design::TIE_HI, "H"), (design::TIE_LO, "L")] {
        let _ = writeln!(
            s,
            "repair_tie_fanout -separation 0 \
             [get_name [get_property [lindex [get_lib_cells {cell}] 0] library]]/{cell}/{port}"
        );
    }
}

/// Rename every instance whose name has a `.` (`.` becomes `__`; an
/// existing name is an error): CV32E40P's flattened hierarchy leaves its
/// clock gate `core_i.sleep_unit_i.core_clock_gate_i.icg` and the clock
/// buffers CTS names after the net `core_i.clk`, 45 in all, and Icarus's
/// SDF annotation finds no instance of such a name (as `a\.b` or any
/// other spelling) and aborts. Instances only: the SDF names no net.
const RENAME_DOTTED: &str = "foreach inst [[ord::get_db_block] getInsts] {
  set name [$inst getName]
  if {[string first . $name] < 0} continue
  set new [string map {. __} $name]
  if {[[ord::get_db_block] findInst $new] != \"NULL\"} { error \"rename $name: $new exists\" }
  $inst rename $new
}
";

/// The place-and-route script for the netlist of `core` (its top module
/// and floorplan, [`Core::floorplan`]); run it in the P&R directory. Clock-tree synthesis builds the tree through
/// the clock gates of the gated design (each gated clock gets its own
/// subtree).
pub fn script(
    gating: Gating,
    core: Core,
    platform: &Path,
    libs: &[&Path],
    netlist: &Path,
) -> String {
    let p = platform.display();
    let top = core.top();
    let (utilization, density) = core.floorplan();
    let period = design::PERIOD_PS;
    let io = design::IO_DELAY * f64::from(period);
    let fill = design::FILL_CELLS.join(" ");
    let mut s = String::new();
    let _ = writeln!(s, "read_lef {p}/lef/asap7_tech_1x_201209.lef");
    let _ = writeln!(s, "read_lef {p}/lef/asap7sc7p5t_28_R_1x_220121a.lef");
    read_libs(&mut s, libs);
    let _ = writeln!(s, "source {p}/liberty_suppressions.tcl");
    let _ = writeln!(s, "read_verilog {}\nlink_design {top}", netlist.display(),);
    let clk = crate::netlist::CLOCK_PORT;
    let _ = writeln!(
        s,
        "create_clock -name clk -period {period} [get_ports {clk}]"
    );
    let inputs = format!("[delete_from_list [all_inputs] [get_ports {clk}]]");
    if core == Core::Cv32e40p {
        // the SRAMs' clock launches the inputs and captures the outputs
        // (design::CV32E40P_SRAM_CLOCK_LATENCY_PS)
        let _ = writeln!(
            s,
            "create_clock -name sram_clk -period {period}\n\
             set_clock_latency -source {} [get_clocks sram_clk]\n\
             set_input_delay {io} -clock sram_clk {inputs}\n\
             set_output_delay {io} -clock sram_clk [all_outputs]",
            design::CV32E40P_SRAM_CLOCK_LATENCY_PS
        );
    } else {
        let _ = writeln!(s, "set_input_delay {io} -clock clk {inputs}");
        let _ = writeln!(s, "set_output_delay {io} -clock clk [all_outputs]");
    }
    let _ = writeln!(s, "set_dont_use {{{}}}", gating.dont_use().join(" "));
    let _ = writeln!(s, "source {p}/setRC.tcl");
    let _ = writeln!(
        s,
        "initialize_floorplan -utilization {} -aspect_ratio 1 -core_space 2 -site asap7sc7p5t",
        utilization
    );
    let _ = writeln!(s, "source {p}/openRoad/make_tracks.tcl");
    s.push_str("remove_buffers\nplace_pins -hor_layers M4 -ver_layers M5\n");
    let _ = writeln!(
        s,
        "tapcell -distance 25 -tapcell_master {0} -endcap_master {0}",
        design::TAP_CELL
    );
    let _ = writeln!(
        s,
        "source {p}/openRoad/pdn/grid_strategy-M1-M2-M5-M6.tcl\npdngen"
    );
    s.push_str("set_routing_layers -signal M2-M7 -clock M4-M7\n");
    s.push_str("set_global_routing_layer_adjustment M2-M7 0.25\n");
    if core == Core::Cv32e40p {
        // ORFS's ASAP7 cell padding (CELL_PAD 2): abutting cells leave
        // CV32E40P's M1/M2 pin access unroutable even at low utilization
        let _ = writeln!(
            s,
            "set_placement_padding -global -left {0} -right {0}",
            design::CV32E40P_CELL_PAD
        );
    }
    let _ = writeln!(
        s,
        "global_placement -density {} -timing_driven -routability_driven",
        density
    );
    s.push_str("estimate_parasitics -placement\nrepair_design\n");
    if core == Core::Cv32e40p {
        tie_fanout(&mut s);
    }
    // CV32E40P repairs to a margin: a repair that stops at zero slack
    // leaves the routed design a few ps either side of it
    let repair = match core {
        Core::PicoRV32 => "repair_timing -setup -hold".to_string(),
        Core::Cv32e40p => format!(
            "repair_timing -setup -hold -setup_margin {}",
            design::CV32E40P_SETUP_MARGIN_PS
        ),
    };
    // CV32E40P also repairs slew and load on the global routes (ORFS's
    // global route step): the long nets of its sparse floorplan leave
    // drivers too weak for their routed wire otherwise
    let grt_design = match core {
        Core::PicoRV32 => "",
        Core::Cv32e40p => "repair_design\n",
    };
    let _ = write!(
        s,
        "detailed_placement\n\
         clock_tree_synthesis -sink_clustering_enable -repair_clock_nets\n\
         set_propagated_clock [all_clocks]\nestimate_parasitics -placement\n\
         {repair}\ndetailed_placement\ncheck_placement -verbose\n\
         global_route -congestion_iterations 30\nestimate_parasitics -global_routing\n\
         {grt_design}{repair}\n",
    );
    if core == Core::Cv32e40p {
        // the repair's new and resized cells overlap their neighbours until
        // legalized (PicoRV32 keeps the script it was measured with)
        s.push_str("detailed_placement\ncheck_placement -verbose\n");
    }
    s.push_str("global_route -congestion_iterations 30\n");
    let _ = writeln!(s, "detailed_route -output_drc {} -verbose 1", files::DRC);
    let _ = writeln!(s, "filler_placement {{{fill}}}");
    if core == Core::Cv32e40p {
        s.push_str(RENAME_DOTTED);
    }
    s.push_str("define_process_corner -ext_model_index 0 X\n");
    let _ = writeln!(
        s,
        "extract_parasitics -ext_model_file {p}/rcx_patterns.rules"
    );
    let _ = writeln!(s, "write_spef {0}\nread_spef {0}", files::SPEF);
    let _ = writeln!(s, "write_db {}", files::ODB);
    let _ = writeln!(
        s,
        "write_verilog -remove_cells {{{} {fill}}} {}",
        design::TAP_CELL,
        files::NETLIST
    );
    let _ = writeln!(s, "write_sdc {}", files::SDC);
    let _ = writeln!(
        s,
        "write_sdf -include_typ -no_timestamp -no_version {}",
        files::SDF
    );
    timing_reports(&mut s);
    if core == Core::Cv32e40p {
        report(
            &mut s,
            files::LATENCY,
            "report_clock_latency -clocks clk -digits 3",
        );
    }
    report(&mut s, files::AREA, "report_design_area");
    report(&mut s, files::CELLS, "report_cell_usage -verbose");
    s
}

/// The power script: the routed design with its extracted parasitics and
/// the activity of `vcd` (instance `tb/dut`), at the libraries' corner;
/// it reads the files of `inputs` (the netlist and SDF only through the
/// VCD).
pub fn power_script(inputs: &PowerInputs, vcd: &Path, out: &Path) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "read_db {}", inputs.odb.display());
    let libs: Vec<&Path> = inputs.libs.iter().map(PathBuf::as_path).collect();
    read_libs(&mut s, &libs);
    let _ = writeln!(s, "read_sdc {}", inputs.sdc.display());
    s.push_str("set_propagated_clock [all_clocks]\n");
    let _ = writeln!(s, "read_spef {}", inputs.spef.display());
    let _ = writeln!(s, "read_vcd -scope tb/dut {}", vcd.display());
    report(
        &mut s,
        &out.join("activity.rpt").display().to_string(),
        "report_activity_annotation",
    );
    report(
        &mut s,
        &out.join(crate::activity::POWER).display().to_string(),
        "report_power -digits 6",
    );
    s
}
