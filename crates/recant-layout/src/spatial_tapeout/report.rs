use super::{GdsStats, NetTotals, Result, Tapeout, digest::sha256, require};
use crate::island_floorplan_report::{cell, quote};
use crate::spatial_links::{PROVENANCE, SpatialLinkType};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

fn summary(die: &Tapeout, gds: &GdsStats, spef: &[NetTotals], md: &mut String) -> Result<String> {
    let name = cell(&die.name);
    writeln!(md, "## {name}\n").unwrap();
    writeln!(md,"{} GDSII records on {} layer/datatype pairs, {} cells, {} SREFs, {} clock pins and special nets, {} blockages.\n",
        gds.records,gds.layers.len(),gds.cells.len(),gds.instances.len(),die.clocks().count(),die.keepouts().count()).unwrap();
    md.push_str("| Fabric | Layers | GDS records | DEF nets | SPEF nets | Resistors | Capacitors | Series Ω | Shunt fF |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|\n");
    let mut groups = Vec::new();
    for kind in SpatialLinkType::ALL {
        let mut layers = BTreeSet::new();
        let (mut records, mut nets, mut resistors, mut capacitors) = (0, 0, 0, 0);
        let (mut r, mut c) = (0., 0.);
        for (net, parsed) in die.nets.iter().zip(spef).filter(|(n, _)| n.kind == kind) {
            layers.extend(gds.net_layers[&net.name].iter().copied());
            records += gds.net_records[&net.name];
            nets += 1;
            resistors += parsed.resistors;
            capacitors += parsed.capacitors;
            r += parsed.r_ohm;
            c += parsed.c_ff;
        }
        require(r.is_finite() && c.is_finite(), "fabric total overflow")?;
        let layers = layers.len();
        writeln!(
            md,
            "| {} | {layers} | {records} | {nets} | {nets} | {resistors} | {capacitors} | {r:.2} | {c:.2} |",
            kind.label()
        )
        .unwrap();
        groups.push(format!(r#"{{"fabric":"{}","layers":{layers},"gds_records":{records},"nets":{nets},"resistors":{resistors},"capacitors":{capacitors},"r_ohm":{r},"c_ff":{c}}}"#,kind.as_str()));
    }
    md.push('\n');
    let layers = gds
        .layers
        .iter()
        .map(|(l, count)| format!(r#""{}/{}":{count}"#, l.0, l.1))
        .collect::<Vec<_>>()
        .join(",");
    Ok(format!(
        r#""gds_records":{},"layer_elements":{{{layers}}},"components":{},"clock_nets":{},"nets":{},"fabrics":[{}]"#,
        gds.records,
        gds.instances.len(),
        die.clocks().count(),
        die.nets.len(),
        groups.join(",")
    ))
}

#[doc = "Validate all artifacts before returning a deterministic filename-to-bytes package."]
pub fn package(dies: &[Tapeout]) -> Result<BTreeMap<String, Vec<u8>>> {
    require(!dies.is_empty(), "empty tapeout package")?;
    let mut files = BTreeMap::new();
    let mut entries = Vec::new();
    let mut md = format!(
        "# {PROVENANCE} · Edition 2028 spatial tapeout\n\nFabric counts cover the link geometry, labels and local keepouts. Die totals include cell definitions, clock trees and hierarchy. R and C sum one extracted channel per link.\n\n"
    );
    md.push_str("The GDS datatype gives the tier. The DEF layer names use T0 and T1 prefixes. The die outline covers both tiers.\n\n| Mask | GDS layer |\n|---|---:|\n");
    for mask in [
        "DIE", "ISLAND", "KEEP", "M4", "V4", "M5", "V5", "M6", "PIN", "RDL", "TSV", "CU", "SERDES",
        "WDM", "RING",
    ] {
        writeln!(md, "| {mask} | {} |", dies[0].grid.mask(mask, 0).layer.0).unwrap();
    }
    md.push_str("\nThe DEF uses V5 vias on each tier and HYBRID vias between the two RDL layers. The optical drawing uses the routed bend radii, 0.5 µm guides and a 0.2 µm coupling gap. The ring radius is one third of the endpoint keepout radius.\n\n");
    for die in dies {
        let gds = die.gds();
        let def = die.def();
        let spef = die.spef();
        let stats = die.verify_gds(&gds)?;
        die.verify_def(&def)?;
        let parsed = die.verify_spef(&spef)?;
        let info = summary(die, &stats, &parsed, &mut md)?;
        let mut hashes = Vec::new();
        for (ext, data) in [
            ("gds", gds),
            ("def", def.into_bytes()),
            ("spef", spef.into_bytes()),
        ] {
            let path = format!("{}.{ext}", die.id);
            hashes.push(format!(r#"{}:"{}""#, quote(&path), sha256(&data)));
            require(
                files.insert(path, data).is_none(),
                "duplicate tapeout filename",
            )?;
        }
        entries.push(format!(
            r#"{{"name":{},"sha256":{{{}}},{info}}}"#,
            quote(&die.name),
            hashes.join(",")
        ));
    }
    let manifest = format!(
        r#"{{"schema":"recant.layout.spatial_tapeout.v1","edition":"2028","provenance":"{PROVENANCE}","dies":[{}]}}"#,
        entries.join(",")
    );
    files.insert(
        "spatial_tapeout_manifest.json".to_owned(),
        manifest.into_bytes(),
    );
    files.insert("spatial_tapeout.md".to_owned(), md.into_bytes());
    Ok(files)
}
