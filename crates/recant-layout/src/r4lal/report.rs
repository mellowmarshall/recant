#![doc = "JSON and one-line text reports for a compiled macro."]

use std::path::Path;

use recant_netlist::asta_report::{asta_to_json, asta_to_markdown};

use crate::r4lal::compile::SiliconBuild;

#[doc = "Physical report schema identifier."]
pub const REPORT_SCHEMA: &str = "recant.silicon_report.v1";

impl SiliconBuild {
    #[doc = "Machine-readable physical report."]
    pub fn to_json(&self) -> String {
        let c = &self.check;
        let clocks: Vec<String> = self
            .clock
            .iter()
            .enumerate()
            .map(|(p, k)| {
                format!(
                    "    {{\"phase\": {p}, \"r_tree_ohm\": {:.6}, \"c_tree_f\": {:.6e}, \"c_ballast_f\": {:.6e}, \"elmore_s\": {:.6e}, \"c_anti_f\": {:.6e}}}",
                    k.r_tree_ohm, k.c_tree_f, k.c_ballast_f, k.elmore_s, k.c_anti_f
                )
            })
            .collect();
        let input_range_field = match self.input_range {
            Some((lo, hi)) => format!("  \"input_range\": [{lo}, {hi}],\n"),
            None => String::new(),
        };
        format!(
            "{{\n  \"schema_version\": \"{REPORT_SCHEMA}\",\n  \"name\": \"{}\",\n  \"arithmetic\": \"{}\",\n{input_range_field}  \"width_um\": {:.3},\n  \"height_um\": {:.3},\n  \"useful_logic_ops\": {},\n  \"logic_cells\": {},\n  \"placed_cells\": {},\n  \"stages\": {},\n  \"transistors\": {},\n  \"worst_rail_cap_f\": {:.6e},\n  \"mim_caps\": {},\n  \"zero_garbage\": {},\n  \"drc_violations\": {},\n  \"extraction_issues\": {},\n  \"nets\": {},\n  \"pins\": {},\n  \"opens\": {},\n  \"shorts\": {},\n  \"lvs_match\": {},\n  \"asta_passed\": {},\n  \"clock\": [\n{}\n  ]\n}}\n",
            self.net.name,
            self.arithmetic,
            self.width_um,
            self.height_um,
            self.net.metrics.useful_logic_ops,
            self.net.metrics.cell_count,
            self.placed_cells,
            self.net.terminal_stage(),
            c.transistors,
            self.worst_rail_cap_f,
            c.mim_caps,
            self.net.zero_garbage && self.net.dirty_scratch_bits == 0,
            c.drc.len(),
            c.issues.len(),
            c.nets,
            c.pins,
            c.opens,
            c.shorts,
            c.lvs_error.is_none(),
            self.asta.passed,
            clocks.join(",\n")
        )
    }

    #[doc = "Write `<name>.gds`, `.spice`, `.sim.spice`, `.lvs.spice`, `.lvs-tied.spice`, `.report.json`, `.asta.json`, and `.asta.md` into `dir`."]
    pub fn write_to(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = &self.net.name;
        for (ext, bytes) in [
            ("gds", self.gds.as_slice()),
            ("spice", self.spice.as_bytes()),
            ("sim.spice", self.sim_spice.as_bytes()),
            ("lvs.spice", self.lvs_reference.as_bytes()),
            ("lvs-tied.spice", self.lvs_reference_tied.as_bytes()),
            ("report.json", self.to_json().as_bytes()),
            ("asta.json", asta_to_json(&self.asta).as_bytes()),
            ("asta.md", asta_to_markdown(&self.asta).as_bytes()),
        ] {
            let path = dir.join(format!("{name}.{ext}"));
            std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }

    #[doc = "One-line text summary."]
    pub fn summary(&self) -> String {
        let k = &self.clock;
        let span = |f: fn(&crate::r4lal::signoff::ClockTreeRc) -> f64, scale: f64| {
            let v = k.iter().map(|c| f(c) * scale);
            let (lo, hi) = v.fold((f64::INFINITY, 0.0_f64), |a, x| (a.0.min(x), a.1.max(x)));
            format!("{lo:.2}..{hi:.2}")
        };
        format!(
            "{}: {:.1}x{:.1} um cells={} stages={} {} asta={} R_tree={} ohm C_tree={} fF ballast={} fF",
            self.net.name,
            self.width_um,
            self.height_um,
            self.net.metrics.cell_count,
            self.net.terminal_stage(),
            self.check.summary(),
            if self.asta.passed { "pass" } else { "FAIL" },
            span(|c| c.r_tree_ohm, 1.0),
            span(|c| c.c_tree_f, 1e15),
            span(|c| c.c_ballast_f, 1e15)
        )
    }
}
