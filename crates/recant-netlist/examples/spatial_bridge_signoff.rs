#![doc = "Write a bridge comparison, with matched RTL, testbench and SPICE files for each row."]

use recant_netlist::spatial_bridge::{
    BridgeDomain::*, BridgeLinkKind::*, BridgePhysical, BridgeReport, BridgeSpec, bridges_json,
    bridges_markdown, emit_bridge_spice, emit_bridge_testbench, emit_bridge_verilog,
};
use std::fs;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        return Err("expected an output directory".into());
    };
    let dir = PathBuf::from(path);
    fs::create_dir_all(&dir)?;
    let mut reports = Vec::new();
    for (kind, link, src_domain, dst_domain) in [
        ("wire", SyncWire, Lal2, Lal2),
        ("bond", HybridBond, Lal2, S2Lal),
        ("serial", SerDes, S2Lal, Rtwo),
        ("wdm", OpticalWdm, Rtwo, Lal2),
        ("transmit", OpticalWdm, Lal2, Optical),
        ("receive", OpticalWdm, Optical, S2Lal),
        ("passive", OpticalWdm, Optical, Optical),
    ] {
        for capacity in [1, 2, 3, 4, 8] {
            let spec = BridgeSpec {
                name: format!("{kind}_n{capacity}"),
                word_bits: 16,
                capacity,
                link,
                src_domain,
                dst_domain,
                allow_commit_horizon: capacity == 4,
            };
            let cfg = BridgePhysical::new(link);
            let label = format!("{kind} | N={capacity}");
            reports.push(BridgeReport::new(&label, &spec, cfg)?);
            let stem = dir.join(&spec.name);
            fs::write(stem.with_extension("v"), emit_bridge_verilog(&spec)?)?;
            fs::write(
                dir.join(format!("{}_tb.v", spec.name)),
                emit_bridge_testbench(&spec)?,
            )?;
            fs::write(stem.with_extension("sp"), emit_bridge_spice(&spec, cfg)?)?;
        }
    }
    fs::write(dir.join("bridges.json"), bridges_json(&reports))?;
    fs::write(dir.join("bridges.md"), bridges_markdown(&reports))?;
    Ok(())
}
