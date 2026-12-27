use recant_opt::spatial_opt::buffer::{Actor, BufferSizing, Channel, size_buffers};
use std::collections::BTreeSet;

fn actor(id: usize, burst: u32, period: u32, firings: u32) -> Actor {
    Actor {
        id,
        produce: burst,
        consume: burst,
        period,
        firings,
    }
}

fn channel(src_stage: usize, dst_stage: usize, initial_words: u32) -> Channel {
    Channel {
        src_stage,
        dst_stage,
        initial_words,
    }
}

/// Independent finite-state oracle. Derive every queue length from the
/// vector of completed firings, rejecting overflows and underflows before
/// exploring every possible next firing. No clock or greedy ordering.
fn live(actors: &[Actor], edges: &[Channel], depth: u64) -> bool {
    let index = |id| actors.iter().position(|a| a.id == id).unwrap();
    let mut visited = BTreeSet::new();
    let mut pending = vec![vec![0_i64; actors.len()]];
    while let Some(done) = pending.pop() {
        if !visited.insert(done.clone()) {
            continue;
        }
        if edges.iter().any(|c| {
            let (a, b) = (index(c.src_stage), index(c.dst_stage));
            let words = i64::from(c.initial_words) + done[a] * i64::from(actors[a].produce)
                - done[b] * i64::from(actors[b].consume);
            !(0..=depth as i64).contains(&words)
        }) {
            continue;
        }
        let mut complete = true;
        for (i, a) in actors.iter().enumerate() {
            if done[i] < i64::from(a.firings) {
                complete = false;
                let mut next = done.clone();
                next[i] += 1;
                pending.push(next);
            }
        }
        if complete {
            return true;
        }
    }
    false
}

/// Visit every tick and count send stalls separately from input waits.
/// One complete sweep of the slowest clock with no progress suffices
/// to establish deadlock, since no FIFO changes between firings.
fn simulate(actors: &[Actor], edges: &[Channel], depth: u64) -> (bool, usize, Vec<u64>) {
    let mut queues: Vec<_> = edges.iter().map(|c| u64::from(c.initial_words)).collect();
    let mut peaks = queues.clone();
    if queues.iter().any(|&n| n > depth) {
        return (false, 0, peaks);
    }
    let mut stages = actors.to_vec();
    stages.sort_by_key(|a| a.id);
    let max_period = stages.iter().map(|a| a.period).max().unwrap();
    let mut stalls = 0;
    let mut quiet = 0;
    for t in 0_u32.. {
        quiet += 1;
        for a in &mut stages {
            if a.firings == 0 || !t.is_multiple_of(a.period) {
                continue;
            }
            let p = u64::from(a.produce);
            let q = u64::from(a.consume);
            if edges
                .iter()
                .zip(&queues)
                .any(|(c, &n)| c.dst_stage == a.id && n < q)
            {
                continue;
            }
            if edges
                .iter()
                .zip(&queues)
                .any(|(c, &n)| c.src_stage == a.id && n + p > depth)
            {
                stalls += 1;
                continue;
            }
            for (i, c) in edges.iter().enumerate() {
                if c.src_stage == a.id {
                    queues[i] += p;
                    peaks[i] = peaks[i].max(queues[i]);
                } else if c.dst_stage == a.id {
                    queues[i] -= q;
                }
            }
            a.firings -= 1;
            quiet = 0;
        }
        if stages.iter().all(|a| a.firings == 0) {
            return (true, stalls, peaks);
        }
        if quiet >= max_period {
            return (false, stalls, peaks);
        }
    }
    unreachable!()
}

pub(super) fn verify(actors: &[Actor], channels: &[Channel]) -> BufferSizing {
    let result = size_buffers(actors, channels).unwrap();
    let (n, z) = (result.n_min_live, result.n_zero_stall);
    assert!(1 <= n && n <= z);
    assert!(live(actors, channels, n));
    assert!(!live(actors, channels, n - 1));
    let (complete, stalls, peaks) = simulate(actors, channels, z);
    assert!(complete);
    assert_eq!(stalls, 0);
    assert_eq!(peaks, result.peaks);
    let (complete, stalls, _) = simulate(actors, channels, z - 1);
    assert!(!complete || stalls > 0);
    if z > n {
        assert!(complete && stalls > 0);
    }
    result
}

#[test]
fn exact_live_and_stall_thresholds_for_bursts_and_clock_ratios() {
    for p in 1..=4 {
        for q in 1..=4 {
            for src in 1..=4 {
                for dst in 1..=4 {
                    let stages = [actor(99, q, dst, 2 * p), actor(7, p, src, 2 * q)];
                    verify(&stages, &[channel(7, 99, 0)]);
                    verify(&stages, &[channel(99, 7, 0)]);
                    let feedback = [channel(7, 99, 0), channel(99, 7, p + q)];
                    verify(&stages, &feedback);
                }
            }
        }
    }
}

#[test]
fn coprime_bursts_need_space_beyond_either_burst() {
    let sizing = verify(&[actor(3, 3, 1, 4), actor(4, 2, 5, 6)], &[channel(3, 4, 0)]);
    assert_eq!((sizing.n_min_live, sizing.n_zero_stall), (4, 10));
}

#[test]
fn a_full_feedback_ring_needs_an_extra_credit() {
    let actors = [actor(3, 1, 7, 4), actor(1, 1, 2, 4), actor(2, 1, 3, 4)];
    let mut edges = [channel(1, 2, 1), channel(2, 3, 1), channel(3, 1, 1)];
    assert_eq!(verify(&actors, &edges).n_min_live, 2);
    for c in &mut edges {
        c.initial_words = 0;
    }
    assert!(!live(&actors, &edges, 100));
    assert!(size_buffers(&actors, &edges).is_err());
}

#[test]
fn fork_join_and_feedback_use_one_atomic_firing_across_all_ports() {
    let actors = [
        actor(0, 2, 2, 6),
        Actor {
            produce: 1,
            ..actor(1, 3, 1, 4)
        },
        Actor {
            produce: 1,
            ..actor(2, 3, 5, 4)
        },
        Actor {
            produce: 6,
            ..actor(3, 2, 3, 2)
        },
    ];
    let mut edges = vec![
        channel(0, 1, 0),
        channel(0, 2, 0),
        channel(1, 3, 0),
        channel(2, 3, 0),
    ];
    verify(&actors, &edges);
    edges.push(channel(3, 0, 6));
    verify(&actors, &edges);
    edges[4].initial_words = 5;
    assert!(!live(&actors, &edges, 100));
    assert!(size_buffers(&actors, &edges).is_err());
}

#[test]
fn huge_clock_gaps_and_word_totals_use_wide_arithmetic() {
    let result = size_buffers(
        &[actor(42, u32::MAX, 1, 3), actor(8, u32::MAX, u32::MAX, 3)],
        &[channel(42, 8, 0)],
    )
    .unwrap();
    assert_eq!(result.n_min_live, u64::from(u32::MAX));
    assert_eq!(result.n_zero_stall, 3 * u64::from(u32::MAX));
}

#[test]
fn invalid_and_unbalanced_networks_are_rejected_before_scheduling() {
    let a = actor(1, 1, 2, 2);
    let b = actor(2, 1, 3, 2);
    let edge = channel(1, 2, 0);
    assert!(size_buffers(&[], &[]).is_err());
    assert!(size_buffers(&[a], &[channel(1, 1, 1)]).is_err());
    assert!(size_buffers(&[a, b], &[]).is_err());
    for bad in [channel(1, 1, 1), channel(0, 2, 0), channel(1, 3, 0)] {
        assert!(size_buffers(&[a, b], &[bad]).is_err());
    }
    assert!(size_buffers(&[a, b, actor(9, 1, 1, 1)], &[edge]).is_err());
    for invalid in [
        b,
        Actor { period: 0, ..a },
        Actor { produce: 0, ..a },
        Actor { consume: 0, ..a },
        Actor { firings: 0, ..a },
        Actor { firings: 1, ..a },
    ] {
        assert!(size_buffers(&[invalid, b], &[edge]).is_err());
    }
}
