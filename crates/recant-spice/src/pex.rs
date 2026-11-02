//! One cell from an ASAP7 extracted (PEX) netlist, converted for ngspice OSDI.
//!
//! The ASAP7 PEX netlists (Calibre xACT 3D, `asap7sc7p5t_28`) put each cell's
//! parasitic networks in `PM_<cell>%<net>` subcircuits. The conversion keeps
//! the cell and those subcircuits, joins continuation lines, removes the
//! `$X=...` coordinate annotations, turns `M` devices into OSDI `N` instances
//! without `W=` (BSIM-CMG sizes by `nfin`), and replaces `%` in names by `_`.

/// The converted subcircuits of `cell`, or `None` if the cell is missing.
pub fn extract(netlist: &str, cell: &str) -> Option<String> {
    let main = subckt(netlist, cell)?;
    let prefix = format!("PM_{cell}%");
    let mut parts = Vec::new();
    let mut from = 0;
    while let Some(i) = netlist[from..].find(&format!(".subckt {prefix}")) {
        let start = from + i;
        let name_end = netlist[start + ".subckt ".len()..]
            .find(char::is_whitespace)
            .map(|n| start + ".subckt ".len() + n)?;
        let name = &netlist[start + ".subckt ".len()..name_end];
        parts.push(subckt(netlist, name)?);
        from = name_end;
    }
    parts.push(main);
    Some(
        parts
            .iter()
            .map(|p| convert(p))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n",
    )
}

/// The text of `.subckt NAME ...` through its `.ends`.
fn subckt<'a>(netlist: &'a str, name: &str) -> Option<&'a str> {
    let head = format!(".subckt {name} ");
    let start = netlist.find(&head)?;
    let end = netlist[start..]
        .find(".ends")
        .map(|i| start + i + ".ends".len())?;
    Some(&netlist[start..end])
}

fn convert(sub: &str) -> String {
    sub.replace("\n+", " ")
        .lines()
        .map(|line| {
            let words: Vec<&str> = line
                .split_whitespace()
                .filter(|w| !w.starts_with('$') && !w.to_ascii_uppercase().starts_with("W="))
                .collect();
            let mut s = words.join(" ");
            if s.starts_with('M') {
                s.replace_range(0..1, "N");
            }
            s.replace('%', "_")
        })
        .collect::<Vec<_>>()
        .join("\n")
}
