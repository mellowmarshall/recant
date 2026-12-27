use crate::cgen_helpers::width;
use crate::selfhost::Stage1;
#[cfg(feature = "opt-in")]
use crate::selfhost::root;
#[cfg(feature = "opt-in")]
use crate::selfhost_budget::refused_at_hash;
#[cfg(feature = "opt-in")]
use crate::selfhost_cgen::{accept_all, refuse_all};
use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, emitted_with, exec, native};
#[cfg(feature = "opt-in")]
use crate::selfhost_params::{first_diagnostic, refused_at};
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;

#[cfg(feature = "opt-in")]
const E: &str = "edition \"2027\"\n";
#[cfg(feature = "opt-in")]
const BASE_P: &str = "struct P { x: u32, y: u32 }\ntype Alias = P\np: Alias\nn: u32\na: [u32; 2]\n";

fn mir_nvars(path: &std::path::Path) -> usize {
    let r = recant(&["mir".as_ref(), path.as_os_str()]);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    let first = r.out.lines().next().expect("vars line");
    assert!(first.starts_with("vars "), "{first}");
    first.split_whitespace().count() - 1
}

fn c_nvars(c: &str) -> usize {
    let line = c
        .lines()
        .find(|l| l.starts_with("#define RC_NVARS "))
        .expect("RC_NVARS");
    line.strip_prefix("#define RC_NVARS ((size_t)")
        .expect("RC_NVARS format")
        .strip_suffix(')')
        .expect("RC_NVARS end")
        .parse()
        .expect("nvars usize")
}

pub(crate) fn run_parity(src: &str, mem: usize, stores: &[(&[u32], &[u32])]) {
    run_parity_core(None, src, mem, stores);
}

pub(crate) fn run_parity_with(s1: &Stage1, src: &str, mem: usize, stores: &[(&[u32], &[u32])]) {
    run_parity_core(Some(s1), src, mem, stores);
}

fn run_parity_core(s1: Option<&Stage1>, src: &str, mem: usize, stores: &[(&[u32], &[u32])]) {
    let f = Temp::with("selfhost_impl.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let want_nvars = mir_nvars(f.path());
    let part = match s1 {
        Some(s1) => emitted_with(s1, f.path()),
        None => emitted(f.path()),
    }
    .unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    assert_eq!(c_nvars(&part), want_nvars, "RC_NVARS mismatch:\n{src}");
    assert_eq!(width(&part), want_nvars + mem, "memory mismatch:\n{src}");
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    for (vars, words) in stores {
        let mut s = vars.to_vec();
        s.resize(want_nvars, 0);
        s.extend_from_slice(words);
        s.resize(want_nvars + mem, 0);
        let c = csv(&s);
        let got = exec(n.bin.path(), &["--store", &c]);
        let want = rust_run(path, &c, false);
        assert_eq!(got, (Some(0), want.clone()), "{src}\nstore={c}");
        let end = want.replace("] m [", ",").replace(['[', ']', ' '], "");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        let want_back = rust_run(path, &end, true);
        assert_eq!(back, (Some(0), want_back), "{src}\nend={end}");
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_on_spec_impl_methods_deny_and_round_trip() {
    let file = root().join("spec/lang/ed2027/impl_methods.rc");
    let src = std::fs::read_to_string(&file).expect("read impl_methods.rc");
    refused_at_hash(std::slice::from_ref(&src), Exit::Diagnostics);

    let budgeted = src.replacen(
        "#[deny(thermodynamic_loss)]",
        "#[budget(erased_bits <= 0, data <= 1)]",
        1,
    );
    assert_ne!(budgeted, src, "expected deny attribute in impl_methods.rc");
    run_parity(
        &budgeted,
        0,
        &[(&[0, 0, 0, 0, 0, 0], &[]), (&[4, 2, 1, 9, 3, 0], &[])],
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_impl_receivers_enums_self_aliases_and_recursion_round_trip() {
    let combined = r#"edition "2027"
struct Point { x: u32, y: u32 }
struct Bag { impl: u32, bump: u32 }
enum Mode { Idle, Add(u32) }
type P = Point
type M = Mode
p: P
q: P
bag: Bag
mode: M
secret sp: Point
secret sm: Mode
secret sout: u32
out: u32
rem: u32

impl Point {}

impl Point {
  fn add_self(&mut self, other: &Self) {
    self.x += other.x
    self.y ^= other.y
  }
  fn observe(&self, dst: &mut u32) {
    dst += self.x + self.y
  }
  fn bare(self, d: &u32) {
    self.x += d
  }
  fn countdown(&mut self, n: &mut u32) {
    if n != 0 {
      self.x += n
      n -= 1
      cant self.countdown(&mut n)
      n += 1
    } fi n != 0
  }
  fn sec_r(secret &self, secret dst: &mut u32) {
    dst ^= self.x
  }
  fn sec_m(secret &mut self, secret d: &u32) {
    self.x += d
  }
  fn sec_b(secret self, secret d: &u32) {
    self.y ^= d
  }
  fn ref_s(&secret self, secret dst: &mut u32) {
    dst += self.y
  }
  fn mut_s(&mut secret self, secret d: &u32) {
    self.y += d
  }
}

impl Point {
  fn init(t: &mut Self) {
    t.x += 1
  }
  fn via_self(&mut self, other: &Self) {
    cant Self::add_self(&mut self, &other)
  }
}

impl Bag {
  fn bump(&mut self) {
    self.impl += 1
    self.bump += 2
  }
}

impl Mode {
  fn step(&mut self) {
    match self {
      Self::Idle => {},
      Self::Add(v) => { v += 3 }
    }
  }
  fn sec_step(secret &mut self) {}
}

fn main() {
  cant P::init(&mut p)
  cant p.via_self(&q)
  cant p.observe(&mut out)
  cant p.bare(&rem)
  recant p.bare(&rem)
  cant p.countdown(&mut rem)
  cant sp.sec_m(&sout)
  cant sp.sec_b(&sout)
  cant sp.mut_s(&sout)
  cant sp.sec_r(&mut sout)
  cant sp.ref_s(&mut sout)
  cant bag.bump()
  cant mode.step()
  cant M::step(&mut mode)
  cant sm.sec_step()
}
"#;
    run_parity(
        combined,
        0,
        &[
            (&[1, 2, 3, 4, 5, 6, 1, 7, 2, 3, 1, 8, 9, 0, 3], &[]),
            (&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], &[]),
        ],
    );

    accept_all(&[
        "edition \"2026\"\nimpl self Self\nprocedure main\n  impl += self;\n  Self ^= impl\n"
            .to_owned(),
    ]);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_impl_associated_consts_generics_and_budgets() {
    let assoc = r#"edition "2027"
const BASE = 1
struct Point { x: u32, y: u32 }
type Alias = Point
const COUNT = Alias::DIMS
const fn double_dims() -> u32 {
  Alias::DIMS * 2
}
const assert Point::DIMS == 2 && double_dims() == 4
p: Alias
a: [u32; Alias::DIMS]
out: u32
k: u32
b: u8

impl Point {
  const DIMS = Self::HALF * 2 const HALF = BASE
  const STEP: u32 = 3
  const SBOX: [u8; 4] = [1, 2, 3, 4]
  const ZERO: Self = Self { x: 5, y: 7 }

  #[budget(data <= 1, erased_bits <= 0)]
  fn step(&mut self) ensures self.x == old(self.x) + Self::STEP {
    self.x += Self::STEP
  }

  #[budget(erased_bits <= 0)]
  fn sum<const K: u32>(&self, dst: &mut u32) {
    for i in 0..K {
      dst += self.x + self.y
    }
  }

  fn sum_arr<const K: u32>(&mut self, buf: &[u32; K]) {
    local dx: u32 = K {
      self.y += dx
    } delocal dx = K
    for i in 0..K {
      self.x += buf[i]
    }
  }
}

fn wrap<const N: u32>(pt: &Point, dst: &mut u32) {
  cant pt.sum::<N * Point::DIMS>(&mut dst)
}

fn main() {
  cant p.step()
  cant p.sum::<Point::DIMS * 2>(&mut out)
  cant wrap::<COUNT>(&p, &mut out)
  cant p.sum_arr(&a)
  recant p.sum_arr::<2>(&a)
  for i in 0..Point::DIMS {
    out += Point::ZERO.x + Alias::ZERO.y
  }
  out += double_dims()
  b ^= Point::SBOX[k % 4]
}
"#;
    run_parity(
        assoc,
        2,
        &[(&[2, 3, 0, 1, 0], &[10, 20]), (&[0, 0, 5, 3, 7], &[1, 2])],
    );

    let budget_exceeded = [
        format!(
            "{E}struct P {{ x: u32 }}\np: P\nimpl P {{\n  #[budget(data <= 0)]\n  fn bad(&mut self) {{\n    self.x += 1\n  }}\n}}\nfn main() {{\n  cant p.bad()\n}}\n"
        ),
        format!(
            "{E}struct P {{ x: u32 }}\np: P\nimpl P {{\n  #[budget(erased_bits <= 0)]\n  fn bad(&mut self) {{\n    burn self.x\n  }}\n}}\nfn main() {{\n  cant p.bad()\n}}\n"
        ),
        format!(
            "{E}struct P {{ x: u32 }}\np: P\nimpl P {{\n  #[budget(erased_bits <= 0)]\n  fn bad<const K: u32>(&mut self) {{\n    for i in 0..K {{\n      burn self.x\n    }}\n  }}\n}}\nfn main() {{\n  cant p.bad::<2>()\n}}\n"
        ),
        format!(
            "{E}struct P {{ x: u32 }}\np: P\na: [u32; 4]\nk: u32\nimpl P {{\n  #[budget(control <= 1)]\n  fn bad(&mut self) {{\n    self.x ^= a[k]\n  }}\n}}\nfn main() {{\n  cant p.bad()\n}}\n"
        ),
    ];
    refused_at_hash(&budget_exceeded, Exit::Diagnostics);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_methodless_impl_multiline_const_and_enum_generic_inference() {
    let empty = format!("{E}struct P {{ x: u32 }}\np: P\nimpl P {{}}\nfn main() {{ p.x += 1 }}\n");
    accept_all(&[empty]);

    let const_only = r#"edition "2027"
struct P { x: u32 }
const X: u32 = 1 +
  P::D
const Y:
  u32 = P::D * 3
const assert
  X == 3 && Y == 6
n: u32
impl P {
  const D = 2
}
fn main() {
  n += X + Y + P::D
}
"#;
    run_parity(const_only, 0, &[(&[0], &[]), (&[5], &[])]);

    let enum_generic = r#"edition "2027"
enum Mode { Idle, Add(u32) }
mode: Mode
a: [u32; 2]
impl Mode {
  fn add_buf<const K: u32>(&mut self, buf: &[u32; K]) {
    match self {
      Self::Idle => {},
      Self::Add(v) => {
        for i in 0..K {
          v ^= buf[i]
        }
      }
    }
  }
  fn call_add(&mut self, buf: &[u32; 2]) {
    cant self.add_buf(&buf)
  }
}
fn main() {
  cant mode.add_buf(&a)
  cant mode.call_add(&a)
}
"#;
    let stores: &[(&[u32], &[u32])] = &[(&[0, 0], &[3, 4]), (&[1, 5], &[3, 4])];
    run_parity(enum_generic, 2, stores);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_impl_errors_at_matching_offsets_and_bounded_spans() {
    let exact: Vec<String> = [
        format!("{E}{BASE_P}impl @Missing {{ fn f(&self) {{}} }}\nfn main() {{}}\n"),
        format!("{E}{BASE_P}impl @Alias {{ fn f(&self) {{}} }}\nfn main() {{}}\n"),
        format!(
            "{E}{BASE_P}impl P {{ fn f(&self) {{}} }}\nimpl P {{ fn @f(&mut self) {{}} }}\nfn main() {{}}\n"
        ),
        format!("{E}{BASE_P}impl P {{\n  const D = 1\n  const @D = 2\n}}\nfn main() {{}}\n"),
        format!("{E}{BASE_P}impl P {{\n  const D = 1\n  fn @D(&self) {{}}\n}}\nfn main() {{}}\n"),
        format!("{E}enum E {{ V }}\nimpl E {{ const @V = 2 }}\nfn main() {{}}\n"),
        format!("{E}{BASE_P}fn f(@&self) {{}}\nfn main() {{}}\n"),
        format!("{E}{BASE_P}impl P {{ fn f(x: &u32, @&self) {{}} }}\nfn main() {{}}\n"),
        format!("{E}{BASE_P}impl P {{ fn f(@secret &secret self) {{}} }}\nfn main() {{}}\n"),
        format!("{E}{BASE_P}impl P {{ fn f(q: &mut P) {{}} }}\nfn main() {{ cant p.@f() }}\n"),
        format!("{E}{BASE_P}fn main() {{ cant p.@absent() }}\n"),
        format!("{E}{BASE_P}fn main() {{ cant @n.bump() }}\n"),
        format!("{E}{BASE_P}fn main() {{ cant @a.bump() }}\n"),
        format!("{E}{BASE_P}fn main() {{ cant @missing.bump() }}\n"),
        format!(
            "{E}{BASE_P}impl P {{ fn bump(&mut self) {{}} }}\nfn main() {{ local p: u32 = 0 {{ cant @p.bump() }} delocal p = 0 }}\n"
        ),
        format!(
            "{E}{BASE_P}impl P {{ fn bump(&mut self) {{}} }}\nfn main() {{ for p in 0..2 {{ cant @p.bump() }} }}\n"
        ),
        format!(
            "{E}{BASE_P}impl P {{ fn bump(&mut self) {{}} }}\nfn main() {{ with {{ let p: u32 = 0 }} do {{ cant @p.bump() }} }}\n"
        ),
        format!(
            "{E}{BASE_P}impl P {{ fn bump(&mut self) {{}} }}\nfn f(p: u32) {{ cant @p.bump() }}\nfn main() {{ cant f(n) }}\n"
        ),
        format!("{E}x: @Self\nfn main() {{}}\n"),
        format!("{E}fn f(a: &@Self) {{}}\nfn main() {{}}\n"),
        format!("{E}fn main() {{ local t: @Self = 0 {{}} delocal t = 0 }}\n"),
        format!("{E}x: u32\nfn main() {{ x += @Self::X }}\n"),
        format!("{E}fn main() {{ cant @Self::f() }}\n"),
        format!("{E}enum E {{ A }}\ns: E\nfn main() {{ match s {{ @Self::A => {{}} }} }}\n"),
        format!("{E}{BASE_P}impl P {{ const D = 2 }}\nfn main() {{ n += 1 @P::D }}\n"),
        format!(
            "{E}struct P {{ x: u32 }}\ntype A = [u32; @P::ZERO]\nimpl P {{ const ZERO = 0 }}\nfn main() {{}}\n"
        ),
        format!("{E}n: u32\nfn f<const @Self: u32>() {{ n += 1 }}\nfn main() {{}}\n"),
    ]
    .into_iter()
    .collect();
    refuse_all(&exact);

    let both_refuse = [
        format!("{E}{BASE_P}impl P {{ const X = Self::X }}\nfn main() {{}}\n"),
        format!(
            "{E}{BASE_P}impl P {{\n  const A = Self::B\n  const B = Self::A\n}}\nfn main() {{}}\n"
        ),
        format!("{E}{BASE_P}impl P {{ const BAD = 1 / 0 }}\nfn main() {{}}\n"),
        format!("{E}{BASE_P}impl P {{ const BAD = missing }}\nfn main() {{}}\n"),
        format!("{E}{BASE_P}impl P {{ fn f(mut self) {{}} }}\nfn main() {{}}\n"),
        format!(
            "{E}{BASE_P}impl P {{ fn init(q: &mut P) {{ q.x += 1 }} }}\nfn main() {{ n += P::init }}\n"
        ),
        format!("{E}{BASE_P}impl P {{ const D = 2 }}\nfn main() {{ cant P::D() }}\n"),
        format!("{E}{BASE_P}impl P {{ const D = 2 }}\nfn main() {{ n += P::ABSENT }}\n"),
        format!("{E}{BASE_P}impl P {{ const D = 2 }}\nfn main() {{ n += P::D n += 1 }}\n"),
        format!(
            "{E}{BASE_P}impl P {{ fn bump(&self) {{ self.x += 1 }} }}\nfn main() {{ cant p.bump() }}\n"
        ),
        format!(
            "{E}{BASE_P}impl P {{ fn bump(&mut self, v: &u32) {{ self.x += v }} }}\nfn main() {{ cant p.bump(&p.x) }}\n"
        ),
        format!(
            "{E}{BASE_P}impl P {{ fn bump(&mut self) {{ self.x += 1 }} }}\nfn pass(q: &P) {{ cant q.bump() }}\nfn main() {{ cant pass(&p) }}\n"
        ),
        format!(
            "{E}{BASE_P}impl P {{ fn bump(secret &self, dst: &mut u32) {{ dst += self.x }} }}\nfn main() {{ cant p.bump(&mut n) }}\n"
        ),
        format!("{E}struct P {{ x: u32 }}\nimpl P {{ fn f(&"),
        format!("{E}struct P {{ x: u32 }}\nimpl P {{}}\nfn"),
        format!("{E}struct P {{ x: u32 }}\nimpl P {{ const D }}\nfn main() {{}}\n"),
    ];
    for src in &both_refuse {
        let c = first_diagnostic(src);
        let s = refused_at(src);
        assert!(c.is_some(), "check accepted invalid:\n{src}");
        let at = s.unwrap_or_else(|| panic!("stage 1 accepted invalid:\n{src}"));
        assert!(at <= src.len(), "OOB offset {at} > {}:\n{src}", src.len());
    }

    let deferred_stage1 = [
        format!(
            "{E}struct P {{ x: u32 }}\nimpl P {{ const fn f() -> u32 {{ 1 }} }}\nfn main() {{}}\n"
        ),
        format!(
            "{E}struct P {{ x: u32 }}\npts: [P; 2]\nimpl P {{ fn bump(&mut self) {{ self.x += 1 }} }}\nfn main() {{ cant pts[0].bump() }}\n"
        ),
    ];
    for src in &deferred_stage1 {
        let at = refused_at(src).unwrap_or_else(|| panic!("stage 1 accepted deferred:\n{src}"));
        assert!(at <= src.len(), "OOB offset {at} > {}:\n{src}", src.len());
    }
}
