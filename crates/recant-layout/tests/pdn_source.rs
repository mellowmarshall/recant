//! The power-grid values the rule file takes from ORFS, read back from the
//! ORFS checkout of the layout tools: the M2 followpin's width and offset
//! (`m2_followpin_*`, the router's keep-out over every rail).

use recant_layout::rules::Rules;
use recant_spice::asap7;

/// The PDN script the ASAP7 platform's `config.mk` sets as `PDN_TCL`.
const PDN: &str = "src/orfs/flow/platforms/asap7/openRoad/pdn/grid_strategy-M1-M2-M5-M6.tcl";

/// The value in µm of `-key {v}` on `line`.
fn arg(line: &str, key: &str) -> f64 {
    let tag = format!("-{key} {{");
    let at = line
        .find(&tag)
        .unwrap_or_else(|| panic!("no {tag} in {line}"))
        + tag.len();
    let end = line[at..].find('}').expect("closing brace") + at;
    line[at..end].parse().expect("a number")
}

#[test]
#[ignore = "needs the layout tools (scripts/layout/setup.sh)"]
fn m2_followpin_matches_orfs() {
    let path = asap7::tools_dir().join(PDN);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let line = text
        .lines()
        .find(|l| {
            l.contains("add_pdn_stripe") && l.contains("-layer {M2}") && l.contains("-followpins")
        })
        .expect("the M2 followpin stripe");
    let r = Rules::asap7();
    let (w, off) = (arg(line, "width") * 1e3, arg(line, "offset") * 1e3);
    eprintln!("{PDN}: M2 followpin width {w} nm, offset {off} nm");
    assert_eq!(
        (r.du(w), r.du(off)),
        (r.m2_followpin_w, r.m2_followpin_offset)
    );
}
