use std::collections::{BTreeMap, BTreeSet};

use recant_spice::lal2_chain::polarity;

use crate::slice_stage::Stage;

pub(crate) fn cluster(stages: &mut [Stage]) -> bool {
    let comps = components(stages);
    if comps.len() <= 1 {
        cluster_rows(stages);
        return false;
    }
    let mut offset = 0;
    for comp in comps {
        let mut sub: Vec<Stage> = comp.iter().map(|&i| stages[i].clone()).collect();
        let mut per_level = BTreeMap::<usize, usize>::new();
        for s in &mut sub {
            let slot = per_level.entry(s.level).or_insert(0);
            s.bit = *slot;
            *slot += 1;
        }
        cluster_rows(&mut sub);
        let rows = sub.iter().map(|s| s.bit + 1).max().unwrap_or(0);
        let by_name: BTreeMap<String, usize> =
            sub.into_iter().map(|s| (s.name, s.bit + offset)).collect();
        for &i in &comp {
            stages[i].bit = by_name[&stages[i].name];
        }
        offset += rows;
    }
    stages.sort_by_key(|s| (s.bit, s.level));
    true
}

fn components(stages: &[Stage]) -> Vec<Vec<usize>> {
    let mut nets = BTreeMap::<&str, Vec<usize>>::new();
    for (index, s) in stages.iter().enumerate() {
        let pins = s
            .fwd
            .iter()
            .chain(&s.rev)
            .map(|p| polarity(p).0)
            .chain([s.name.as_str()]);
        for n in pins {
            nets.entry(n).or_default().push(index);
        }
    }
    let mut adj = vec![Vec::new(); stages.len()];
    for group in nets.values() {
        if let Some((&first, rest)) = group.split_first() {
            for &other in rest {
                adj[first].push(other);
                adj[other].push(first);
            }
        }
    }
    let mut seen = vec![false; stages.len()];
    let mut comps = Vec::new();
    for start in 0..stages.len() {
        if seen[start] {
            continue;
        }
        let mut stack = vec![start];
        let mut comp = Vec::new();
        seen[start] = true;
        while let Some(u) = stack.pop() {
            comp.push(u);
            for &v in &adj[u] {
                if !seen[v] {
                    seen[v] = true;
                    stack.push(v);
                }
            }
        }
        comp.sort_unstable();
        comps.push(comp);
    }
    comps
}

fn cluster_rows(stages: &mut [Stage]) {
    let rows = stages.iter().map(|s| s.bit + 1).max().unwrap_or(0);
    let levels = stages.iter().map(|s| s.level).max().unwrap_or(0);
    let mut by_level = vec![vec![None; rows]; levels];
    let mut nets = BTreeMap::<&str, Vec<usize>>::new();
    for (index, s) in stages.iter().enumerate() {
        by_level[s.level - 1][s.bit] = Some(index);
        let pins = s
            .fwd
            .iter()
            .chain(&s.rev)
            .map(|p| polarity(p).0)
            .chain([s.name.as_str()]);
        for n in pins {
            nets.entry(n).or_default().push(index);
        }
    }
    let mut members = vec![Vec::new(); stages.len()];
    for (net, readers) in nets.values().enumerate() {
        for &i in readers {
            members[i].push(net);
        }
    }
    let nets: Vec<Vec<usize>> = nets.into_values().collect();
    let mut row_of: Vec<usize> = stages.iter().map(|s| s.bit).collect();
    for _ in 0..8 {
        let mut changed = false;
        for column in &mut by_level {
            for a in 0..rows {
                for b in a + 1..rows {
                    let pair = [column[a], column[b]];
                    let affected: BTreeSet<usize> = pair
                        .into_iter()
                        .flatten()
                        .flat_map(|i| members[i].iter().copied())
                        .collect();
                    let cost = |positions: &[usize]| -> usize {
                        affected
                            .iter()
                            .map(|i| net_cost(positions, &nets[*i]))
                            .sum()
                    };
                    let before = cost(&row_of);
                    for (i, row) in pair.into_iter().zip([b, a]) {
                        if let Some(i) = i {
                            row_of[i] = row;
                        }
                    }
                    if cost(&row_of) < before {
                        column.swap(a, b);
                        changed = true;
                    } else {
                        for (i, row) in pair.into_iter().zip([a, b]) {
                            if let Some(i) = i {
                                row_of[i] = row;
                            }
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    for (stage, row) in stages.iter_mut().zip(row_of) {
        stage.bit = row;
    }
    stages.sort_by_key(|s| (s.bit, s.level));
}

fn net_cost(positions: &[usize], stages: &[usize]) -> usize {
    let rows: BTreeSet<usize> = stages.iter().map(|i| positions[*i]).collect();
    if rows.len() > 1 {
        32 * rows.len() + rows.last().unwrap() - rows.first().unwrap()
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_spice::lal2_chain::Op;

    fn st(name: &str, bit: usize, level: usize, fwd: &[&str], rev: &[&str]) -> Stage {
        Stage {
            name: name.into(),
            op: Op::Buf,
            bit,
            level,
            fwd: fwd.iter().map(|s| (*s).into()).collect(),
            rev: rev.iter().map(|s| (*s).into()).collect(),
        }
    }

    #[test]
    fn clusters_disjoint_components_into_separate_row_bands() {
        let mut stages = vec![
            st("a1_", 0, 1, &["x0_"], &["x2_"]),
            st("b1_", 1, 1, &["y0_"], &["y2_"]),
            st("a2_", 1, 2, &["a1_"], &["a1l3_"]),
            st("b2_", 0, 2, &["b1_"], &["b1l3_"]),
        ];
        assert!(cluster(&mut stages));
        let row = |name: &str| stages.iter().find(|s| s.name == name).unwrap().bit;
        assert_eq!(row("a1_"), row("a2_"));
        assert_eq!(row("b1_"), row("b2_"));
        assert_ne!(row("a1_"), row("b1_"));

        let mut single = vec![
            st("a1_", 0, 1, &["x0_"], &["x2_"]),
            st("a2_", 1, 2, &["a1_"], &["a1l3_"]),
        ];
        assert!(!cluster(&mut single));
    }
}
