#![doc = "Live R-MIR and PISA-T emulator parity for statically disjoint same-array indexed borrows (#1971)."]

use recant_backend::{compile_mem, exec::Outcome as EmuOutcome};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::{
    interp::{self, Stop},
    ir::Dir as MirDir,
    lower::lower_contracted,
    park, wf,
};

struct ProgramHarness {
    parsed: recant_ast::contracts::Contracted,
    msize: u32,
}

impl ProgramHarness {
    fn new(src: &str) -> Self {
        let parsed = recant_syntax::contracts::parse(src)
            .unwrap_or_else(|ds| panic!("parse failed:\n{src}\n{ds:#?}"));
        let msize = parsed
            .arrays
            .iter()
            .map(|r| r.base + r.len)
            .max()
            .unwrap_or(0);
        Self { parsed, msize }
    }

    fn zero_store(&self) -> Vec<u32> {
        vec![0u32; self.parsed.program.vars.len() + self.msize as usize]
    }

    fn set_var(&self, store: &mut [u32], name: &str, value: u32) {
        let idx = self
            .parsed
            .program
            .vars
            .iter()
            .position(|v| v.text == name)
            .unwrap_or_else(|| panic!("missing var `{name}`"));
        store[idx] = value;
    }

    fn array_slice<'a>(&self, store: &'a [u32], name: &str) -> &'a [u32] {
        let region = self
            .parsed
            .arrays
            .iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("missing array `{name}`"));
        let start = self.parsed.program.vars.len() + region.base as usize;
        &store[start..start + region.len as usize]
    }

    fn array_slice_mut<'a>(&self, store: &'a mut [u32], name: &str) -> &'a mut [u32] {
        let region = self
            .parsed
            .arrays
            .iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("missing array `{name}`"));
        let start = self.parsed.program.vars.len() + region.base as usize;
        &mut store[start..start + region.len as usize]
    }

    fn run_parity(&self, start: &[u32]) -> Vec<u32> {
        let base = lower_contracted(&self.parsed).expect("lower").0;
        let opt = recant_opt::pipeline::optimize_under(&base, &[]).0;
        let mut expected: Option<Vec<u32>> = None;
        for (label, module) in [("unopt", base), ("opt", opt)] {
            let checked = wf::check(&module).unwrap_or_else(|e| panic!("{label} wf: {e:?}"));
            park::check(&checked).unwrap_or_else(|e| panic!("{label} park: {e:?}"));
            let mir_end = interp::run(&checked, MirDir::Forward, 200_000, 200_000, start)
                .unwrap_or_else(|e| panic!("{label} mir forward: {e:?}"));
            let mir_back = interp::run(&checked, MirDir::Backward, 200_000, 200_000, &mir_end)
                .unwrap_or_else(|e| panic!("{label} mir backward: {e:?}"));
            assert_eq!(mir_back, start, "{label} mir backward mismatch");

            let compiled = compile_mem(&checked, self.msize)
                .unwrap_or_else(|e| panic!("{label} compile_mem: {e:?}"));
            let EmuOutcome::Done(emu_end) =
                compiled.run(compiled.load(start, EmuDir::Forward), 20_000_000)
            else {
                panic!("{label} emu forward did not finish");
            };
            assert_eq!(emu_end, mir_end, "{label} emu vs mir forward mismatch");
            let EmuOutcome::Done(emu_back) =
                compiled.run(compiled.load(&emu_end, EmuDir::Backward), 20_000_000)
            else {
                panic!("{label} emu backward did not finish");
            };
            assert_eq!(emu_back, start, "{label} emu backward mismatch");

            if let Some(prev) = &expected {
                assert_eq!(prev, &mir_end, "{label} diverged from unopt");
            } else {
                expected = Some(mir_end);
            }
        }
        expected.expect("at least one run")
    }

    fn assert_oob_stop(&self, start: &[u32]) {
        let base = lower_contracted(&self.parsed).expect("lower").0;
        let opt = recant_opt::pipeline::optimize_under(&base, &[]).0;
        for (label, module) in [("unopt", base), ("opt", opt)] {
            let checked = wf::check(&module).unwrap_or_else(|e| panic!("{label} wf: {e:?}"));
            park::check(&checked).unwrap_or_else(|e| panic!("{label} park: {e:?}"));
            let compiled = compile_mem(&checked, self.msize)
                .unwrap_or_else(|e| panic!("{label} compile_mem: {e:?}"));
            for (mir_dir, emu_dir) in [
                (MirDir::Forward, EmuDir::Forward),
                (MirDir::Backward, EmuDir::Backward),
            ] {
                assert_eq!(
                    interp::run(&checked, mir_dir, 200_000, 200_000, start),
                    Err(Stop::Assert),
                    "{label} mir {mir_dir:?} expected SAssert"
                );
                let EmuOutcome::Assert(_) = compiled.run(compiled.load(start, emu_dir), 20_000_000)
                else {
                    panic!("{label} emu {emu_dir:?} expected SAssert");
                };
            }
        }
    }
}

fn qr_step(a: &mut u32, b: &mut u32, c: &mut u32, d: &mut u32) {
    *a = a.wrapping_add(*b);
    *d ^= *a;
    *d = d.rotate_left(16);
    *c = c.wrapping_add(*d);
    *b ^= *c;
    *b = b.rotate_left(12);
    *a = a.wrapping_add(*b);
    *d ^= *a;
    *d = d.rotate_left(8);
    *c = c.wrapping_add(*d);
    *b ^= *c;
    *b = b.rotate_left(7);
}

#[test]
fn chacha_column_mix_haar_lift_and_mixed_borrows_match_in_both_engines() {
    let src = r#"edition "2027"
state: [u32; 16]
chk: [u32; 16]
arr: [u32; 8]
arr_chk: [u32; 8]
fn qr(a: &mut u32, b: &mut u32, c: &mut u32, d: &mut u32) {
  a += b; d ^= a; d rotl= 16
  c += d; b ^= c; b rotl= 12
  a += b; d ^= a; d rotl= 8
  c += d; b ^= c; b rotl= 7
}
fn haar_pair(even: &mut u32, odd: &mut u32) {
  odd -= even
  even += odd >> 1
}
fn add_ref(dst: &mut u32, src: &u32) {
  dst += src
}
fn main() {
  cant qr(&mut state[0], &mut state[4], &mut state[8], &mut state[12])
  for c in 1..4 {
    cant qr(&mut state[c], &mut state[4 + c], &mut state[8 + c], &mut state[12 + c])
  }
  for c in 0..4 {
    cant qr(&mut chk[c], &mut chk[4 + c], &mut chk[8 + c], &mut chk[12 + c])
    recant qr(&mut chk[c], &mut chk[4 + c], &mut chk[8 + c], &mut chk[12 + c])
  }
  for k in 0..4 {
    cant haar_pair(&mut arr[2 * k], &mut arr[2 * k + 1])
    cant haar_pair(&mut arr_chk[k << 1], &mut arr_chk[(k << 1) + 1])
    recant haar_pair(&mut arr_chk[k << 1], &mut arr_chk[(k << 1) + 1])
  }
  for i in 0..7 {
    cant add_ref(&mut arr[i], &arr[i + 1])
  }
}
"#;
    let h = ProgramHarness::new(src);
    let mut start = h.zero_store();
    let init_state: [u32; 16] = std::array::from_fn(|i| 0x1020_3040u32.wrapping_add(i as u32 * 97));
    let init_arr: [u32; 8] = [10, 14, 21, 35, 100, 60, 7, 19];
    h.array_slice_mut(&mut start, "state")
        .copy_from_slice(&init_state);
    h.array_slice_mut(&mut start, "chk")
        .copy_from_slice(&init_state);
    h.array_slice_mut(&mut start, "arr")
        .copy_from_slice(&init_arr);
    h.array_slice_mut(&mut start, "arr_chk")
        .copy_from_slice(&init_arr);

    let end = h.run_parity(&start);

    let mut want_state = init_state;
    for c in 0..4 {
        let (mut a, mut b, mut cc, mut d) = (
            want_state[c],
            want_state[4 + c],
            want_state[8 + c],
            want_state[12 + c],
        );
        qr_step(&mut a, &mut b, &mut cc, &mut d);
        want_state[c] = a;
        want_state[4 + c] = b;
        want_state[8 + c] = cc;
        want_state[12 + c] = d;
    }
    let mut want_arr = init_arr;
    for k in 0..4 {
        let odd = want_arr[2 * k + 1].wrapping_sub(want_arr[2 * k]);
        let even = want_arr[2 * k].wrapping_add(odd >> 1);
        want_arr[2 * k] = even;
        want_arr[2 * k + 1] = odd;
    }
    for i in 0..7 {
        want_arr[i] = want_arr[i].wrapping_add(want_arr[i + 1]);
    }
    assert_eq!(h.array_slice(&end, "state"), &want_state);
    assert_eq!(h.array_slice(&end, "chk"), &init_state);
    assert_eq!(h.array_slice(&end, "arr"), &want_arr);
    assert_eq!(h.array_slice(&end, "arr_chk"), &init_arr);
}

#[test]
fn xor_butterfly_parity_known_bits_and_multidim_match_in_both_engines() {
    let src = r#"edition "2027"
buf: [u32; 8]
pal: [u32; 8]
mat: [[u32; 4]; 3]
i: u32
j: u32
fn butterfly(x: &mut u32, y: &mut u32) {
  x += y
  y ^= x
}
fn swap_u32(x: &mut u32, y: &mut u32) {
  x <=> y
}
fn main() {
  cant butterfly(&mut buf[i], &mut buf[i ^ 1])
  cant butterfly(&mut buf[2 * i], &mut buf[2 * j + 1])
  cant butterfly(&mut buf[(i << 1) | 1], &mut buf[4 * j + 2])
  for k in 0..4 {
    cant swap_u32(&mut pal[k], &mut pal[7 - k])
  }
  for r in 0..3 {
    cant butterfly(&mut mat[r][0], &mut mat[r][1])
  }
  for c in 0..4 {
    cant butterfly(&mut mat[0][c], &mut mat[1][c])
  }
  for r in 0..2 {
    for c in 0..4 {
      cant butterfly(&mut mat[r][c], &mut mat[r + 1][c])
    }
  }
}
"#;
    let h = ProgramHarness::new(src);
    let mut start = h.zero_store();
    let init_buf: [u32; 8] = [3, 5, 7, 11, 13, 17, 19, 23];
    let init_pal: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
    let init_mat: [u32; 12] = std::array::from_fn(|k| (k as u32 + 1) * 3);
    h.set_var(&mut start, "i", 2);
    h.set_var(&mut start, "j", 1);
    h.array_slice_mut(&mut start, "buf")
        .copy_from_slice(&init_buf);
    h.array_slice_mut(&mut start, "pal")
        .copy_from_slice(&init_pal);
    h.array_slice_mut(&mut start, "mat")
        .copy_from_slice(&init_mat);

    let end = h.run_parity(&start);

    let bfly = |a: &mut [u32], x: usize, y: usize| {
        a[x] = a[x].wrapping_add(a[y]);
        a[y] ^= a[x];
    };
    let mut want_buf = init_buf;
    bfly(&mut want_buf, 2, 3);
    bfly(&mut want_buf, 4, 3);
    bfly(&mut want_buf, 5, 6);
    let want_pal = [8, 7, 6, 5, 4, 3, 2, 1];
    let mut want_mat = init_mat;
    for r in 0..3 {
        bfly(&mut want_mat, r * 4, r * 4 + 1);
    }
    for c in 0..4 {
        bfly(&mut want_mat, c, 4 + c);
    }
    for r in 0..2 {
        for c in 0..4 {
            bfly(&mut want_mat, r * 4 + c, (r + 1) * 4 + c);
        }
    }
    assert_eq!(h.array_slice(&end, "buf"), &want_buf);
    assert_eq!(h.array_slice(&end, "pal"), &want_pal);
    assert_eq!(h.array_slice(&end, "mat"), &want_mat);
}

#[test]
fn wide64_record_arrays_and_indexed_methods_match_in_both_engines() {
    let src = r#"edition "2027"
struct Point { x: u32, y: u32 }
w: [u64; 4]
sw: [i64; 4]
pts: [Point; 4]
pts_chk: [Point; 4]
impl Point {
  fn mix(&mut self, other: &Point) {
    self.x += other.y
    self.y ^= other.x
  }
}
fn mix64(a: &mut u64, b: &mut u64) {
  a += b
  b ^= a
}
fn add_ref64(dst: &mut u64, src: &u64) {
  dst += src
}
fn add_i64(a: &mut i64, b: &mut i64) {
  a += b
}
fn swap_pt(p: &mut Point, q: &mut Point) {
  p <=> q
}
fn add_u32(a: &mut u32, b: &mut u32) {
  a += b
}
fn field_plus_pt(x: &mut u32, p: &mut Point) {
  x += p.y
  p.x += x
}
fn main() {
  cant mix64(&mut w[0], &mut w[1])
  for i in 0..3 {
    cant mix64(&mut w[i], &mut w[i + 1])
  }
  cant add_ref64(&mut w[2], &w[2 ^ 1])
  cant add_i64(&mut sw[0], &mut sw[1])
  cant add_i64(&mut sw[2], &mut sw[3])
  cant swap_pt(&mut pts[0], &mut pts[1])
  cant add_u32(&mut pts[0].x, &mut pts[1].x)
  cant add_u32(&mut pts[0].x, &mut pts[0].y)
  cant field_plus_pt(&mut pts[0].x, &mut pts[1])
  cant pts[2].mix(&pts[3])
  cant pts_chk[0].mix(&pts_chk[1])
  recant pts_chk[0].mix(&pts_chk[1])
}
"#;
    let h = ProgramHarness::new(src);
    let mut start = h.zero_store();
    let init_w: [u64; 4] = [
        0x0123_4567_89ab_cdef,
        0x1111_2222_3333_4444,
        0xfedc_ba98_7654_3210,
        0x8000_0000_0000_0001,
    ];
    let init_sw: [i64; 4] = [-5_000_000_000, 1_234_567_890, -1, 4_294_967_297];
    let init_x: [u32; 4] = [10, 20, 30, 40];
    let init_y: [u32; 4] = [3, 5, 7, 11];
    let pack64 = |vals: &[u64]| -> Vec<u32> {
        vals.iter()
            .flat_map(|&v| [v as u32, (v >> 32) as u32])
            .collect()
    };
    let pack_i64 = |vals: &[i64]| -> Vec<u32> {
        vals.iter()
            .flat_map(|&v| [v as u32, ((v as u64) >> 32) as u32])
            .collect()
    };
    h.array_slice_mut(&mut start, "w")
        .copy_from_slice(&pack64(&init_w));
    h.array_slice_mut(&mut start, "sw")
        .copy_from_slice(&pack_i64(&init_sw));
    h.array_slice_mut(&mut start, "pts__x")
        .copy_from_slice(&init_x);
    h.array_slice_mut(&mut start, "pts__y")
        .copy_from_slice(&init_y);
    h.array_slice_mut(&mut start, "pts_chk__x")
        .copy_from_slice(&init_x);
    h.array_slice_mut(&mut start, "pts_chk__y")
        .copy_from_slice(&init_y);

    let end = h.run_parity(&start);

    let mut want_w = init_w;
    let mix = |arr: &mut [u64], a: usize, b: usize| {
        arr[a] = arr[a].wrapping_add(arr[b]);
        arr[b] ^= arr[a];
    };
    mix(&mut want_w, 0, 1);
    for i in 0..3 {
        mix(&mut want_w, i, i + 1);
    }
    want_w[2] = want_w[2].wrapping_add(want_w[3]);
    let want_sw = [
        init_sw[0].wrapping_add(init_sw[1]),
        init_sw[1],
        init_sw[2].wrapping_add(init_sw[3]),
        init_sw[3],
    ];
    let mut want_x = init_x;
    let mut want_y = init_y;
    want_x.swap(0, 1);
    want_y.swap(0, 1);
    want_x[0] = want_x[0].wrapping_add(want_x[1]);
    want_x[0] = want_x[0].wrapping_add(want_y[0]);
    want_x[0] = want_x[0].wrapping_add(want_y[1]);
    want_x[1] = want_x[1].wrapping_add(want_x[0]);
    want_x[2] = want_x[2].wrapping_add(want_y[3]);
    want_y[2] ^= want_x[3];

    assert_eq!(h.array_slice(&end, "w"), pack64(&want_w).as_slice());
    assert_eq!(h.array_slice(&end, "sw"), pack_i64(&want_sw).as_slice());
    assert_eq!(h.array_slice(&end, "pts__x"), &want_x);
    assert_eq!(h.array_slice(&end, "pts__y"), &want_y);
    assert_eq!(h.array_slice(&end, "pts_chk__x"), &init_x);
    assert_eq!(h.array_slice(&end, "pts_chk__y"), &init_y);
}

#[test]
fn disjoint_oob_and_wide64_wrap_indices_stop_cleanly_without_aliasing() {
    let oob_u32 = r#"edition "2027"
a: [u32; 4]
i: u32
fn mm(x: &mut u32, y: &mut u32) { x += y }
fn main() {
  cant mm(&mut a[i], &mut a[i + 1])
}
"#;
    let h1 = ProgramHarness::new(oob_u32);
    let mut s1 = h1.zero_store();
    h1.set_var(&mut s1, "i", 3);
    h1.array_slice_mut(&mut s1, "a")
        .copy_from_slice(&[1, 2, 3, 4]);
    h1.assert_oob_stop(&s1);

    let oob_u64_wrap = r#"edition "2027"
w: [u64; 4]
fn mm64(x: &mut u64, y: &mut u64) { x += y }
fn main() {
  cant mm64(&mut w[0], &mut w[2147483648])
}
"#;
    let h2 = ProgramHarness::new(oob_u64_wrap);
    let mut s2 = h2.zero_store();
    h2.array_slice_mut(&mut s2, "w")
        .copy_from_slice(&[11, 22, 33, 44, 55, 66, 77, 88]);
    h2.assert_oob_stop(&s2);
}
