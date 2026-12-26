use crate::emitted::{Emitted, Reads};
use crate::far::Far;
use crate::flow::{Graph, ProcCode};
use crate::long::{self, Long};
use crate::regs::Layout;
use crate::{BlockCode, Error, Target, ranges};
use recant_mir::ir::Proc;
use std::borrow::Cow;
use std::fmt::Write as _;
use std::ops::Range;

const PAR_BLOCK_THRESHOLD: usize = 512;
const MAX_PAR_WORKERS: usize = 6;

pub(crate) struct CountedBlock {
    pub(crate) len: u32,
    pub(crate) labels: Vec<(String, u32)>,
    pub(crate) shorts: Vec<(String, String)>,
    pub(crate) calls: Vec<long::Site>,
    pub(crate) reads: Reads,
}

impl CountedBlock {
    pub(crate) fn from_emitted(e: Emitted) -> Self {
        Self {
            len: e.len,
            labels: e.labels,
            shorts: e.shorts,
            calls: e.calls,
            reads: e.reads,
        }
    }
}

pub(crate) fn par_workers(total_blocks: usize) -> usize {
    if total_blocks < PAR_BLOCK_THRESHOLD {
        return 1;
    }
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
        .clamp(1, MAX_PAR_WORKERS)
        .min((total_blocks / 128).max(1))
}

pub(crate) fn target_zs<'a>(
    t: Target,
    (zeros, unmasked, called): ranges::Under<'a>,
) -> (&'a [Vec<usize>], &'a [(usize, usize)]) {
    match t {
        Target::Main => (zeros, unmasked),
        _ => (&[][..], ranges::assertion::listed(called, t)),
    }
}

fn push_target_header(dst: &mut String, t: Target, code: &Proc) {
    dst.push_str("; ");
    dst.push_str(&t.prefix());
    dst.push_str(" (");
    dst.push_str(&code.name);
    dst.push_str(")\n");
}

pub(crate) fn partition_lengths(
    lengths: &[usize],
    total_blocks: usize,
    workers: usize,
) -> Vec<Vec<(usize, Range<usize>)>> {
    let per_worker = total_blocks.div_ceil(workers).max(1);
    let mut buckets: Vec<Vec<(usize, Range<usize>)>> = vec![Vec::new(); workers];
    let mut w = 0usize;
    let mut cur = 0usize;
    for (ti, &nb) in lengths.iter().enumerate() {
        if nb == 0 {
            buckets[w].push((ti, 0..0));
            continue;
        }
        let mut k = 0usize;
        while k < nb {
            if w + 1 < workers && cur >= per_worker {
                w += 1;
                cur = 0;
            }
            let take = if w + 1 < workers {
                (per_worker - cur).min(nb - k)
            } else {
                nb - k
            };
            buckets[w].push((ti, k..k + take));
            k += take;
            cur += take;
        }
    }
    while buckets.last().is_some_and(Vec::is_empty) {
        buckets.pop();
    }
    buckets
}

fn partition_ranges(
    graphs: &[Graph],
    total_blocks: usize,
    workers: usize,
) -> Vec<Vec<(usize, Range<usize>)>> {
    let lengths: Vec<usize> = graphs.iter().map(|g| g.order().len()).collect();
    partition_lengths(&lengths, total_blocks, workers)
}

type BucketCount = (Vec<(usize, Vec<CountedBlock>)>, u32);

fn emit_bucket(
    bucket: &[(usize, Range<usize>)],
    codes: &[(Target, Cow<'_, Proc>)],
    graphs: &[Graph],
    layout: Layout,
    far: (&Far, &Long),
    ranged: ranges::Under<'_>,
    text_cap: usize,
) -> Result<Emitted, Error> {
    let mut dst = Emitted::default();
    if text_cap > 0 {
        dst.text = String::with_capacity(text_cap);
    }
    for (ti, range) in bucket {
        let (t, code) = &codes[*ti];
        if range.start == 0 {
            push_target_header(&mut dst.text, *t, code);
        }
        if !range.is_empty() {
            ProcCode::emit_range_into_graph(
                (code, &graphs[*ti]),
                *t,
                layout,
                far,
                target_zs(*t, ranged),
                range.clone(),
                &mut dst,
            )?;
        }
    }
    Ok(dst)
}

fn merge_emitted(layout: Layout, chunks: Vec<Emitted>) -> Emitted {
    let text_len: usize = chunks.iter().map(|c| c.text.len()).sum();
    let labels_len: usize = chunks.iter().map(|c| c.labels.len()).sum();
    let links_len: usize = chunks.iter().map(|c| c.links.len()).sum();
    let calls_len: usize = chunks.iter().map(|c| c.calls.len()).sum();
    let shorts_len: usize = chunks.iter().map(|c| c.shorts.len()).sum();
    let steps_len: usize = chunks.iter().map(|c| c.steps.len()).sum();
    let flows_len: usize = chunks.iter().map(|c| c.flows.len()).sum();
    let blocks_len: usize = chunks.iter().map(|c| c.blocks.len()).sum();
    let cancels_len: usize = chunks.iter().map(|c| c.cancels.len()).sum();
    let mut all = Emitted {
        text: String::with_capacity(text_len + 256),
        labels: Vec::with_capacity(labels_len),
        links: Vec::with_capacity(links_len),
        calls: Vec::with_capacity(calls_len),
        shorts: Vec::with_capacity(shorts_len),
        steps: Vec::with_capacity(steps_len),
        flows: Vec::with_capacity(flows_len),
        blocks: Vec::with_capacity(blocks_len),
        cancels: Vec::with_capacity(cancels_len),
        ..Emitted::default()
    };
    let _ = writeln!(
        all.text,
        "; R-MIR compiled by recant-backend: {layout}\n.mem {}",
        layout.mem_words()
    );
    for chunk in chunks {
        let at = all.len;
        all.text.push_str(&chunk.text);
        all.labels
            .extend(chunk.labels.into_iter().map(|(l, o)| (l, at + o)));
        all.len += chunk.len;
        all.links.extend(chunk.links);
        all.calls.extend(chunk.calls);
        all.slots = all.slots.max(chunk.slots);
        all.shorts.extend(chunk.shorts);
        all.steps.extend(chunk.steps);
        all.flows.extend(chunk.flows);
        all.cancels.extend(chunk.cancels);
        all.blocks
            .extend(chunk.blocks.into_iter().map(|b| BlockCode {
                start: at + b.start,
                ..b
            }));
    }
    all
}

pub(crate) fn effective_workers(total_blocks: usize, workers_override: Option<usize>) -> usize {
    match workers_override {
        Some(w) => w.clamp(1, MAX_PAR_WORKERS).min(total_blocks.max(1)),
        None => par_workers(total_blocks),
    }
}

pub(crate) fn emit_all_writing(
    codes: &[(Target, Cow<'_, Proc>)],
    graphs: &[Graph],
    layout: Layout,
    far: (&Far, &Long),
    ranged: ranges::Under<'_>,
    est_len: u32,
) -> Result<Emitted, Error> {
    emit_all_writing_with(codes, graphs, layout, far, ranged, est_len, None)
}

pub(crate) fn emit_all_writing_with(
    codes: &[(Target, Cow<'_, Proc>)],
    graphs: &[Graph],
    layout: Layout,
    far: (&Far, &Long),
    ranged: ranges::Under<'_>,
    est_len: u32,
    workers_override: Option<usize>,
) -> Result<Emitted, Error> {
    let total_blocks: usize = graphs.iter().map(|g| g.order().len()).sum();
    let workers = effective_workers(total_blocks, workers_override);
    if workers <= 1 {
        let mut all = Emitted::default();
        let cap = (est_len as usize).saturating_mul(26).max(256);
        all.text = String::with_capacity(cap);
        let _ = writeln!(
            all.text,
            "; R-MIR compiled by recant-backend: {layout}\n.mem {}",
            layout.mem_words()
        );
        for ((t, code), graph) in codes.iter().zip(graphs) {
            push_target_header(&mut all.text, *t, code);
            ProcCode::emit_range_into_graph(
                (code, graph),
                *t,
                layout,
                far,
                target_zs(*t, ranged),
                0..graph.order().len(),
                &mut all,
            )?;
        }
        return Ok(all);
    }
    let buckets = partition_ranges(graphs, total_blocks, workers);
    let per_cap = ((est_len as usize).saturating_mul(26) / buckets.len()).max(256);
    let results: Vec<Result<Emitted, Error>> = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(buckets.len().saturating_sub(1));
        for bucket in &buckets[1..] {
            handles.push(s.spawn(recant_meter::carry(move || {
                emit_bucket(bucket, codes, graphs, layout, far, ranged, per_cap)
            })));
        }
        let first = emit_bucket(&buckets[0], codes, graphs, layout, far, ranged, per_cap);
        let mut out = Vec::with_capacity(buckets.len());
        out.push(first);
        for h in handles {
            out.push(h.join().expect("parallel emit worker panicked"));
        }
        out
    });
    let mut chunks = Vec::with_capacity(results.len());
    for r in results {
        chunks.push(r?);
    }
    Ok(merge_emitted(layout, chunks))
}

fn count_bucket(
    bucket: &[(usize, Range<usize>)],
    codes: &[(Target, Cow<'_, Proc>)],
    graphs: &[Graph],
    layout: Layout,
    far: (&Far, &Long),
    ranged: ranges::Under<'_>,
) -> Result<BucketCount, Error> {
    let mut out = Vec::with_capacity(bucket.len());
    let mut max_slots = 0u32;
    for (ti, range) in bucket {
        let (t, code) = &codes[*ti];
        let mut pc =
            ProcCode::counting_under(code, &graphs[*ti], *t, layout, far, target_zs(*t, ranged));
        let mut blocks = Vec::with_capacity(range.len());
        for k in range.clone() {
            let e = pc.block(k)?;
            max_slots = max_slots.max(e.slots);
            blocks.push(CountedBlock::from_emitted(e));
        }
        out.push((*ti, blocks));
    }
    Ok((out, max_slots))
}

pub(crate) fn count_all_with(
    codes: &[(Target, Cow<'_, Proc>)],
    graphs: &[Graph],
    layout: Layout,
    far: (&Far, &Long),
    ranged: ranges::Under<'_>,
    workers_override: Option<usize>,
) -> Result<(Vec<Vec<CountedBlock>>, u32), Error> {
    let total_blocks: usize = graphs.iter().map(|g| g.order().len()).sum();
    let workers = effective_workers(total_blocks, workers_override);
    if workers <= 1 {
        let mut counted = Vec::with_capacity(codes.len());
        let mut max_slots = 0u32;
        for ((t, code), graph) in codes.iter().zip(graphs) {
            let mut pc =
                ProcCode::counting_under(code, graph, *t, layout, far, target_zs(*t, ranged));
            let nb = graph.order().len();
            let mut tb = Vec::with_capacity(nb);
            for k in 0..nb {
                let e = pc.block(k)?;
                max_slots = max_slots.max(e.slots);
                tb.push(CountedBlock::from_emitted(e));
            }
            counted.push(tb);
        }
        return Ok((counted, max_slots));
    }
    let buckets = partition_ranges(graphs, total_blocks, workers);
    let results = std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(buckets.len().saturating_sub(1));
        for bucket in &buckets[1..] {
            handles.push(s.spawn(recant_meter::carry(move || {
                count_bucket(bucket, codes, graphs, layout, far, ranged)
            })));
        }
        let first = count_bucket(&buckets[0], codes, graphs, layout, far, ranged);
        let mut out = Vec::with_capacity(buckets.len());
        out.push(first);
        for h in handles {
            out.push(h.join().expect("parallel count worker panicked"));
        }
        out
    });
    let mut counted: Vec<Vec<CountedBlock>> = graphs
        .iter()
        .map(|g| Vec::with_capacity(g.order().len()))
        .collect();
    let mut max_slots = 0u32;
    for r in results {
        let (parts, slots) = r?;
        max_slots = max_slots.max(slots);
        for (ti, blocks) in parts {
            counted[ti].extend(blocks);
        }
    }
    Ok((counted, max_slots))
}
