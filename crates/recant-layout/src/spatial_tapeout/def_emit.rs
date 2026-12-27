use super::{Point, Tapeout};
use std::fmt::Write;

fn point((x, y): Point) -> String {
    format!("( {x} {y} )")
}

impl Tapeout {
    #[doc = "DEF 5.8 floorplan. T0 and T1 prefixes distinguish the two projected routing planes."]
    pub fn def(&self) -> String {
        let units = (1.0 / self.grid.rules.dbu.um()).round() as i32;
        let mut out = format!(
            "VERSION 5.8 ;\nDIVIDERCHAR \"/\" ;\nBUSBITCHARS \"[]\" ;\nDESIGN {} ;\nUNITS DISTANCE MICRONS {units} ;\nDIEAREA ( 0 0 ) {} ;\nCOMPONENTS {} ;\n",
            self.id,
            point(self.grid.size),
            self.cells.len()
        );
        for c in &self.cells {
            let name = &c.layout.name;
            writeln!(out, "- {name} {name} + FIXED {} N ;", point(c.origin)).unwrap();
        }
        let clocks = self.clocks().count();
        writeln!(out, "END COMPONENTS\nPINS {clocks} ;").unwrap();
        for (_, clk) in self.clocks() {
            let name = &clk.name;
            let layer = clk.root_mask.def();
            writeln!(out,"- {name} + NET {name} + SPECIAL + DIRECTION INPUT + USE CLOCK + LAYER {layer} ( 0 0 ) ( 2 2 ) + FIXED {} N ;",point(clk.root)).unwrap();
        }
        writeln!(out, "END PINS\nBLOCKAGES {} ;", self.keepouts().count()).unwrap();
        for (mask, (lo, hi)) in self.keepouts() {
            writeln!(
                out,
                "- LAYER {} RECT {} {} ;",
                mask.def(),
                point(lo),
                point(hi)
            )
            .unwrap();
        }
        writeln!(out, "END BLOCKAGES\nSPECIALNETS {clocks} ;").unwrap();
        for (instance, clk) in self.clocks() {
            writeln!(
                out,
                "- {} ( PIN {} ) ( {instance} {} ) + USE CLOCK",
                clk.name, clk.name, clk.pin
            )
            .unwrap();
            for (mask, (lo, hi)) in &clk.metal {
                writeln!(out, "  + RECT {} {} {}", mask.def(), point(*lo), point(*hi)).unwrap();
            }
            out.push_str(" ;\n");
        }
        writeln!(out, "END SPECIALNETS\nNETS {} ;", self.nets.len()).unwrap();
        for n in &self.nets {
            writeln!(
                out,
                "- {} ( {} TX_{} ) ( {} RX_{} )",
                n.name, n.source, n.name, n.target, n.name
            )
            .unwrap();
            let mut prefix = "+ ROUTED";
            for path in &n.route.traces {
                write!(out, "  {prefix} {}", path.mask.def()).unwrap();
                for &p in &path.points {
                    write!(out, " {}", point(p)).unwrap();
                }
                out.push('\n');
                prefix = "NEW";
            }
            for &(mask, ((x, y), (u, v))) in &n.route.cuts {
                let (layer, via) = match mask.name {
                    "V5" => (format!("T{}_M5", mask.layer.1), mask.def()),
                    "TSV" if mask.layer.1 == 0 => ("T0_RDL".into(), "HYBRID".into()),
                    _ => continue,
                };
                let center = (x.midpoint(u), y.midpoint(v));
                writeln!(out, "  {prefix} {layer} {} {via}", point(center)).unwrap();
                prefix = "NEW";
            }
            out.push_str(" ;\n");
        }
        out.push_str("END NETS\nEND DESIGN\n");
        out
    }
}
