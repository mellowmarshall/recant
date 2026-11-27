//! Single-source C99 golden-table parser and wrapped expected-store builder
//! shared by `crates/recant-lift/tests/support/clang_c99_mem.rs` and
//! `crates/recant-engine/tests/engine/map_mem_c99.rs`.

use recant_lift::divide_bound::mask as width_mask;
use recant_lift::{Contract, Lifted};

pub type GoldenRow = (String, Vec<u32>, Vec<u32>, Vec<u32>, Vec<u32>);

pub fn parse_words(s: &str) -> Vec<u32> {
    if s == "-" {
        Vec::new()
    } else {
        s.split(',')
            .map(|w| u32::from_str_radix(w, 16).expect("hex word"))
            .collect()
    }
}

pub fn parse_golden(tsv: &str) -> Vec<GoldenRow> {
    tsv.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let mut p = line.split('\t');
            (
                p.next().expect("name").to_string(),
                parse_words(p.next().expect("args")),
                parse_words(p.next().expect("mem")),
                parse_words(p.next().expect("rets")),
                parse_words(p.next().expect("stored")),
            )
        })
        .collect()
}

/// Build the wrapped `(start, expect)` store+memory vectors for lifted kernel
/// `l` on `(args, mem, rets, stored)`, checking `msize`, stored-word widths,
/// stored-word count, and scalar return count.
pub fn wrapped_start_and_expect(
    l: &Lifted,
    name: &str,
    args: &[u32],
    mem: &[u32],
    rets: &[u32],
    stored: &[u32],
) -> (Vec<u32>, Vec<u32>) {
    let w = l
        .memory
        .as_ref()
        .unwrap_or_else(|| panic!("{name}: expected wrapped data memory"));
    assert_eq!(mem.len() as u32, w.msize(), "{name}: msize");
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let vars = w.module.vars.len();
    let mut expect = match l.contract {
        Contract::Copy => {
            let mut e = start.clone();
            for (word, x) in w.memory.words.iter().zip(&w.inputs) {
                e[*x] = mem[w.memory.address(word) as usize];
            }
            e
        }
        Contract::Consume => {
            let mut e = vec![0; vars];
            e.extend_from_slice(mem);
            e
        }
    };
    let mut k = 0;
    for word in &w.memory.words {
        if word.stored {
            let v = stored[k];
            let m = width_mask(word.width) as u32;
            assert_eq!(
                v,
                v & m,
                "{name}: stored word {k} outside {}-bit width",
                word.width
            );
            expect[vars + w.memory.address(word) as usize] = v;
            k += 1;
        }
    }
    assert_eq!(k, stored.len(), "{name}: stored count");
    assert_eq!(
        l.outputs.len() - stored.len(),
        rets.len(),
        "{name}: scalar return count"
    );
    for (j, r) in rets.iter().enumerate() {
        expect[l.outputs[j]] = *r & (width_mask(l.out_widths[j]) as u32);
    }
    (start, expect)
}
