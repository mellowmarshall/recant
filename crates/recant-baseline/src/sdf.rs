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
//! [`sdf_messages`] and [`sdf_rejects`] read what Icarus reported about
//! the annotation in a simulation log.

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
    let mut depth = 0usize;
    while i < b.len() {
        match b[i] {
            b'(' => depth += 1,
            b')' => match depth.checked_sub(1) {
                Some(0) => return i + 1,
                Some(d) => depth = d,
                None => return i,
            },
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// The `IOPATH` key of a path list's text: its first three items, `IOPATH`,
/// the input port and the output port, where a port may itself be a list
/// (`(posedge CLK)`).
fn path_key(path: &str) -> [&str; 3] {
    let b = path.as_bytes();
    let mut items = [""; 3];
    let mut count = 0usize;
    let mut i = 1;
    while count < 3 && i < b.len() {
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
        items[count] = &path[i..end];
        count += 1;
        i = end.max(i + 1);
    }
    items
}

/// The SDF text Icarus can read, and what changed.
pub fn for_icarus(sdf: &str) -> (String, Edits) {
    let b = sdf.as_bytes();
    let mut out = String::with_capacity(sdf.len());
    let mut edits = Edits::default();
    let mut seen: HashSet<[&str; 3]> = HashSet::new();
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
            } else if let Some(k) = sdf[i..end].find("(IOPATH") {
                let at = i + k;
                let path = &sdf[at..list_end(b, at).min(end)];
                if seen.insert(path_key(path)) {
                    out.push_str("\n    ");
                    out.push_str(path);
                    edits.unwrapped += 1;
                } else {
                    edits.dropped += 1;
                }
            } else {
                edits.dropped += 1;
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

/// Icarus's SDF, VPI and other error or warning messages in a simulation
/// log (stdout and stderr), counted by message, in first-seen order. An
/// SDF message keeps its severity and drops its file position
/// (`SDF ERROR: f.sdf:17: text` counts as `SDF ERROR: text`); the
/// indented detail lines after a VPI error are not messages.
pub fn sdf_messages(log: &str) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for l in log.lines() {
        let msg = if let Some(k) = l.find("VPI error:") {
            l[k..].to_string()
        } else if let Some(rest) = l.strip_prefix("SDF ") {
            let (severity, text) = rest.split_once(": ").unwrap_or((rest, ""));
            format!(
                "SDF {severity}: {}",
                text.rsplit(": ").next().unwrap_or(text)
            )
        } else if ["Error", "ERROR:", "Warning", "WARNING:", "VPI"]
            .iter()
            .any(|p| l.starts_with(p))
        {
            l.to_string()
        } else {
            continue;
        };
        match out.iter_mut().find(|(m, _)| *m == msg) {
            Some((_, n)) => *n += 1,
            None => out.push((msg, 1)),
        }
    }
    out
}

/// The share of the SDF's `INTERCONNECT` delays Icarus may fail to attach
/// (nets of top-level ports, which Icarus cannot hold a delay on).
pub const MAX_INTERCONNECT_MISSES: f64 = 0.02;

/// The messages of an SDF-annotated run that are not on the allowlist, as
/// failure texts; `interconnects` is the SDF's `INTERCONNECT` count.
/// Allowed: at most two `Chosen value not defined` (the SDF header's
/// `VOLTAGE` and `TEMPERATURE` lines have no typical value), and the two
/// intermodpath messages each up to [`MAX_INTERCONNECT_MISSES`] of the
/// interconnects. Each missed interconnect is reported either with a VPI
/// insert error or, for a net Icarus has no handle on (a tie cell driving
/// an output port), with `Error: Could not find net`; that error is allowed
/// as often as it explains a miss (find misses minus insert errors), and a
/// stray one rejects the run. Anything else rejects the run.
pub fn sdf_rejects(messages: &[(String, usize)], interconnects: usize) -> Vec<String> {
    const FIND_MISS: &str = "SDF ERROR: Could not find intermodpath!";
    const INSERT_MISS: &str = "VPI error: Could not insert intermodpath!";
    const NET_MISS: &str = "Error: Could not find net. Did you run iverilog with '-ginterconnect'?";
    let limit = (MAX_INTERCONNECT_MISSES * interconnects as f64).floor() as usize;
    let count = |m: &str| messages.iter().find(|(k, _)| k == m).map_or(0, |&(_, n)| n);
    let net_misses = count(FIND_MISS).saturating_sub(count(INSERT_MISS));
    let mut out = Vec::new();
    for (msg, n) in messages {
        let allowed = match msg.as_str() {
            "SDF ERROR: Chosen value not defined." => 2,
            FIND_MISS | INSERT_MISS => limit,
            NET_MISS => net_misses,
            _ => 0,
        };
        if *n > allowed {
            out.push(format!("{n} x {msg:?} (allowed {allowed})"));
        }
    }
    out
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
            ["IOPATH", "(posedge CLK)", "QN"]
        );
        assert_eq!(path_key("(IOPATH A Y (1:2:3))"), ["IOPATH", "A", "Y"]);
    }

    #[test]
    fn cond_without_iopath_and_stray_close_paren_do_not_underflow() {
        assert_eq!(list_end(b")", 0), 0);
        assert_eq!(list_end(b"abc)", 0), 3);
        let sdf = "(CELL\n (DELAY\n  (ABSOLUTE\n   (IOPATH B Y (1:2:3))\n   (COND A)\n  )\n )\n)\n";
        let (out, e) = for_icarus(sdf);
        let want = Edits {
            unwrapped: 0,
            dropped: 1,
            timing_checks: 0,
        };
        assert_eq!(e, want);
        assert!(!out.contains("COND"));
        assert!(out.contains("(IOPATH B Y (1:2:3))"));
        assert_eq!(out.matches('(').count(), out.matches(')').count());

        let (out_only, e_only) = for_icarus("(CELL (DELAY (ABSOLUTE (COND A))))");
        assert_eq!(e_only, want);
        assert_eq!(out_only, "(CELL (DELAY (ABSOLUTE)))");
    }
}
