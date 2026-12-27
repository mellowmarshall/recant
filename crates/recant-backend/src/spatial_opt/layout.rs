use crate::spatial::{Issue, Ring, SpatialMemoryMap};
use recant_mir::spatial::ChannelId;
use std::collections::{BTreeMap, BTreeSet};

struct Lifetime {
    len: usize,
    peak: usize,
    first: usize,
    last: usize,
}

/// With the order fixed, a ring needs only its peak number of live words.
/// The bound includes resident tokens, even if their payload is zero.
/// Each range can only shrink relative to the checked logical allocation.
pub(crate) fn compact(
    memory: &mut SpatialMemoryMap,
    rings: &BTreeMap<ChannelId, Ring>,
    order: &[Issue],
) {
    let mut uses: BTreeMap<_, _> = rings
        .iter()
        .map(|(&id, ring)| {
            (
                id,
                Lifetime {
                    len: ring.len,
                    peak: ring.len,
                    first: order.len(),
                    last: 0,
                },
            )
        })
        .collect();
    for (time, step) in order.iter().enumerate() {
        if let Some((id, push)) = step.traffic() {
            let life = uses.get_mut(&id).unwrap();
            life.first = life.first.min(time);
            life.last = time;
            if push {
                life.len += 1;
                life.peak = life.peak.max(life.len);
            } else {
                life.len -= 1;
            }
        }
    }

    let mut next = memory
        .regions
        .values()
        .next_back()
        .map_or(0, |range| range.end);
    let mut single = Vec::new();
    for (id, life) in uses {
        debug_assert_eq!(life.len, rings[&id].len);
        if life.peak == 1 && life.len == 0 {
            single.push((life.first, life.last, id));
        } else {
            memory.channels.insert(id, next..next + life.peak);
            next += life.peak;
        }
    }

    single.sort_unstable();
    let mut occupied = BTreeSet::new();
    for (first, last, id) in single {
        let addr = if let Some(&(end, addr)) = occupied.first()
            && end < first
        {
            occupied.pop_first();
            addr
        } else {
            next += 1;
            next - 1
        };
        memory.channels.insert(id, addr..addr + 1);
        occupied.insert((last, addr));
    }
    for receipt in memory.receipts.values_mut() {
        let end = next + receipt.len();
        *receipt = next..end;
        next = end;
    }
    debug_assert!(next <= memory.words);
    memory.words = next;
}
