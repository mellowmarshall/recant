use crate::xcorr_direct_ir::{
    edit, host_wide_slice, outer_counter, standalone, standalone_dbg2, symbol, whole, whole_dbg2,
};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::{interp, ir::Dir};
use recant_workloads::xcorr::{direct, direct_into};

const SMALL: [(&str, u32); 3] = [("x.0", 3), ("y.0", 2), ("out.0", 4)];
const BASELINE: [(&str, u32); 3] = [("x.0", 32), ("y.0", 16), ("out.0", 47)];
const LOOP_NEAR: [(&str, u32); 3] = [("x.0", 64), ("y.0", 32), ("out.0", 95)];

struct Lcg(u64);

impl Lcg {
    fn word(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    fn below(&mut self, n: usize) -> usize {
        self.word() as usize % n
    }

    fn sample(&mut self) -> i16 {
        match self.word() % 8 {
            0 => i16::MIN,
            1 => i16::MAX,
            _ => self.word() as i16,
        }
    }

    fn samples(&mut self, n: usize) -> Vec<i16> {
        (0..n).map(|_| self.sample()).collect()
    }
}

fn lift(ir: &str, caps: &[(&str, u32)]) -> Lifted {
    recant_lift::lift_with(ir, &symbol(ir), caps)
        .unwrap_or_else(|e| panic!("xcorr::direct_into: {e}"))
}

fn junk_i64(k: usize) -> i64 {
    let lo = 0x5A17_1234u32.wrapping_mul(k as u32 + 3) ^ 0x8000_0001;
    let hi = 0xC3E1_7777u32.wrapping_mul(k as u32 + 7) ^ 0x1357_9BDF;
    (u64::from(lo) | (u64::from(hi) << 32)) as i64
}

fn run_case(l: &Lifted, x: &[i16], y: &[i16], out_len: usize) {
    let w = l.memory.as_ref().expect("wrapped xcorr memory");
    let c = recant_mir::wf::check(&w.module).expect("well-formed R-MIR");
    let p = recant_backend::compile_mem(&c, w.msize()).expect("PISA-T");
    let vars = w.module.vars.len();
    let [xa, ya, oa] = &w.memory.arrays[..] else {
        panic!("three slice arrays");
    };
    let out_cap = oa.len() as usize / 2;
    assert_eq!(oa.len() as usize, out_cap * 2);
    let budget = xa.len().max(ya.len()).max(oa.len());
    let mut start = w.store(l, &[x.len() as u32, y.len() as u32, out_len as u32]);
    start.resize(vars + w.msize() as usize, 0);
    for (a, v) in [(xa, x), (ya, y)] {
        for (k, &s) in v.iter().enumerate() {
            start[vars + a.base as usize + k] = u32::from(s as u16);
        }
    }
    let mut out: Vec<i64> = (0..out_cap).map(junk_i64).collect();
    for (k, &v) in out.iter().enumerate() {
        let bits = v as u64;
        start[vars + oa.base as usize + 2 * k] = bits as u32;
        start[vars + oa.base as usize + 2 * k + 1] = (bits >> 32) as u32;
    }
    let shadow = oa.shadow.expect("a written slice has a shadow") as usize;
    for region in [Some(shadow), oa.history.map(|h| h as usize)]
        .into_iter()
        .flatten()
    {
        for k in 0..oa.len() as usize {
            start[vars + region + k] = 0x2468_ACE1u32.wrapping_add((region + k) as u32);
        }
    }
    let mut end = start.clone();
    direct_into(x, y, &mut out[..out_len]);
    for (k, &v) in out.iter().enumerate() {
        let bits = v as u64;
        end[vars + oa.base as usize + 2 * k] = bits as u32;
        end[vars + oa.base as usize + 2 * k + 1] = (bits >> 32) as u32;
    }
    for (word, &slot) in w.memory.words.iter().zip(&w.inputs) {
        end[slot] = start[vars + w.memory.address(word) as usize];
    }
    let what = format!("x {}, y {}, out {out_len}", x.len(), y.len());
    assert_eq!(
        interp::run(&c, Dir::Forward, l.fuel(), budget, &start),
        Ok(end.clone()),
        "{what}"
    );
    assert_eq!(
        interp::run(&c, Dir::Backward, l.fuel(), budget, &end),
        Ok(start.clone()),
        "{what}"
    );
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match p.run(p.load(from, dir), 30_000_000) {
            Outcome::Done(got) => assert_eq!(&got, to, "{what}, {dir:?}"),
            outcome => panic!("{what}, {dir:?}: {outcome:?}"),
        }
    }
    if !x.is_empty() && !y.is_empty() && out_len >= x.len() + y.len() - 1 {
        assert_eq!(&out[..x.len() + y.len() - 1], direct(x, y).values, "{what}");
    }
}

fn looped(ir: &str) -> Lifted {
    let l = lift(ir, &BASELINE);
    assert_eq!(l.unrolled.len(), 1, "only the inner loop is unrolled");
    assert_eq!(l.unrolled[0].times, 16);
    assert_eq!(
        l.headers.iter().filter(|h| h.iteration.is_none()).count(),
        1
    );
    let w = l.memory.as_ref().expect("wrapped xcorr memory");
    let oa = &w.memory.arrays[2];
    assert_eq!(oa.len(), 94);
    assert_eq!(oa.width, 32);
    assert_eq!(oa.history, Some(oa.shadow.expect("shadow") + oa.len()));
    l
}

#[test]
fn xcorr_direct_into_small_profile_runs_in_both_directions() {
    let l = lift(whole(), &SMALL);
    assert_eq!(l.slices.len(), 3);
    let cases: [(&[i16], &[i16], usize); 6] = [
        (&[1, 2, 3], &[1, 1], 4),
        (&[i16::MIN, i16::MIN, i16::MIN], &[i16::MIN, i16::MIN], 4),
        (&[i16::MAX, i16::MIN], &[i16::MIN, i16::MAX], 3),
        (&[7], &[-9], 1),
        (&[], &[1, 2], 4),
        (&[1, 2], &[], 2),
    ];
    for (x, y, out_len) in cases {
        run_case(&l, x, y, out_len);
    }
}

#[test]
fn xcorr_direct_into_lifts_as_a_loop_across_profiles_and_handles_wide_i64() {
    for ir in [whole(), whole_dbg2(), standalone(), standalone_dbg2()] {
        let l = looped(ir);
        run_case(&l, &[i16::MIN; 32], &[i16::MIN; 16], 47);
        run_case(&l, &[i16::MAX; 32], &[i16::MIN; 16], 47);
    }
    let l = looped(whole());
    let mut rng = Lcg(2223);
    let mut cases = vec![
        (32, 16, 47),
        (32, 16, 20),
        (16, 16, 31),
        (5, 16, 20),
        (1, 1, 1),
        (0, 16, 47),
        (32, 0, 47),
        (32, 16, 0),
    ];
    cases.extend((0..10).map(|_| (rng.below(33), rng.below(17), rng.below(48))));
    for (nx, ny, out_len) in cases {
        let (x, y) = (rng.samples(nx), rng.samples(ny));
        run_case(&l, &x, &y, out_len);
    }
}

#[test]
fn xcorr_direct_into_refuses_near_misses_by_name() {
    let ir = whole();
    let (_, next) = outer_counter(ir);
    let out_param = "%out.0, i32 noundef range(i32 0, 268435456)";
    let readonly = edit(ir, out_param, |line| {
        line.replacen("nonnull writeonly align 8", "nonnull readonly align 8", 1)
    });
    let wrong_range = edit(ir, out_param, |line| {
        line.replacen("range(i32 0, 268435456)", "range(i32 0, 134217728)", 1)
    });
    let range_four = edit(ir, out_param, |line| {
        line.replacen("range(i32 0, 268435456)", "range(i32 0, 536870912)", 1)
    });
    let narrow_store = edit(ir, "store i64 ", |line| {
        let (lhs, rhs) = line.split_once(", ptr ").expect("store");
        let val = lhs.trim_start().strip_prefix("store ").expect("store val");
        format!("  %trunc.bad = trunc {val} to i32\n  store i32 %trunc.bad, ptr {rhs}")
    });
    let by_two = edit(ir, &format!("{next} = add nuw nsw i32 "), |line| {
        line.replacen(", 1", ", 2", 1)
    });
    for (bad, caps, want) in [
        (&readonly, &BASELINE[..], "a slice parameter `%out.0`"),
        (
            &wrong_range,
            &BASELINE[..],
            "a mutable slice parameter `%out.0`",
        ),
        (&range_four, &BASELINE[..], "a pointer into `%out.0`"),
        (&narrow_store, &BASELINE[..], "a pointer into `%out.0`"),
        (
            &by_two,
            &LOOP_NEAR[..],
            "no 32-bit counter from a constant by 1",
        ),
    ] {
        let err = match recant_lift::lift_with(bad, &symbol(bad), caps) {
            Err(e) => e.to_string(),
            Ok(l) => panic!(
                "expected refusal `{want}`, got Ok(unrolled={}, stats={:?})",
                l.unrolled.len(),
                l.stats
            ),
        };
        assert!(err.contains(want), "expected `{want}`, got: {err}");
    }
    let host_err = recant_lift::lift_with(host_wide_slice(), "write_wide", &[("out.0", 4)])
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(
        host_err.contains("a mutable slice parameter `%out.0`"),
        "{host_err}"
    );
}
