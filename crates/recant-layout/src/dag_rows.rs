use std::collections::{BTreeMap, BTreeSet};

use recant_spice::lal2_chain::polarity;

use crate::slice_stage::Stage;

pub(crate) fn cluster(stages: &mut [Stage]) {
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
