//! Lowering of multi-line LLVM `switch` terminators (#1324) into an
//! equivalent chain of `icmp eq` and `br i1` blocks before the other pre-read
//! passes (`crate::parse_body`).
//!
//! Each `switch iW %v, label %def [ iW C0, label %L0 ... ]` (`W` 8, 16 or 32)
//! has pairwise-distinct constants `C_j` (enforced both by `crate::gate_phi`
//! and here), so testing `C0`, `C1`, ... in order and falling through to
//! `%def` is bit-for-bit equivalent to LLVM's `switch`. Trailing cases whose
//! target equals `%def` are dropped so every emitted `br i1` has strictly
//! distinct targets; an empty remaining case list lowers to `br label %def`.
//! Every `phi` in a target block has its incoming `%B` entry (or entries)
//! replaced by the exact lowered predecessor blocks that now branch to it.
//!
//! Functions without a `switch` return `Ok(None)` untouched. `recant-smt`
//! lowers `switch` independently (`llvm_switch`).

use std::collections::{BTreeSet, HashMap};

type Lines = Vec<(usize, String)>;

fn clean(raw: &str) -> String {
    crate::line::text(raw)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn is_label(raw: &str) -> Option<String> {
    let text = crate::line::text(raw).unwrap_or_default().trim_end();
    if !text.starts_with(' ')
        && let Some(lbl) = text.strip_suffix(':')
        && !lbl.is_empty()
    {
        return Some(lbl.to_string());
    }
    None
}

fn has_reserved_name(text: &str) -> bool {
    let bytes = text.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'%' {
            let tail = &text[i + 1..];
            if tail.starts_with("sw.") || tail.starts_with("\"sw.") {
                return true;
            }
        }
    }
    false
}

fn parse_width(ty: &str) -> Option<u32> {
    match ty {
        "i8" => Some(8),
        "i16" => Some(16),
        "i32" => Some(32),
        _ => None,
    }
}

fn in_range(val: &str, width: u32) -> Option<i128> {
    let v = val.parse::<i128>().ok()?;
    let lo = -(1i128 << (width - 1));
    (v >= lo && v < -lo).then_some(v)
}

fn parse_head(text: &str) -> Option<(u32, String, String)> {
    let rest = text.strip_prefix("switch ")?;
    let (ty, rest) = rest.split_once(' ')?;
    let width = parse_width(ty)?;
    let (val, rest) = rest.split_once(", label ")?;
    if !val.starts_with('%') || val.contains(char::is_whitespace) {
        return None;
    }
    let def = rest.strip_suffix(" [")?.strip_prefix('%')?;
    if def.is_empty() || def.contains(char::is_whitespace) {
        return None;
    }
    Some((width, val.to_string(), def.to_string()))
}

fn parse_case(text: &str, expected_width: u32) -> Option<(i128, String, String)> {
    let (ty, rest) = text.split_once(' ')?;
    if parse_width(ty) != Some(expected_width) {
        return None;
    }
    let (val_text, rest) = rest.split_once(", label ")?;
    let val = in_range(val_text, expected_width)?;
    let tgt = rest.strip_prefix('%')?;
    if tgt.is_empty() || tgt.contains(char::is_whitespace) {
        return None;
    }
    Some((val, val_text.to_string(), tgt.to_string()))
}

fn rewrite_phi_line(
    line_no: usize,
    raw: &str,
    block: &str,
    remaps: &HashMap<(String, String), Vec<String>>,
) -> Result<String, (usize, String)> {
    let text = clean(raw);
    let Some(idx) = text.find(" = phi ") else {
        return Ok(raw.to_string());
    };
    let Some(first_br) = text[idx..].find('[').map(|o| idx + o) else {
        return Ok(raw.to_string());
    };
    let prefix = &text[..first_br];
    let entries_text = &text[first_br..];
    let mut entries: Vec<(String, String)> = Vec::new();
    for part in entries_text.split('[').skip(1) {
        let inner = part
            .split(']')
            .next()
            .ok_or_else(|| (line_no, "malformed phi entry".to_string()))?;
        let (v, p) = inner
            .split_once(',')
            .ok_or_else(|| (line_no, "malformed phi entry".to_string()))?;
        let pred = p
            .trim()
            .strip_prefix('%')
            .ok_or_else(|| (line_no, "malformed phi predecessor".to_string()))?;
        entries.push((v.trim().to_string(), pred.to_string()));
    }
    let touches = entries
        .iter()
        .any(|(_, p)| remaps.contains_key(&(block.to_string(), p.clone())));
    if !touches {
        return Ok(raw.to_string());
    }
    let mut expanded: HashMap<String, String> = HashMap::new();
    let mut new_entries: Vec<String> = Vec::new();
    let mut changed = false;
    for (val, pred) in entries {
        if let Some(new_preds) = remaps.get(&(block.to_string(), pred.clone())) {
            if let Some(prev_val) = expanded.get(&pred) {
                if prev_val != &val {
                    return Err((
                        line_no,
                        format!("a block's phi has two entries for `%{pred}` and other values"),
                    ));
                }
                changed = true;
                continue;
            }
            expanded.insert(pred.clone(), val.clone());
            if new_preds.len() != 1 || new_preds[0] != pred {
                changed = true;
            }
            for np in new_preds {
                new_entries.push(format!("[ {val}, %{np} ]"));
            }
        } else {
            new_entries.push(format!("[ {val}, %{pred} ]"));
        }
    }
    if !changed {
        return Ok(raw.to_string());
    }
    Ok(format!("  {prefix}{}", new_entries.join(", ")))
}

/// Lower every multi-line `switch` in `lines` (the lines after `define` `head`).
/// Returns `Ok(None)` when the function contains no `switch`.
pub(crate) fn rewrite(
    head: &str,
    lines: &[(usize, String)],
) -> Result<Option<Lines>, (usize, String)> {
    let has_switch = lines
        .iter()
        .any(|(_, raw)| clean(raw).starts_with("switch "));
    if !has_switch {
        return Ok(None);
    }
    if has_reserved_name(head) {
        return Err((
            lines.first().map_or(1, |(n, _)| *n),
            "a name `%sw.*` the switch rewrite would make".to_string(),
        ));
    }
    for (n, raw) in lines {
        if is_label(raw).is_some_and(|l| l.starts_with("sw.") || l.starts_with("\"sw."))
            || has_reserved_name(&clean(raw))
        {
            return Err((
                *n,
                "a name `%sw.*` the switch rewrite would make".to_string(),
            ));
        }
    }

    let mut stage1: Lines = Vec::with_capacity(lines.len() + 8);
    let mut remaps: HashMap<(String, String), Vec<String>> = HashMap::new();
    let mut cur_block: Option<String> = None;
    let mut sw_id: usize = 0;
    let mut i = 0;

    while i < lines.len() {
        let (n, ref raw) = lines[i];
        if let Some(lbl) = is_label(raw) {
            cur_block = Some(lbl);
            stage1.push((n, raw.clone()));
            i += 1;
            continue;
        }
        let text = clean(raw);
        if !text.starts_with("switch ") {
            if text.starts_with("br ")
                || text == "ret void"
                || text.starts_with("ret ")
                || text == "unreachable"
            {
                cur_block = None;
            }
            stage1.push((n, raw.clone()));
            i += 1;
            continue;
        }
        let Some(block_name) = cur_block.clone() else {
            return Err((n, "a switch in an unnamed block".to_string()));
        };
        let Some((width, val, default_lbl)) = parse_head(&text) else {
            return Err((n, "an unclosed or malformed switch".to_string()));
        };
        let mut cases: Vec<(usize, String, String)> = Vec::new();
        let mut seen: BTreeSet<i128> = BTreeSet::new();
        i += 1;
        let mut closed = false;
        while i < lines.len() {
            let (cn, ref craw) = lines[i];
            let ct = clean(craw);
            if ct == "]" {
                closed = true;
                i += 1;
                break;
            }
            let Some((cval, ctext, ctgt)) = parse_case(&ct, width) else {
                return Err((cn, "an unclosed or malformed switch".to_string()));
            };
            if !seen.insert(cval) {
                return Err((
                    cn,
                    format!("a switch with a duplicate case value: `{ctext}`"),
                ));
            }
            cases.push((cn, ctext, ctgt));
            i += 1;
        }
        if !closed {
            return Err((n, "an unclosed or malformed switch".to_string()));
        }
        if let Some((next_n, next_raw)) = lines[i..].iter().find(|(_, l)| !clean(l).is_empty()) {
            let nt = clean(next_raw);
            if nt != "}" && is_label(next_raw).is_none() {
                return Err((
                    *next_n,
                    "an instruction after a switch terminator".to_string(),
                ));
            }
        }
        while cases.last().is_some_and(|(_, _, tgt)| tgt == &default_lbl) {
            cases.pop();
        }
        let mut target_preds: HashMap<String, Vec<String>> = HashMap::new();
        if cases.is_empty() {
            stage1.push((n, format!("  br label %{default_lbl}")));
            target_preds
                .entry(default_lbl.clone())
                .or_default()
                .push(block_name.clone());
        } else {
            let id = sw_id;
            sw_id += 1;
            let k = cases.len();
            for (j, (cn, ctext, ctgt)) in cases.into_iter().enumerate() {
                let pred = if j == 0 {
                    block_name.clone()
                } else {
                    let lbl = format!("sw.{id}.b{j}");
                    stage1.push((cn, format!("{lbl}:")));
                    lbl
                };
                let fall = if j + 1 == k {
                    default_lbl.clone()
                } else {
                    format!("sw.{id}.b{}", j + 1)
                };
                stage1.push((
                    cn,
                    format!("  %sw.{id}.c{j} = icmp eq i{width} {val}, {ctext}"),
                ));
                stage1.push((
                    cn,
                    format!("  br i1 %sw.{id}.c{j}, label %{ctgt}, label %{fall}"),
                ));
                target_preds.entry(ctgt).or_default().push(pred.clone());
                if j + 1 == k {
                    target_preds
                        .entry(default_lbl.clone())
                        .or_default()
                        .push(pred);
                }
            }
        }
        for (tgt, preds) in target_preds {
            remaps.insert((tgt, block_name.clone()), preds);
        }
        cur_block = None;
    }

    let mut out: Lines = Vec::with_capacity(stage1.len());
    let mut blk: Option<String> = None;
    for (n, raw) in stage1 {
        if let Some(lbl) = is_label(&raw) {
            blk = Some(lbl);
            out.push((n, raw));
            continue;
        }
        if let Some(ref b) = blk {
            out.push((n, rewrite_phi_line(n, &raw, b, &remaps)?));
        } else {
            out.push((n, raw));
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::rewrite;

    fn numbered(body: &str) -> Vec<(usize, String)> {
        (2..).zip(body.lines().map(str::to_string)).collect()
    }

    #[test]
    fn no_switch_is_noop() {
        let lines = numbered("start:\n  ret i32 %x\n}");
        assert_eq!(rewrite("define i32 @f(i32 %x) {", &lines), Ok(None));
    }

    #[test]
    fn lowers_multi_case_and_updates_target_phis() {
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
            .expect("rewrites")
            .expect("some");
        let text: Vec<&str> = out.iter().map(|(_, l)| l.as_str()).collect();
        assert!(text.contains(&"  %sw.0.c0 = icmp eq i16 %0, 2"));
        assert!(text.contains(&"  br i1 %sw.0.c0, label %join, label %sw.0.b1"));
        assert!(text.contains(&"sw.0.b1:"));
        assert!(text.contains(&"  %sw.0.c1 = icmp eq i16 %0, -1"));
        assert!(text.contains(&"  br i1 %sw.0.c1, label %join, label %sw.0.b2"));
        assert!(text.contains(&"sw.0.b2:"));
        assert!(text.contains(&"  %sw.0.c2 = icmp eq i16 %0, 0"));
        assert!(text.contains(&"  br i1 %sw.0.c2, label %other, label %def"));
        assert!(text.contains(
            &"  %r = phi i32 [ 10, %start ], [ 10, %sw.0.b1 ], [ 20, %other ], [ 30, %def ]"
        ));
    }

    #[test]
    fn trims_trailing_default_and_handles_empty_switch() {
        let body = "\
start:
  switch i8 %x, label %done [
    i8 5, label %done
  ]

done:
  %v = phi i32 [ 1, %start ], [ 1, %start ]
  ret i32 %v
}";
        let out = rewrite("define i32 @f(i8 %x) {", &numbered(body))
            .expect("rewrites")
            .expect("some");
        let text: Vec<&str> = out.iter().map(|(_, l)| l.as_str()).collect();
        assert!(text.contains(&"  br label %done"));
        assert!(text.contains(&"  %v = phi i32 [ 1, %start ]"));
    }

    #[test]
    fn refuses_reserved_sw_name() {
        let body = "\
start:
  %sw.0.0 = add i16 %x, 1
  switch i16 %sw.0.0, label %done [
    i16 0, label %done
  ]

done:
  ret i16 %x
}";
        let err = rewrite("define i16 @f(i16 %x) {", &numbered(body)).expect_err("refused");
        assert!(err.1.contains("%sw.*"), "{err:?}");
    }

    #[test]
    fn refuses_unlabeled_after_br_conflict_phi_trailing_inst_and_accepts_min_signed() {
        let after_br = "start:\n  br label %done\n  switch i8 %x, label %done [\n    i8 -128, label %done\n  ]\ndone:\n  ret i8 %x\n}";
        let err = rewrite("define i8 @f(i8 %x) {", &numbered(after_br)).expect_err("unnamed");
        assert!(err.1.contains("unnamed block"), "{err:?}");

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
        assert!(err.1.contains("two entries"), "{err:?}");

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
        assert!(err.1.contains("after a switch terminator"), "{err:?}");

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
