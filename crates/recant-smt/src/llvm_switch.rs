//! Checker-side lowering of multi-line LLVM `switch` terminators (#1324),
//! written independently of `recant_lift::switch_lower`. Trusted code.
//!
//! Translates each `switch iW %v, label %def [ iW C0, label %L0 ... ]`
//! (`W` 8, 16 or 32) into a sequential chain of `icmp eq` and `br i1` blocks
//! and rewrites incoming `%B` entries of target `phi` instructions to match
//! the lowered CFG. Pairwise-distinct case constants guarantee semantic
//! equivalence to LLVM's `switch`. Functions with no `switch` return `Ok(None)`.

use std::collections::{BTreeMap, BTreeSet};

type Lines = Vec<(usize, String)>;

fn strip(raw: &str) -> &str {
    crate::llvm_tail::text(raw).unwrap_or("").trim()
}

fn label_of(raw: &str) -> Option<&str> {
    let t = crate::llvm_tail::text(raw).unwrap_or("").trim_end();
    if !t.starts_with(' ') {
        t.strip_suffix(':').filter(|s| !s.is_empty())
    } else {
        None
    }
}

fn mentions_reserved(s: &str) -> bool {
    s.match_indices('%').any(|(pos, _)| {
        let after = &s[pos + 1..];
        after.starts_with("sw.") || after.starts_with("\"sw.")
    })
}

fn bits_of(ty: &str) -> Option<u32> {
    match ty {
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        _ => None,
    }
}

fn valid_const(tok: &str, bits: u32) -> Option<i128> {
    let n: i128 = tok.parse().ok()?;
    let min = -(1i128 << (bits - 1));
    (min..(-min)).contains(&n).then_some(n)
}

struct SwitchSpec {
    bits: u32,
    cond: String,
    default_target: String,
    arms: Vec<(usize, String, String)>,
}

fn read_switch(lines: &[(usize, String)], start_idx: usize) -> Result<(SwitchSpec, usize), String> {
    let (head_ln, ref head_raw) = lines[start_idx];
    let head = strip(head_raw);
    let body = head
        .strip_prefix("switch ")
        .ok_or_else(|| format!("line {head_ln}: an unclosed or malformed switch"))?;
    let (ty, after_ty) = body
        .split_once(' ')
        .ok_or_else(|| format!("line {head_ln}: an unclosed or malformed switch"))?;
    let bits =
        bits_of(ty).ok_or_else(|| format!("line {head_ln}: an unclosed or malformed switch"))?;
    let (cond, after_cond) = after_ty
        .split_once(", label ")
        .ok_or_else(|| format!("line {head_ln}: an unclosed or malformed switch"))?;
    if !cond.starts_with('%') || cond.contains(char::is_whitespace) {
        return Err(format!("line {head_ln}: an unclosed or malformed switch"));
    }
    let default_target = after_cond
        .strip_suffix(" [")
        .and_then(|s| s.strip_prefix('%'))
        .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
        .ok_or_else(|| format!("line {head_ln}: an unclosed or malformed switch"))?
        .to_string();

    let mut arms = Vec::new();
    let mut seen = BTreeSet::new();
    let mut idx = start_idx + 1;
    while idx < lines.len() {
        let (ln, ref raw) = lines[idx];
        let t = strip(raw);
        if t == "]" {
            return Ok((
                SwitchSpec {
                    bits,
                    cond: cond.to_string(),
                    default_target,
                    arms,
                },
                idx + 1,
            ));
        }
        let Some((cty, rest)) = t.split_once(' ') else {
            return Err(format!("line {ln}: an unclosed or malformed switch"));
        };
        if bits_of(cty) != Some(bits) {
            return Err(format!("line {ln}: an unclosed or malformed switch"));
        }
        let Some((cnum, after_num)) = rest.split_once(", label ") else {
            return Err(format!("line {ln}: an unclosed or malformed switch"));
        };
        let Some(parsed) = valid_const(cnum, bits) else {
            return Err(format!("line {ln}: an unclosed or malformed switch"));
        };
        if !seen.insert(parsed) {
            return Err(format!(
                "line {ln}: a switch with a duplicate case value: `{cnum}`"
            ));
        }
        let Some(tgt) = after_num
            .strip_prefix('%')
            .filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
        else {
            return Err(format!("line {ln}: an unclosed or malformed switch"));
        };
        arms.push((ln, cnum.to_string(), tgt.to_string()));
        idx += 1;
    }
    Err(format!("line {head_ln}: an unclosed or malformed switch"))
}

fn update_phi(
    ln: usize,
    raw: &str,
    cur_block: &str,
    edge_map: &BTreeMap<(String, String), Vec<String>>,
) -> Result<String, String> {
    let t = strip(raw);
    let Some(eq_phi) = t.find(" = phi ") else {
        return Ok(raw.to_string());
    };
    let Some(open) = t[eq_phi..].find('[').map(|d| eq_phi + d) else {
        return Ok(raw.to_string());
    };
    let head = &t[..open];
    let mut parsed: Vec<(&str, &str)> = Vec::new();
    for chunk in t[open..].split('[').skip(1) {
        let inside = chunk
            .split(']')
            .next()
            .ok_or_else(|| format!("line {ln}: malformed phi entry"))?;
        let (val, pred) = inside
            .split_once(',')
            .ok_or_else(|| format!("line {ln}: malformed phi entry"))?;
        let pred = pred
            .trim()
            .strip_prefix('%')
            .ok_or_else(|| format!("line {ln}: malformed phi predecessor"))?;
        parsed.push((val.trim(), pred));
    }
    let affected = parsed
        .iter()
        .any(|&(_, p)| edge_map.contains_key(&(cur_block.to_string(), p.to_string())));
    if !affected {
        return Ok(raw.to_string());
    }
    let mut seen_pred: BTreeMap<&str, &str> = BTreeMap::new();
    let mut rebuilt = Vec::new();
    let mut dirty = false;
    for (val, pred) in parsed {
        let key = (cur_block.to_string(), pred.to_string());
        if let Some(replacements) = edge_map.get(&key) {
            if let Some(&prev) = seen_pred.get(pred) {
                if prev != val {
                    return Err(format!(
                        "line {ln}: a block's phi has two entries for `%{pred}` and other values"
                    ));
                }
                dirty = true;
                continue;
            }
            seen_pred.insert(pred, val);
            if replacements.len() != 1 || replacements[0] != pred {
                dirty = true;
            }
            for rep in replacements {
                rebuilt.push(format!("[ {val}, %{rep} ]"));
            }
        } else {
            rebuilt.push(format!("[ {val}, %{pred} ]"));
        }
    }
    if !dirty {
        return Ok(raw.to_string());
    }
    Ok(format!("  {head}{}", rebuilt.join(", ")))
}

/// Lower every multi-line `switch` in `lines` (the body after `define` `head`).
/// Returns `Ok(None)` if no `switch` is present.
pub(crate) fn rewrite(head: &str, lines: &[(usize, String)]) -> Result<Option<Lines>, String> {
    if !lines.iter().any(|(_, l)| strip(l).starts_with("switch ")) {
        return Ok(None);
    }
    if mentions_reserved(head) {
        let ln = lines.first().map_or(1, |(n, _)| *n);
        return Err(format!(
            "line {ln}: a name `%sw.*` the switch rewrite would make"
        ));
    }
    for (ln, raw) in lines {
        if label_of(raw).is_some_and(|l| l.starts_with("sw.") || l.starts_with("\"sw."))
            || mentions_reserved(strip(raw))
        {
            return Err(format!(
                "line {ln}: a name `%sw.*` the switch rewrite would make"
            ));
        }
    }

    let mut lowered: Lines = Vec::with_capacity(lines.len() + 8);
    let mut edge_map: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    let mut active_block: Option<String> = None;
    let mut next_sw = 0usize;
    let mut idx = 0usize;

    while idx < lines.len() {
        let (ln, ref raw) = lines[idx];
        if let Some(lbl) = label_of(raw) {
            active_block = Some(lbl.to_string());
            lowered.push((ln, raw.clone()));
            idx += 1;
            continue;
        }
        let t = strip(raw);
        if !t.starts_with("switch ") {
            if t.starts_with("br ")
                || t == "ret void"
                || t.starts_with("ret ")
                || t == "unreachable"
            {
                active_block = None;
            }
            lowered.push((ln, raw.clone()));
            idx += 1;
            continue;
        }
        let Some(origin) = active_block.clone() else {
            return Err(format!("line {ln}: a switch in an unnamed block"));
        };
        let (mut spec, after_idx) = read_switch(lines, idx)?;
        idx = after_idx;
        if let Some((next_ln, next_raw)) = lines[idx..].iter().find(|(_, l)| !strip(l).is_empty()) {
            let nt = strip(next_raw);
            if nt != "}" && label_of(next_raw).is_none() {
                return Err(format!(
                    "line {next_ln}: an instruction after a switch terminator"
                ));
            }
        }
        while spec
            .arms
            .last()
            .is_some_and(|(_, _, tgt)| tgt == &spec.default_target)
        {
            spec.arms.pop();
        }
        let mut by_target: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if spec.arms.is_empty() {
            lowered.push((ln, format!("  br label %{}", spec.default_target)));
            by_target
                .entry(spec.default_target)
                .or_default()
                .push(origin.clone());
        } else {
            let id = next_sw;
            next_sw += 1;
            let count = spec.arms.len();
            for (step, (arm_ln, cnum, tgt)) in spec.arms.into_iter().enumerate() {
                let here = if step == 0 {
                    origin.clone()
                } else {
                    let lbl = format!("sw.{id}.b{step}");
                    lowered.push((arm_ln, format!("{lbl}:")));
                    lbl
                };
                let miss = if step + 1 == count {
                    spec.default_target.clone()
                } else {
                    format!("sw.{id}.b{}", step + 1)
                };
                lowered.push((
                    arm_ln,
                    format!(
                        "  %sw.{id}.c{step} = icmp eq i{} {}, {cnum}",
                        spec.bits, spec.cond
                    ),
                ));
                lowered.push((
                    arm_ln,
                    format!("  br i1 %sw.{id}.c{step}, label %{tgt}, label %{miss}"),
                ));
                by_target.entry(tgt).or_default().push(here.clone());
                if step + 1 == count {
                    by_target
                        .entry(spec.default_target.clone())
                        .or_default()
                        .push(here);
                }
            }
        }
        for (tgt, reps) in by_target {
            edge_map.insert((tgt, origin.clone()), reps);
        }
        active_block = None;
    }

    let mut final_lines: Lines = Vec::with_capacity(lowered.len());
    let mut block: Option<String> = None;
    for (ln, raw) in lowered {
        if let Some(lbl) = label_of(&raw) {
            block = Some(lbl.to_string());
            final_lines.push((ln, raw));
            continue;
        }
        if let Some(ref b) = block {
            final_lines.push((ln, update_phi(ln, &raw, b, &edge_map)?));
        } else {
            final_lines.push((ln, raw));
        }
    }
    Ok(Some(final_lines))
}

#[cfg(test)]
mod tests {
    use super::rewrite;

    fn numbered(body: &str) -> Vec<(usize, String)> {
        (2..).zip(body.lines().map(str::to_string)).collect()
    }

    #[test]
    fn no_switch_returns_none() {
        let lines = numbered("start:\n  ret i32 %x\n}");
        assert_eq!(rewrite("define i32 @f(i32 %x) {", &lines), Ok(None));
    }

    #[test]
    fn lowers_switch_and_rewrites_phis() {
        let body = "\
start:
  switch i16 %0, label %def [
    i16 2, label %join
    i16 -1, label %join
    i16 0, label %other
  ]

other:
  br label %join

def:
  br label %join

join:
  %r = phi i32 [ 10, %start ], [ 10, %start ], [ 20, %other ], [ 30, %def ]
  ret i32 %r
}";
        let out = rewrite("define i32 @f(i16 %0) {", &numbered(body))
            .expect("ok")
            .expect("some");
        let lines: Vec<&str> = out.iter().map(|(_, s)| s.as_str()).collect();
        assert!(lines.contains(&"  %sw.0.c0 = icmp eq i16 %0, 2"));
        assert!(lines.contains(&"  br i1 %sw.0.c0, label %join, label %sw.0.b1"));
        assert!(lines.contains(&"sw.0.b1:"));
        assert!(lines.contains(&"  %sw.0.c1 = icmp eq i16 %0, -1"));
        assert!(lines.contains(&"  br i1 %sw.0.c1, label %join, label %sw.0.b2"));
        assert!(lines.contains(&"sw.0.b2:"));
        assert!(lines.contains(&"  %sw.0.c2 = icmp eq i16 %0, 0"));
        assert!(lines.contains(&"  br i1 %sw.0.c2, label %other, label %def"));
        assert!(lines.contains(
            &"  %r = phi i32 [ 10, %start ], [ 10, %sw.0.b1 ], [ 20, %other ], [ 30, %def ]"
        ));
    }

    #[test]
    fn refuses_unnamed_after_br_conflict_phi_trailing_and_accepts_min_signed() {
        let after_br = "start:\n  br label %done\n  switch i8 %x, label %done [\n    i8 -128, label %done\n  ]\ndone:\n  ret i8 %x\n}";
        let err = rewrite("define i8 @f(i8 %x) {", &numbered(after_br)).expect_err("unnamed");
        assert!(err.contains("unnamed block"), "{err}");

        let conflict = "\
start:
  switch i16 %x, label %join [
    i16 -32768, label %join
    i16 0, label %other
  ]
other:
  br label %join
join:
  %r = phi i32 [ 1, %start ], [ 2, %start ], [ 3, %other ]
  ret i32 %r
}";
        let err = rewrite("define i32 @f(i16 %x) {", &numbered(conflict)).expect_err("conflict");
        assert!(err.contains("two entries"), "{err}");

        let trailing = "\
start:
  switch i32 %x, label %done [
    i32 -2147483648, label %alt
  ]
  %y = add i32 %x, 1
alt:
  ret i32 %x
done:
  ret i32 %x
}";
        let err = rewrite("define i32 @f(i32 %x) {", &numbered(trailing)).expect_err("trailing");
        assert!(err.contains("after a switch terminator"), "{err}");

        let min_bounds = "\
start:
  switch i32 %x, label %done [
    i32 -2147483648, label %alt
  ]
alt:
  ret i32 1
done:
  ret i32 0
}";
        let out = rewrite("define i32 @f(i32 %x) {", &numbered(min_bounds))
            .expect("min i32")
            .expect("lowered");
        assert!(
            out.iter()
                .any(|(_, l)| l == "  %sw.0.c0 = icmp eq i32 %x, -2147483648")
        );
    }
}
