use crate::compile_par::{
    CountedBlock, count_all_with, emit_all_writing, emit_all_writing_with, target_zs,
};
use crate::emitted::Emitted;
use crate::far::{self, Far};
use crate::flow::{Graph, ProcCode};
use crate::long::{self, Long};
use crate::regs::{Layout, MAX_RESIDENT};
use crate::{Compiled, Error, Target, parks, ranges, scratch, zeros};
use recant_emu::asm::assemble;
use recant_mir::ir::{Instr, Link, Module, Proc};
use recant_mir::wf::Checked;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;

pub(crate) fn reached(m: &Module) -> Vec<(Target, Cow<'_, Proc>)> {
    let mut found = vec![Target::Main];
    let mut out = Vec::new();
    let mut k = 0;
    while let Some(&t) = found.get(k) {
        k += 1;
        let Some(code) = t.code(m) else {
            continue;
        };
        for c in crate::callees(&code) {
            if !found.contains(&c) {
                found.push(c);
            }
        }
        out.push((t, code));
    }
    out
}

fn check_grows_counted(
    counted: &[Vec<CountedBlock>],
    far: &Far,
    long: &Long,
) -> Result<(Far, Long, u32), Error> {
    let total_labels: usize = counted
        .iter()
        .flat_map(|tb| tb.iter())
        .map(|b| b.labels.len())
        .sum();
    let mut at: HashMap<&str, u32> = HashMap::with_capacity(total_labels);
    let mut off = 0u32;
    for tb in counted {
        for b in tb {
            for (l, o) in &b.labels {
                if at.insert(l.as_str(), off + *o).is_some() {
                    return Err(Error::TooFar {
                        msg: format!("label `{l}` defined twice"),
                    });
                }
            }
            off += b.len;
        }
    }
    let mut add_far = Far::new();
    let mut add_long = Long::new();
    for tb in counted {
        for b in tb {
            if !b.shorts.is_empty() {
                add_far.extend(far::grows(far, &b.shorts, |l| at.get(l).copied())?);
            }
            if !b.calls.is_empty() {
                add_long.extend(long::grows_with(long, &b.calls, |l| at.get(l).copied())?);
            }
        }
    }
    Ok((add_far, add_long, off))
}

fn converge_counted(
    codes: &[(Target, Cow<'_, Proc>)],
    graphs: &[Graph],
    layout: Layout,
    ranged: ranges::Under<'_>,
    mut counted: Vec<Vec<CountedBlock>>,
    mut far: Far,
    mut long: Long,
) -> Result<(Far, Long, u32), Error> {
    loop {
        let (add_far, add_long, total_len) = check_grows_counted(&counted, &far, &long)?;
        if add_far.is_empty() && add_long.is_empty() {
            return Ok((far, long, total_len));
        }
        far.extend(add_far);
        long.extend(add_long);
        for (((t, code), graph), tb) in codes.iter().zip(graphs).zip(&mut counted) {
            let mut pc = None;
            for (k, blk) in tb.iter_mut().enumerate() {
                if !blk.reads.hold(&far, &long) {
                    let emitter = pc.get_or_insert_with(|| {
                        ProcCode::counting_under(
                            code,
                            graph,
                            *t,
                            layout,
                            (&far, &long),
                            target_zs(*t, ranged),
                        )
                    });
                    *blk = CountedBlock::from_emitted(emitter.block(k)?);
                }
            }
        }
    }
}

fn emit_fast(
    codes: &[(Target, Cow<'_, Proc>)],
    graphs: &[Graph],
    layout: Layout,
    ranged: ranges::Under<'_>,
    workers: Option<usize>,
) -> Result<(Emitted, Long), Error> {
    let none = Far::new();
    let first = emit_all_writing_with(
        codes,
        graphs,
        layout,
        (&none, long::NONE),
        ranged,
        0,
        workers,
    )?;
    let (add_far, add_long) = long::check_grows_emitted(&first, &none, long::NONE)?;
    if add_far.is_empty() && add_long.is_empty() {
        return Ok((first, Long::new()));
    }
    let (counted, _) = count_all_with(
        codes,
        graphs,
        layout,
        (&add_far, &add_long),
        ranged,
        workers,
    )?;
    let (far, long, est_len) =
        converge_counted(codes, graphs, layout, ranged, counted, add_far, add_long)?;
    let out = emit_all_writing_with(
        codes,
        graphs,
        layout,
        (&far, &long),
        ranged,
        est_len,
        workers,
    )?;
    Ok((out, long))
}

pub(crate) fn compile_ranged(
    c: &Checked,
    msize: u32,
    zero: &[u32],
    forged: Option<(
        ranges::Ranged,
        Vec<Vec<ranges::ExprFact>>,
        Vec<ranges::Called>,
    )>,
) -> Result<Compiled, Error> {
    compile_ranged_with_workers(c, msize, zero, forged, None)
}

pub(crate) fn compile_ranged_with_workers(
    c: &Checked,
    msize: u32,
    zero: &[u32],
    forged: Option<(
        ranges::Ranged,
        Vec<Vec<ranges::ExprFact>>,
        Vec<ranges::Called>,
    )>,
    workers: Option<usize>,
) -> Result<Compiled, Error> {
    let m = c.module();
    let n = m.vars.len();
    let bits = zeros::bits(zero, n);
    let zero = zeros::normalize(zero, n);
    let zs = zeros::must_zero(&m.main, &zero);
    let codes = reached(m);
    let (found, expr_facts, called) = forged.unwrap_or_else(|| {
        let (main, ef) = ranges::facts_full(&m.main, &bits, &zs, msize);
        (main, ef, ranges::assertion::called(&codes, &bits, msize))
    });
    let unmasked = &found.1;
    let ranged = (&zs[..], &unmasked[..], &called[..]);
    let zs = &zs;
    let finish_compiled = |l: Layout, e: (Emitted, Long)| {
        let mut cancels = e.0.cancels.clone();
        cancels.sort_unstable();
        let (bits, (facts, unmasked)) = ranges::kept(&bits, &found);
        let expr_facts = match unmasked.is_empty() {
            true => Vec::new(),
            false => expr_facts.clone(),
        };
        let called = called.clone();
        finish_preheaded(l, e).map(|c| match l.is_spilled() || !unmasked.is_empty() {
            true => Compiled {
                zero: zero.clone(),
                zeros: zs.clone(),
                cancels,
                bits,
                facts,
                expr_facts,
                unmasked,
                called,
                ..c
            },
            false => Compiled { called, ..c },
        })
    };
    let parks = parks(m);
    let stops = msize > 0 || crate::has_mem_or_flag(m);
    let graphs: Vec<Graph> = codes
        .iter()
        .map(|(_, code)| Graph::of(code, stops))
        .collect();
    let mem = |l: Layout| Ok(l.with_memory(msize, parks)?.with_stops(stops));
    if let Ok(l) = Layout::registers(n) {
        let l = mem(l)?;
        match emit_fast(&codes, &graphs, l, ranged, workers) {
            Err(Error::TooManyTemporaries { .. }) => {}
            Err(e) => return Err(e),
            Ok(e) => return finish_compiled(l, e),
        }
        if let Some(l) = scratch::layout(m, msize) {
            let c = mem(l).and_then(|l| {
                emit_fast(&codes, &graphs, l, ranged, workers).and_then(|e| finish_compiled(l, e))
            });
            match c {
                Ok(c) if scratch::plain(&c.program) => return Ok(c),
                _ => {}
            }
        }
    }
    let total_blocks: usize = codes.iter().map(|(_, code)| code.blocks.len()).sum();
    let try_spilled = |min_res: usize| -> Result<Compiled, Error> {
        let first_l = mem(Layout::spilled_for_min(m, 0, min_res)?)?;
        let none = Far::new();
        if total_blocks <= 128 {
            let first = emit_all_writing_with(
                &codes,
                &graphs,
                first_l,
                (&none, long::NONE),
                ranged,
                0,
                workers,
            )?;
            let slots = first.slots;
            let l = first_l.with_slots(slots)?;
            let main_calls = codes.first().is_some_and(|(_, mc)| {
                mc.blocks
                    .iter()
                    .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })))
            });
            if !(slots > 0 && main_calls) {
                let (af, al) = long::check_grows_emitted(&first, &none, long::NONE)?;
                if af.is_empty() && al.is_empty() {
                    if slots == 0 {
                        return finish_compiled(l, (first, Long::new()));
                    }
                    let mut final_e = first;
                    let prefix_end = final_e
                        .text
                        .find("\n.mem ")
                        .and_then(|i| final_e.text[i + 1..].find('\n').map(|j| i + 1 + j + 1))
                        .unwrap_or(0);
                    let mut rebuilt = String::with_capacity(final_e.text.len() + 64);
                    let _ = writeln!(
                        rebuilt,
                        "; R-MIR compiled by recant-backend: {l}\n.mem {}",
                        l.mem_words()
                    );
                    rebuilt.push_str(&final_e.text[prefix_end..]);
                    final_e.text = rebuilt;
                    return finish_compiled(l, (final_e, Long::new()));
                }
            }
        }
        let (mut counted, slots) = count_all_with(
            &codes,
            &graphs,
            first_l,
            (&none, long::NONE),
            ranged,
            workers,
        )?;
        let l = first_l.with_slots(slots)?;
        if slots > 0
            && first_l.stack_start() == 0
            && let Some(((main_t, main_code), main_graph)) = codes.first().zip(graphs.first())
            && main_code
                .blocks
                .iter()
                .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })))
        {
            let mut pc = ProcCode::counting_under(
                main_code,
                main_graph,
                *main_t,
                l,
                (&none, long::NONE),
                target_zs(*main_t, ranged),
            );
            for (k, &bi) in main_graph.order().iter().enumerate() {
                let b = &main_code.blocks[bi];
                if matches!(b.head, Link::Ends(_)) || matches!(b.tail, Link::Ends(_)) {
                    counted[0][k] = CountedBlock::from_emitted(pc.block(k)?);
                }
            }
        }
        let (far, long, est_len) =
            converge_counted(&codes, &graphs, l, ranged, counted, Far::new(), Long::new())?;
        let out =
            emit_all_writing_with(&codes, &graphs, l, (&far, &long), ranged, est_len, workers)?;
        assert_eq!(out.slots, slots, "the frame changed the code");
        finish_compiled(l, (out, long))
    };
    let min_res = Layout::min_resident_for(n, msize);
    match try_spilled(min_res) {
        Err(Error::TooManyTemporaries { .. } | Error::TooMuchMemory { .. })
            if min_res < MAX_RESIDENT =>
        {
            try_spilled(MAX_RESIDENT)
        }
        res => res,
    }
}

pub(crate) fn compile_far(c: &Checked, msize: u32, far: &Far) -> Result<Compiled, Error> {
    let m = c.module();
    let stops = msize > 0 || crate::has_mem_or_flag(m);
    let l = Layout::registers(m.vars.len())?
        .with_memory(msize, parks(m))?
        .with_stops(stops);
    let codes = reached(m);
    let graphs: Vec<Graph> = codes
        .iter()
        .map(|(_, code)| Graph::of(code, stops))
        .collect();
    let e = emit_all_writing(&codes, &graphs, l, (far, long::NONE), (&[], &[], &[]), 0)?;
    finish_preheaded(l, (e, Long::new()))
}

fn finish_preheaded(layout: Layout, (e, long): (Emitted, Long)) -> Result<Compiled, Error> {
    let asm = e.text;
    let too_far = |msg: String| Error::TooFar { msg };
    let program = assemble(&asm).map_err(|e| too_far(e.to_string()))?;
    recant_meter::charge(recant_meter::Unit::Compile, program.lines.len() as u64);
    for (to, from) in e.links {
        let at = |l: &str| program.labels.get(l).map(|&i| i64::from(i));
        let (Some(a), Some(b)) = (at(&to), at(&from)) else {
            return Err(too_far(format!("no label {to} or {from}")));
        };
        if i16::try_from(a - b).is_err() {
            return Err(too_far(format!("`ADDI r31, {to} - {from}` is {}", a - b)));
        }
    }
    long::check(&long, &e.calls, &program.labels)?;
    Ok(Compiled {
        asm,
        program,
        layout,
        steps: e.steps,
        flows: e.flows,
        blocks: e.blocks,
        zero: Vec::new(),
        zeros: Vec::new(),
        cancels: Vec::new(),
        bits: Vec::new(),
        facts: Vec::new(),
        expr_facts: Vec::new(),
        unmasked: Vec::new(),
        called: Vec::new(),
    })
}
