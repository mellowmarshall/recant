//! Block rewriting and CFG emission for [`crate::clang_fold`]: rewrites
//! instructions and `phi`/branch labels across `N` unfolded iterations of a
//! constant-trip array loop while preserving LLVM's numeric slot order
//! (`crate::gate_names`) and original 1-based clang source line numbers.

use crate::clang_fold::{Block, Line, Plan, br_targets, is_phi, parse_phi};
use crate::trip_fold::{defines, locals};
use crate::trip_fold_eval::literal;

fn numeric_slot(name: &str) -> Option<u32> {
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()))
        .then(|| name.parse::<u32>().ok())
        .flatten()
}

fn block_slots(b: &Block) -> impl Iterator<Item = u32> + '_ {
    numeric_slot(&b.label)
        .into_iter()
        .chain(b.body.iter().filter_map(|l| numeric_slot(defines(&l.ins)?)))
}

impl Plan {
    fn read_val(&self, v: &str, j: usize) -> Option<String> {
        if let Some(&(k, w)) = self.iterations[j].get(v).filter(|_| self.ctl.contains(v)) {
            return Some(literal(k, w));
        }
        if let Some((from_e, from_t)) = self.data.get(v) {
            let op = if j == 0 { from_e } else { from_t };
            return Some(match op.strip_prefix('%') {
                Some(n) if j > 0 => self.read_val(n, j - 1).unwrap_or_else(|| op.clone()),
                _ => op.clone(),
            });
        }
        self.own_vals
            .contains(v)
            .then(|| format!("%{}{j}_{v}", self.prefix))
    }

    fn map_label(&self, lbl: &str, j: usize) -> String {
        if self.own_labels.contains(lbl) {
            format!("{}{j}_{lbl}", self.prefix)
        } else {
            lbl.to_string()
        }
    }

    fn rewrite_vals(&self, s: &str, j: usize) -> String {
        let (mut out, mut last) = (String::new(), 0);
        for (start, end, v) in locals(s) {
            out.push_str(&s[last..start]);
            match self.read_val(&v, j) {
                Some(r) => out.push_str(&r),
                None => out.push_str(&s[start..end]),
            }
            last = end;
        }
        out.push_str(&s[last..]);
        out
    }

    fn copy_inst(&self, ins: &str, j: usize) -> String {
        if let Some((dst, ty, edges)) = parse_phi(ins) {
            let new_dst = self.read_val(&dst, j).unwrap_or_else(|| format!("%{dst}"));
            let entries: Vec<String> = edges
                .into_iter()
                .map(|(val, lbl)| {
                    let v = match val.strip_prefix('%') {
                        Some(n) => self.read_val(n, j).unwrap_or(val),
                        None => val,
                    };
                    format!("[ {v}, %{} ]", self.map_label(&lbl, j))
                })
                .collect();
            return format!("{new_dst} = phi {ty} {}", entries.join(", "));
        }
        if let Some(rest) = ins.strip_prefix("br ") {
            let parts: Vec<String> = crate::parse::parts(rest)
                .into_iter()
                .map(|p| match p.strip_prefix("label %") {
                    Some(lbl) => format!("label %{}", self.map_label(lbl, j)),
                    None => self.rewrite_vals(p, j),
                })
                .collect();
            return format!("br {}", parts.join(", "));
        }
        self.rewrite_vals(ins, j)
    }

    fn rename_after(&self, ins: &str, last: usize, lbl_remap: (&str, &str)) -> String {
        let map_lbl = |l: &str| {
            if l == lbl_remap.0 {
                lbl_remap.1.to_string()
            } else {
                l.to_string()
            }
        };
        if let Some((dst, ty, edges)) = parse_phi(ins) {
            let entries: Vec<String> = edges
                .into_iter()
                .map(|(val, lbl)| {
                    let v = match val.strip_prefix('%') {
                        Some(n) => self.read_val(n, last).unwrap_or(val),
                        None => val,
                    };
                    format!("[ {v}, %{} ]", map_lbl(&lbl))
                })
                .collect();
            return format!("%{dst} = phi {ty} {}", entries.join(", "));
        }
        if let Some(rest) = ins.strip_prefix("br ") {
            let parts: Vec<String> = crate::parse::parts(rest)
                .into_iter()
                .map(|p| match p.strip_prefix("label %") {
                    Some(lbl) => format!("label %{}", map_lbl(lbl)),
                    None => self.rewrite_vals(p, last),
                })
                .collect();
            return format!("br {}", parts.join(", "));
        }
        match ins.split_once(" = ") {
            Some((lhs, rhs)) => format!("{lhs} = {}", self.rewrite_vals(rhs, last)),
            None => self.rewrite_vals(ins, last),
        }
    }
}

/// Apply unfolding `plan` to `bs`: single-block loops merge directly into the
/// preheader (and into the exit block when safe for stores and slot order);
/// multi-block loops emit `N` renamed copies of the loop region.
pub(crate) fn apply(bs: Vec<Block>, plan: &Plan) -> Vec<Block> {
    if plan.in_loop.len() == 1 {
        apply_single(bs, plan)
    } else {
        apply_multi(bs, plan)
    }
}

fn apply_single(mut bs: Vec<Block>, plan: &Plan) -> Vec<Block> {
    let n = plan.iterations.len();
    let last = n - 1;
    let e_lbl = bs[plan.entry].label.clone();
    let h_lbl = bs[plan.header].label.clone();
    let x_lbl = bs[plan.exit].label.clone();
    let h_body = bs[plan.header].body.clone();
    let term_line = h_body.last().map_or(0, |l| l.n);
    let copied: Vec<&Line> = h_body[..h_body.len() - 1]
        .iter()
        .filter(|l| !is_phi(&l.ins) && !defines(&l.ins).is_some_and(|v| plan.ctl.contains(v)))
        .collect();
    let x_preds = bs
        .iter()
        .filter(|b| {
            b.body
                .last()
                .is_some_and(|l| br_targets(&l.ins).contains(&x_lbl.as_str()))
        })
        .count();
    let x_has_phi = bs[plan.exit].body.iter().any(|l| is_phi(&l.ins));
    let max_before_e = bs[..=plan.entry]
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != plan.header && *i != plan.exit)
        .flat_map(|(_, b)| block_slots(b))
        .max();
    let min_after_e = bs[plan.entry + 1..]
        .iter()
        .enumerate()
        .filter(|(k, _)| {
            let i = plan.entry + 1 + *k;
            i != plan.header && i != plan.exit
        })
        .flat_map(|(_, b)| block_slots(b))
        .min();
    let x_slots: Vec<u32> = bs[plan.exit]
        .body
        .iter()
        .filter_map(|l| numeric_slot(defines(&l.ins)?))
        .collect();
    let slots_ok = match (x_slots.iter().copied().min(), x_slots.iter().copied().max()) {
        (Some(min_x), Some(max_x)) => {
            max_before_e.is_none_or(|m| m < min_x) && min_after_e.is_none_or(|m| max_x < m)
        }
        _ => true,
    };
    let merge_exit = x_preds == 1 && !x_has_phi && slots_ok;
    bs[plan.entry].body.pop();
    let pre_len = bs[plan.entry].body.len();
    for j in 0..n {
        for l in &copied {
            bs[plan.entry].body.push(Line {
                n: l.n,
                ins: plan.copy_inst(&l.ins, j),
            });
        }
    }
    let remap = if merge_exit {
        let x_lines = bs[plan.exit].body.clone();
        for l in x_lines {
            bs[plan.entry].body.push(Line {
                n: l.n,
                ins: plan.rename_after(&l.ins, last, (&x_lbl, &e_lbl)),
            });
        }
        let (hi_rm, lo_rm) = (plan.header.max(plan.exit), plan.header.min(plan.exit));
        bs.remove(hi_rm);
        bs.remove(lo_rm);
        (x_lbl.as_str(), e_lbl.as_str())
    } else {
        bs[plan.entry].body.push(Line {
            n: term_line,
            ins: format!("br label %{x_lbl}"),
        });
        bs.remove(plan.header);
        (h_lbl.as_str(), e_lbl.as_str())
    };
    for b in &mut bs {
        let is_entry = b.label == e_lbl;
        for (idx, l) in b.body.iter_mut().enumerate() {
            if is_entry && (idx >= pre_len || !is_phi(&l.ins)) {
                continue;
            }
            l.ins = plan.rename_after(&l.ins, last, remap);
        }
    }
    bs
}

fn apply_multi(mut bs: Vec<Block>, plan: &Plan) -> Vec<Block> {
    let n = plan.iterations.len();
    let last = n - 1;
    let h_lbl = bs[plan.header].label.clone();
    let t_lbl = bs[plan.latch].label.clone();
    let x_lbl = bs[plan.exit].label.clone();
    if let Some(br) = bs[plan.entry].body.last_mut() {
        br.ins = format!("br label %{}0_{h_lbl}", plan.prefix);
    }
    let loop_indices: Vec<usize> = (0..bs.len()).filter(|i| plan.in_loop.contains(i)).collect();
    let insert_at = loop_indices[0];
    let mut copies = Vec::with_capacity(n * loop_indices.len());
    for j in 0..n {
        for &bi in &loop_indices {
            let b = &bs[bi];
            let mut body = Vec::new();
            for (idx, l) in b.body.iter().enumerate() {
                if bi == plan.header && is_phi(&l.ins) {
                    continue;
                }
                if (bi == plan.header || bi == plan.latch)
                    && defines(&l.ins).is_some_and(|v| plan.ctl.contains(v))
                {
                    continue;
                }
                if bi == plan.latch && idx + 1 == b.body.len() {
                    let target = if j + 1 < n {
                        format!("{}{}_{h_lbl}", plan.prefix, j + 1)
                    } else {
                        x_lbl.clone()
                    };
                    body.push(Line {
                        n: l.n,
                        ins: format!("br label %{target}"),
                    });
                } else {
                    body.push(Line {
                        n: l.n,
                        ins: plan.copy_inst(&l.ins, j),
                    });
                }
            }
            copies.push(Block {
                label: format!("{}{j}_{}", plan.prefix, b.label),
                line: b.line,
                body,
            });
        }
    }
    let last_t = format!("{}{last}_{t_lbl}", plan.prefix);
    let mut out = Vec::with_capacity(bs.len() - loop_indices.len() + copies.len());
    for (bi, mut b) in bs.into_iter().enumerate() {
        if bi == insert_at {
            out.append(&mut copies);
        }
        if plan.in_loop.contains(&bi) {
            continue;
        }
        let is_entry = bi == plan.entry;
        for l in &mut b.body {
            if is_entry && !is_phi(&l.ins) {
                continue;
            }
            l.ins = plan.rename_after(&l.ins, last, (&t_lbl, &last_t));
        }
        out.push(b);
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::clang::lift_clang;

    const HDR: &str = "target datalayout = \"e-m:e-p:32:32-i64:64-n32-S128\"\ntarget triple = \"riscv32-unknown-unknown\"\n";

    #[test]
    fn folds_derived_index_and_refuses_poison_or_over_trip_limit() {
        // Derived index `3 - i` inside a 4-trip loop lifts cleanly.
        let rev_sum = format!(
            "{HDR}define dso_local i32 @rev_sum(ptr noalias noundef readonly align 4 captures(none) dereferenceable(16) %0) local_unnamed_addr #0 {{\n  br label %3\n2:\n  ret i32 %9\n3:\n  %4 = phi i32 [ 0, %1 ], [ %10, %3 ]\n  %5 = phi i32 [ 0, %1 ], [ %9, %3 ]\n  %6 = sub nuw nsw i32 3, %4\n  %7 = getelementptr inbounds nuw i32, ptr %0, i32 %6\n  %8 = load i32, ptr %7, align 4\n  %9 = add i32 %8, %5\n  %10 = add nuw nsw i32 %4, 1\n  %11 = icmp eq i32 %10, 4\n  br i1 %11, label %2, label %3\n}}\nattributes #0 = {{ nofree nounwind memory(argmem: read) \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+32bit,+m\" }}\n"
        );
        assert!(lift_clang(&rev_sum, "rev_sum").is_ok());

        // Poison `nuw` violation on derived index (`2 - i` at i=3 wraps unsigned).
        let poison = rev_sum.replace("sub nuw nsw i32 3, %4", "sub nuw nsw i32 2, %4");
        let err = lift_clang(&poison, "rev_sum").unwrap_err().to_string();
        assert!(err.contains("poison control value"), "{err}");

        // Constant trip count above MAX_TRIPS (64) is refused by name.
        let big = rev_sum
            .replace("dereferenceable(16)", "dereferenceable(260)")
            .replace("sub nuw nsw i32 3, %4", "add nuw nsw i32 %4, 0")
            .replace("icmp eq i32 %10, 4", "icmp eq i32 %10, 65");
        let err = lift_clang(&big, "rev_sum").unwrap_err().to_string();
        assert!(err.contains("constant trip count above 64"), "{err}");
    }

    #[test]
    fn does_not_fold_loop_with_non_br_header_and_fails_closed() {
        let sw_loop = format!(
            "{HDR}define dso_local i32 @sw_loop(ptr noalias noundef readonly align 4 captures(none) dereferenceable(16) %0) local_unnamed_addr #0 {{\n  br label %3\n2:\n  ret i32 %9\n3:\n  %4 = phi i32 [ 0, %1 ], [ %10, %8 ]\n  %5 = phi i32 [ 0, %1 ], [ %9, %8 ]\n  %6 = getelementptr inbounds nuw i32, ptr %0, i32 %4\n  %7 = load i32, ptr %6, align 4\n  switch i32 %7, label %8 [ i32 0, label %2 ]\n8:\n  %9 = add i32 %7, %5\n  %10 = add nuw nsw i32 %4, 1\n  %11 = icmp eq i32 %10, 4\n  br i1 %11, label %2, label %3\n}}\nattributes #0 = {{ nofree nounwind memory(argmem: read) \"target-cpu\"=\"generic-rv32\" \"target-features\"=\"+32bit,+m\" }}\n"
        );
        let rewritten =
            crate::clang::rewrite(&sw_loop, "sw_loop").expect("rewrites without folding");
        assert!(
            !rewritten.text().contains("f0_"),
            "loop with switch header must not be folded:\n{}",
            rewritten.text()
        );
        assert!(
            rewritten.text().contains("switch i32 %7, label %8"),
            "switch terminator must remain untouched:\n{}",
            rewritten.text()
        );
        assert!(
            lift_clang(&sw_loop, "sw_loop").is_err(),
            "loop with switch header must stay fail-closed"
        );

        let ret_loop = sw_loop.replace("switch i32 %7, label %8 [ i32 0, label %2 ]", "ret i32 %7");
        let rewritten_ret =
            crate::clang::rewrite(&ret_loop, "sw_loop").expect("rewrites without folding");
        assert!(
            !rewritten_ret.text().contains("f0_"),
            "loop with ret header must not be folded:\n{}",
            rewritten_ret.text()
        );
        assert!(
            lift_clang(&ret_loop, "sw_loop").is_err(),
            "loop with ret header must stay fail-closed"
        );
    }
}
