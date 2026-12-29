use std::{cmp::Reverse, collections::BTreeSet};

pub fn minimum_degree(first: usize, columns: &[Vec<usize>]) -> Vec<usize> {
    let mut graph = vec![BTreeSet::new(); columns.len()];
    for (j, rows) in columns.iter().enumerate() {
        for &i in rows {
            if i != j {
                graph[i].insert(j);
                graph[j].insert(i);
            }
        }
    }
    let mut degrees: BTreeSet<_> = graph
        .iter()
        .enumerate()
        .map(|(i, adjacent)| (adjacent.len(), Reverse(i)))
        .collect();
    let mut nodes = Vec::with_capacity(columns.len());
    while let Some((_, Reverse(pivot))) = degrees.pop_first() {
        nodes.push(first + pivot);
        let neighbors = std::mem::take(&mut graph[pivot]);
        for &i in &neighbors {
            let links = &mut graph[i];
            degrees.remove(&(links.len(), Reverse(i)));
            links.remove(&pivot);
            for &j in &neighbors {
                if i != j {
                    links.insert(j);
                }
            }
            degrees.insert((links.len(), Reverse(i)));
        }
    }
    nodes
}
