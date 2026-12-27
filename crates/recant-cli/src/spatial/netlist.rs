use super::{args::Args, package};
use crate::{
    exit::Exit,
    stages::{fail, say},
};
use recant_mir::spatial::{SpatialProgram, SpatialState};
use recant_netlist::spatial_cluster::{SpatialClusterError, compile};
use recant_syntax::render::string;

fn reject(error: SpatialClusterError) -> Exit {
    match error {
        SpatialClusterError::Name => fail(Exit::Usage, "invalid or reserved Verilog source stem"),
        SpatialClusterError::Limit => fail(
            Exit::Limit,
            format!(
                "spatial cluster expansion exceeds the {}-wire limit",
                recant_netlist::adiabatic::MAX_WIRES
            ),
        ),
        _ => fail(Exit::Compile, error),
    }
}

pub(super) fn emit(program: &SpatialProgram, args: &Args) -> Result<(), Exit> {
    let name = package::stem(args)?;
    let cluster = compile(name, program).map_err(reject)?;
    let initial = SpatialState::zeroed(&program.topology).map_err(|e| fail(Exit::Compile, e))?;
    let rtl = cluster.verilog().map_err(reject)?;
    cluster.lint_verilog(&rtl).map_err(reject)?;
    let deck = cluster.spice().map_err(reject)?;
    cluster.lint_spice(&deck).map_err(reject)?;
    let bench = cluster.testbench(&initial).map_err(reject)?;
    let report = cluster.report().map_err(reject)?;
    let files = package::write(
        args,
        &[
            (format!("{name}.v"), &rtl),
            (format!("{name}_tb.v"), &bench),
            (format!("{name}.sp"), &deck),
        ],
    )?;
    let module = cluster.module_name();
    let gates = report.total().gates;
    let bridges = program.topology.channels.len();
    if args.json {
        say(&format!(
            "{{\"schema\":\"recant.cli.spatial.netlist.v1\",\"module\":{},\"lint\":{{\"verilog\":true,\"spice\":true}},\"gates\":{gates},\"bridges\":{bridges},{files},\"report\":{}}}\n",
            string(&module),
            report.json().trim_end()
        ))
    } else {
        say(&format!(
            "2LAL {module}  {gates} gates  {bridges} bridges  {} forward cycles\nVerilog and SPICE lint passed\n{files}\n",
            cluster.forward_cycles()
        ))
    }
}
