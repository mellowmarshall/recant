//! Adapt OpenSTA's SDF for Icarus Verilog.
//!
//! OpenSTA's `write_sdf -include_typ` writes `(min:typ:max)` triples (Icarus
//! uses the typical value; without `-include_typ` the typical field is
//! empty and Icarus drops the delay). Icarus's SDF reader rejects
//! state-dependent `(COND ...)` delays, so each one is replaced by its
//! `IOPATH` when the cell has no path between the same two pins yet, and
//! dropped otherwise. OpenSTA writes the unconditional path of an arc
//! first when it has one (MAJ, AO cells); for cells whose arcs are all
//! conditional (XOR2, XNOR2) the first condition's delays stand for the
//! arc. `(TIMINGCHECK ...)` lists are removed: Icarus does not check timing.

use std::collections::HashSet;

/// The adapted SDF's file name in the gate-level simulation directory.
pub const ICARUS: &str = "final_icarus.sdf";
/// The file that records the adaptation's [`Edits`], next to [`ICARUS`].
pub const EDITS: &str = "final_icarus.sdf.edits";

/// What [`for_icarus`] changed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Edits {
    /// `COND` paths replaced by their `IOPATH`.
    pub unwrapped: usize,
    /// `COND` paths dropped (the cell has a path between the pins already).
    pub dropped: usize,
    /// `TIMINGCHECK` lists removed.
    pub timing_checks: usize,
}

/// The end (one past the closing parenthesis) of the list opening at `i`.
fn list_end(b: &[u8], mut i: usize) -> usize {
    let mut depth = 0;
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// The `IOPATH` key of a path list's text: its first three items, `IOPATH`,
/// the input port and the output port, where a port may itself be a list
/// (`(posedge CLK)`).
fn path_key(path: &str) -> String {
    let b = path.as_bytes();
    let mut items: Vec<&str> = Vec::new();
    let mut i = 1; // past the list's own '('
    while items.len() < 3 && i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let end = if b[i] == b'(' {
            list_end(b, i)
        } else {
            path[i..]
                .find(|c: char| c.is_ascii_whitespace() || c == '(' || c == ')')
                .map_or(b.len(), |k| i + k)
        };
        items.push(&path[i..end]);
        i = end.max(i + 1);
    }
    items.join(" ")
}

/// The SDF text Icarus can read, and what changed.
pub fn for_icarus(sdf: &str) -> (String, Edits) {
    let b = sdf.as_bytes();
    let mut out = String::with_capacity(sdf.len());
    let mut edits = Edits::default();
    let mut seen: HashSet<String> = HashSet::new();
    let (mut i, mut kept_from) = (0, 0);
    while i < b.len() {
        if b[i] != b'(' {
            i += 1;
            continue;
        }
        let rest = &sdf[i + 1..];
        if rest.starts_with("CELL") && !rest.starts_with("CELLTYPE") {
            seen.clear();
            i += 1;
        } else if rest.starts_with("IOPATH") {
            seen.insert(path_key(&sdf[i..]));
            i = list_end(b, i);
        } else if rest.starts_with("COND") || rest.starts_with("TIMINGCHECK") {
            let end = list_end(b, i);
            out.push_str(sdf[kept_from..i].trim_end_matches([' ', '\t', '\n', '\r']));
            if rest.starts_with("TIMINGCHECK") {
                edits.timing_checks += 1;
            } else {
                let at = sdf[i..end].find("(IOPATH").map(|k| i + k).unwrap_or(end);
                let path = &sdf[at..list_end(b, at).min(end)];
                if !path.is_empty() && seen.insert(path_key(path)) {
                    out.push_str("\n    ");
                    out.push_str(path);
                    edits.unwrapped += 1;
                } else {
                    edits.dropped += 1;
                }
            }
            i = end;
            kept_from = end;
        } else {
            i += 1;
        }
    }
    out.push_str(&sdf[kept_from..]);
    (out, edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two cells of the post-route SDF of this flow (OpenSTA `write_sdf
    /// -include_typ`), recorded: MAJx2 has unconditional paths, XNOR2x2
    /// has only conditional ones.
    const CELLS: &str = r#" (CELL
  (CELLTYPE "MAJx2_ASAP7_75t_R")
  (INSTANCE _11497_)
  (DELAY
   (ABSOLUTE
    (IOPATH A Y (27.196:28.485:29.774) (29.375:30.538:31.700))
    (COND (~B & C)
     (IOPATH A Y (27.488:28.768:30.049) (29.375:30.538:31.700)))
    (IOPATH B Y (40.208:42.472:44.735) (43.430:45.526:47.623))
   )
  )
 )
 (CELL
  (CELLTYPE "XNOR2x2_ASAP7_75t_R")
  (INSTANCE _11541_)
  (DELAY
   (ABSOLUTE
    (COND ~B
     (IOPATH A Y (29.794:30.442:31.089) (34.876:36.062:37.248)))
    (COND B
     (IOPATH A Y (22.467:23.455:24.444) (27.539:28.204:28.868)))
    (COND ~A
     (IOPATH B Y (27.626:28.165:28.703) (33.351:33.971:34.591)))
    (COND A
     (IOPATH B Y (21.495:22.204:22.914) (25.138:25.643:26.148)))
   )
  )
 )
"#;

    #[test]
    fn every_arc_keeps_one_unconditional_path() {
        let (out, e) = for_icarus(CELLS);
        assert_eq!(
            e,
            Edits {
                unwrapped: 2,
                dropped: 3,
                timing_checks: 0
            }
        );
        assert!(!out.contains("COND"));
        assert_eq!(out.matches("IOPATH").count(), 4);
        assert_eq!(out.matches('(').count(), out.matches(')').count());
        assert!(out.contains("(IOPATH B Y (27.626:28.165:28.703) (33.351:33.971:34.591))\n   )"));
    }

    #[test]
    fn edge_ports_are_one_key_item() {
        assert_eq!(
            path_key("(IOPATH (posedge CLK) QN (49.236:50.114:50.991) (47.718:48.633:49.548))"),
            "IOPATH (posedge CLK) QN"
        );
        assert_eq!(path_key("(IOPATH A Y (1:2:3))"), "IOPATH A Y");
    }
}
