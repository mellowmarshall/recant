use crate::cgen::width;
use crate::selfhost::{Main, root, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_impl::run_parity;
use crate::selfhost_mempark::file_runs_match;
use crate::selfhost_params::{
    file_diagnostic, file_refused_at, first_diagnostic, marked, refused_at,
};
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static DIR_ID: AtomicUsize = AtomicUsize::new(0);

struct ModDir {
    path: PathBuf,
}

impl ModDir {
    fn new(tag: &str) -> Self {
        let id = DIR_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("recant-sh-w45-{}-{id}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp module dir");
        Self { path }
    }

    fn write(&self, rel: &str, body: &str) -> PathBuf {
        let full = self.path.join(rel);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(&full, body).expect("write module file");
        full
    }
}

impl Drop for ModDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn file_run_parity(path: &Path, src: &str, stores: &[Vec<u32>]) {
    let chk = recant(&["check".as_ref(), path.as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let part = emitted(path).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    let bin = native(&part);
    let w = width(&part);
    for ws in stores {
        let mut s = ws.clone();
        s.resize(w, 0);
        let c = csv(&s);
        let r = recant(&[
            "run".as_ref(),
            path.as_os_str(),
            "--fuel".as_ref(),
            "4096".as_ref(),
            "--budget".as_ref(),
            "4096".as_ref(),
            "--store".as_ref(),
            c.as_ref(),
        ]);
        assert_eq!(r.code, Exit::Ok, "recant run failed:\n{src}\n{}", r.err);
        let want = r.out.trim_end().to_owned();
        let (code, got) = exec(bin.bin.path(), &["--store", &c]);
        assert_eq!(code, Some(0), "native fwd failed:\n{src}\ngot={got}");
        assert_eq!(got, want, "fwd mismatch:\n{src}");
        let end = want.replace("] m [", ",").replace(['[', ']', ' '], "");
        let (bcode, back) = exec(bin.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(bcode, Some(0), "native back failed:\n{src}\ngot={back}");
        let rb = recant(&[
            "run".as_ref(),
            path.as_os_str(),
            "--backward".as_ref(),
            "--fuel".as_ref(),
            "4096".as_ref(),
            "--budget".as_ref(),
            "4096".as_ref(),
            "--store".as_ref(),
            end.as_ref(),
        ]);
        assert_eq!(rb.code, Exit::Ok, "recant back failed:\n{src}\n{}", rb.err);
        assert_eq!(back, rb.out.trim_end(), "back mismatch:\n{src}");
    }
}

fn check_file_refusal(dir: &ModDir, rel: &str, marked_src: &str) {
    let (src, at) = marked(marked_src);
    let path = dir.write(rel, &src);
    let c = file_diagnostic(&path, &src);
    let s = file_refused_at(&path);
    assert_eq!(
        c,
        Some(at),
        "{rel}: recant check offset mismatch (want {at}, got {c:?})\n{src}"
    );
    assert_eq!(
        s,
        Some(at),
        "{rel}: stage 1 offset mismatch (want {at}, got {s:?})\n{src}"
    );
}

fn refuse_marked(cases: &[&str]) {
    let mut bad = Vec::new();
    for case in cases {
        let (src, at) = marked(case);
        let c = first_diagnostic(&src);
        let s = refused_at(&src);
        if c != Some(at) || s != Some(at) {
            bad.push(format!("{src:?} marker {at} check {c:?} stage1 {s:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn stage1_compiles_ed2027_visibility_and_effects_spec_and_matches_runs() {
    let spec = root().join("spec/lang/ed2027/visibility_and_effects.rc");
    let src = std::fs::read_to_string(&spec).expect("read spec file");
    file_run_parity(
        &spec,
        &src,
        &[
            vec![0, 0, 0, 10, 20, 30, 40],
            vec![5, 2, 1, 7, 11, 13, 17],
            vec![9, 3, 4, 1, 2, 3, 4],
        ],
    );

    for fail_print in [
        "edition \"2027\"\npub const K: u32 = 1\nx: u32\nfn main() { x += K }\n",
        "edition \"2027\"\nx: u32\nfn main() needs [] fails [] { x += 1 }\n",
    ] {
        let f = Temp::with("print_refuse.rc", fail_print);
        let o = run(stage1(Main::Print), f.path());
        assert_ne!(o.status.code(), Some(0), "{fail_print}");
        assert!(
            o.stdout.starts_with(b"refused "),
            "{}",
            String::from_utf8_lossy(&o.stdout)
        );
    }
}

#[test]
fn stage1_pub_visibility_and_private_isolation_match_recant_forward_and_backward() {
    let dir = ModDir::new("pub-vis");
    dir.write(
        "lib.rc",
        r#"edition "2027"
pub const PUB_STEP: u32 = 3
const PRIV_STEP: u32 = 5
pub type PubWord = u32
type PrivWord = u32
pub struct PubPair { a: u32, b: u32 }
struct PrivPair { a: u32 }
pub enum PubState { Idle, Active(u32) }
enum PrivState { Off, On }
pub const fn pub_double(v: u32) -> u32 { return v + v }
const fn priv_triple(v: u32) -> u32 { return v + v + v }
impl PubPair {
  pub const SCALE: u32 = 2
  const HIDDEN: u32 = 9
  pub fn step(&mut self) needs [] fails [] {
    self.a += Self::HIDDEN
    cant self.internal_bump()
  }
  fn internal_bump(&mut self) {
    self.b += 1
  }
}
fn internal_helper(x: &mut u32) {
  x += PRIV_STEP + priv_triple(1)
}
pub fn apply(p: &mut PubPair, x: &mut PubWord) needs [] fails [Assert] {
  local tmp: PrivWord = 0 {
    tmp ^= 1
    x += tmp
  } delocal tmp = 1
  cant internal_helper(&mut x)
  cant p.step()
  p.a += PUB_STEP + pub_double(1) + PubPair::SCALE
}
"#,
    );

    let ok_flat = r#"edition "2027"
import "lib.rc"
p: PubPair
st: PubState
x: PubWord
fn main() {
  cant apply(&mut p, &mut x)
  x += PUB_STEP + pub_double(2) + PubPair::SCALE
  match st {
    PubState::Idle => { x += 1 },
    PubState::Active(v) => { x += v }
  }
}
"#;
    let p_flat = dir.write("ok_flat.rc", ok_flat);
    file_run_parity(
        &p_flat,
        ok_flat,
        &[vec![0, 0, 0, 0, 0], vec![1, 2, 1, 7, 5]],
    );

    let ok_alias = r#"edition "2027"
import "lib.rc" as lib
p: lib::PubPair
st: lib::PubState
x: lib::PubWord
fn main() {
  cant lib::apply(&mut p, &mut x)
  x += lib::PUB_STEP + lib::pub_double(2) + lib::PubPair::SCALE
  match st {
    lib::PubState::Idle => { x += 1 },
    lib::PubState::Active(v) => { x += v }
  }
}
"#;
    let p_alias = dir.write("ok_alias.rc", ok_alias);
    file_run_parity(
        &p_alias,
        ok_alias,
        &[vec![0, 0, 0, 0, 0], vec![3, 4, 1, 9, 2]],
    );

    dir.write(
        "legacy.rc",
        r#"edition "2027"
const OPEN_C: u32 = 4
struct OpenS { v: u32 }
fn open_fn(s: &mut OpenS) { s.v += OPEN_C }
"#,
    );
    let use_legacy = r#"edition "2027"
import "legacy.rc"
s: OpenS
fn main() { cant open_fn(&mut s) }
"#;
    let p_legacy = dir.write("use_legacy.rc", use_legacy);
    file_run_parity(&p_legacy, use_legacy, &[vec![0], vec![11]]);

    dir.write(
        "mod_a.rc",
        r#"edition "2027"
const K: u32 = 10
fn helper(x: &mut u32) { x += 1 + K }
pub fn api_a(x: &mut u32) { cant helper(&mut x) }
"#,
    );
    dir.write(
        "mod_b.rc",
        r#"edition "2027"
const K: u32 = 20
fn helper(x: &mut u32) { x += 2 + K }
pub fn api_b(x: &mut u32) { cant helper(&mut x) }
"#,
    );
    let both = r#"edition "2027"
import "mod_a.rc"
import "mod_b.rc"
const K: u32 = 40
x: u32
fn helper(v: &mut u32) { v += 4 + K }
fn main() {
  cant api_a(&mut x)
  cant api_b(&mut x)
  cant helper(&mut x)
}
"#;
    let p_both = dir.write("both.rc", both);
    file_run_parity(&p_both, both, &[vec![0], vec![5]]);

    dir.write(
        "gen_lib.rc",
        r#"edition "2027"
pub struct Boxed<const N: u32> { buf: [u32; N] }
impl<const N: u32> Boxed<N> {
  pub const CAP: u32 = N
  pub fn open(&mut self) needs [Memory] fails [] { cant self.secret_method() }
  fn secret_method(&mut self) { self.buf[0] += Self::CAP }
}
fn priv_gen<const N: u32>(a: &mut [u32; N]) { a[0] += 99 }
pub fn pub_gen<const N: u32>(a: &mut [u32; N]) needs [Memory] fails [] { a[0] += N }
"#,
    );
    let gen_root = r#"edition "2027"
import "gen_lib.rc"
b: Boxed<4>
a: [u32; 4]
x: u32
fn main() needs [Memory] fails [] {
  cant b.open()
  cant pub_gen::<4>(&mut a)
  x += Boxed::<4>::CAP
}
"#;
    let p_gen = dir.write("gen_root.rc", gen_root);
    file_run_parity(
        &p_gen,
        gen_root,
        &[vec![0; 11], vec![1, 0, 0, 10, 20, 30, 40, 50, 60, 70, 80]],
    );

    dir.write(
        "enum_lib.rc",
        r#"edition "2027"
const v: u32 = 99
pub enum Opt { None, Some(u32) }
pub fn read_match(o: &Opt, out: &mut u32) {
  match o {
    Opt::Some(v) => { out += v },
    Opt::None => { out += v }
  }
}
"#,
    );
    let enum_root = r#"edition "2027"
import "enum_lib.rc"
o: Opt
out: u32
fn main() {
  cant read_match(&o, &mut out)
  match o {
    Opt::Some(v) => { out += v },
    Opt::None => { out += 1 }
  }
}
"#;
    let p_enum = dir.write("enum_root.rc", enum_root);
    file_run_parity(
        &p_enum,
        enum_root,
        &[vec![0, 0, 0], vec![1, 0, 5], vec![1, 7, 3]],
    );

    dir.write(
        "t_leaf.rc",
        r#"edition "2027"
pub const LEAF_K: u32 = 7
fn leaf_priv(x: &mut u32) { x += 99 }
pub fn leaf_add(x: &mut u32) { x += LEAF_K }
"#,
    );
    dir.write(
        "t_mid.rc",
        r#"edition "2027"
import "t_leaf.rc"
pub fn mid_api(x: &mut u32) {
  cant leaf_add(&mut x)
  x += LEAF_K
}
"#,
    );
    let t_root = r#"edition "2027"
import "t_mid.rc" as mid
x: u32
fn main() {
  cant mid::mid_api(&mut x)
  cant mid::leaf_add(&mut x)
}
"#;
    let p_trans = dir.write("t_root.rc", t_root);
    file_run_parity(&p_trans, t_root, &[vec![0], vec![5]]);

    dir.write(
        "local_arr_lib.rc",
        r#"edition "2027"
pub fn use_local(x: &mut u32) needs [Memory] fails [Assert] {
  local a: [u32; 4] {
    a[0] += 5
    x ^= a[0]
    a[0] -= 5
  } delocal a
}
"#,
    );
    let local_root = r#"edition "2027"
import "local_arr_lib.rc"
x: u32
fn main() needs [Memory] fails [Assert] { cant use_local(&mut x) }
"#;
    let p_local = dir.write("local_root.rc", local_root);
    file_run_parity(&p_local, local_root, &[vec![0], vec![12]]);
}

#[test]
fn stage1_needs_and_fails_clauses_compile_and_match_recant_forward_and_backward() {
    let pure_and_caps = r#"edition "2027"
a: [u32; 4]
x: u32
y: u32
s: i32
fn pure_add(v: &mut u32, w: &u32) needs [] fails [] {
  for _ in 0..4 {
    v += 1
  }
  with {
    let t: u32 = 3
  } do {
    v ^= t
  }
  v += w / 2
  if w != 0 {
    v += 1
  }
}
fn safe_sdiv(dst: &mut i32) needs [] fails [] {
  dst += 8 /$ -2
}
fn bump_elem(v: &mut u32) needs [] fails [] {
  v += 1
}
fn do_mem(v: &mut u32) needs [Memory,] fails [] {
  v ^= a[2]
  cant bump_elem(&mut a[0])
}
fn main() needs [Memory] fails [] {
  cant pure_add(&mut x, &y)
  cant safe_sdiv(&mut s)
  cant do_mem(&mut x)
}
"#;
    run_parity(
        pure_and_caps,
        4,
        &[(&[0, 0, 0], &[1, 2, 3, 4]), (&[5, 6, 1], &[9, 8, 7, 6])],
    );

    let i64_sdiv_and_idx = r#"edition "2027"
a: [u32; 4]
i: u32
dst: i64
src: i64
fn bump(v: &mut u32) needs [] fails [] {
  v += 3
}
fn safe_i64_sdiv(d: &mut i64, s: &i64) needs [] fails [] {
  d += s /$ 4294967295
  d += s /$ -4294967296
  d += s /$ -4294967297
}
fn main() needs [Memory] fails [Bounds] {
  cant safe_i64_sdiv(&mut dst, &src)
  cant bump(&mut a[i])
}
"#;
    let f_i64 = Temp::with("i64_sdiv_idx.rc", i64_sdiv_and_idx);
    file_run_parity(
        f_i64.path(),
        i64_sdiv_and_idx,
        &[
            vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![2, 0, 0, 0, 2, 0, 1, 2, 3, 4],
        ],
    );

    let park_only = r#"edition "2027"
x: u32
y: u32
fn do_park(v: &mut u32) needs [Park] fails [] {
  park v
  wake v
}
fn main() needs [Park] fails [] {
  cant do_park(&mut y)
  x += 1
}
"#;
    run_parity(park_only, 0, &[(&[0, 0], &[]), (&[3, 7], &[])]);

    let raw_mem = r#"edition "2027"
x: word
fn f() needs [Memory] fails [Bounds] { x ^= m[0] }
fn main() needs [Memory] fails [Bounds] { cant f() }
"#;
    let f_raw = Temp::with("raw_mem.rc", raw_mem);
    assert!(file_runs_match(f_raw.path(), raw_mem) >= 16);

    let park_io = r#"edition "2027"
x: u32
y: u32
fn do_io(v: &u32) needs [Horizon] fails [] {
  out_commit v
}
fn do_burn(v: &mut u32) needs [Burn] fails [] {
  burn v
}
fn main() needs [Burn, Horizon] fails [] {
  cant do_io(&x)
  cant do_burn(&mut y)
}
"#;
    let f_io = Temp::with("park_io.rc", park_io);
    assert!(file_runs_match(f_io.path(), park_io) >= 16);

    let interleaved = r#"edition "2027"
struct Acc { v: u32 }
acc: Acc
x: u32
impl Acc {
  #[budget(erased_bits <= 0)]
  pub fn bump(&mut self, d: &u32)
    needs []
    ensures self.v == old(self.v) + d
    fails []
  {
    self.v += d
  }
}
fn main() needs [] fails [] {
  cant acc.bump(&x)
}
"#;
    run_parity(interleaved, 0, &[(&[0, 3], &[]), (&[10, 7], &[])]);

    let mutual = r#"edition "2027"
x: u32
y: u32
fn even() needs [] fails [Frame, Assert] {
  if x != 0 {
    x -= 1
    cant odd()
    y += 1
  } fi y != 0
}
fn odd() needs [] fails [Frame, Assert] {
  if x != 0 {
    x -= 1
    cant even()
    y += 1
  } fi y != 0
}
fn main() needs [] fails [Frame, Assert] {
  cant even()
}
"#;
    run_parity(mutual, 0, &[(&[0, 0], &[]), (&[4, 0], &[])]);

    let declared_traps = r#"edition "2027"
a: [u32; 4]
x: u32
y: u32
fn erase() needs [Burn] fails [] { burn x }
fn everything() needs [Burn, Memory] fails [Bounds, DivZero, Assert, Horizon] {
  assert y != 0
  x ^= a[y]
  x += 10 / y
  recant erase()
}
fn main() { skip }
"#;
    let f_traps = Temp::with("declared_traps.rc", declared_traps);
    assert_eq!(
        recant(&["check".as_ref(), f_traps.path().as_os_str()]).code,
        Exit::Ok
    );
    assert!(emitted(f_traps.path()).is_some());
}

#[test]
fn stage1_refuses_ed2026_pub_and_effects_and_preserves_legacy_identifiers() {
    for legacy_ok in [
        "edition \"2026\"\npub\nprocedure main\n  pub += 1\n",
        "edition \"2026\"\nneeds fails\nprocedure main\n  needs += fails\n",
        "edition \"2026\"\npub fn\nprocedure main\n  pub += fn\n",
        "edition \"2026\"\npub type\nprocedure main\n  pub += type\n",
        "edition \"2026\"\nu32 pub const K = 1\nprocedure main\n  pub += K\n",
    ] {
        let f = Temp::with("legacy26.rc", legacy_ok);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{legacy_ok}"
        );
        assert!(emitted(f.path()).is_some(), "{legacy_ok}");
    }

    refuse_marked(&[
        "edition \"2026\"\n@pub procedure main\n  skip\n",
        "edition \"2026\"\n@pub fn main() { skip }\n",
        "edition \"2026\"\n@pub struct S { u32 x }\nprocedure main\n  skip\n",
        "edition \"2026\"\n@pub enum E { A }\nprocedure main\n  skip\n",
        "edition \"2026\"\n@pub const K = 1\nprocedure main\n  skip\n",
        "edition \"2026\"\n@pub type T = u32\nprocedure main\n  skip\n",
        "edition \"2026\"\nprocedure main needs [Burn]\n  @skip\n",
        "edition \"2026\"\nprocedure main fails [@]\n  skip\n",
        "edition \"2027\"\npub @x: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nstruct S { x: u32 }\npub @impl S { fn f(&mut self) { self.x += 1 } }\nfn main() { skip }\n",
        "edition \"2027\"\npub const @assert 1 == 1\nfn main() { skip }\n",
    ]);
}

#[test]
fn stage1_refuses_cross_module_visibility_violations_at_exact_offsets() {
    let dir = ModDir::new("vis-refuse");
    dir.write(
        "lib.rc",
        r#"edition "2027"
pub const PUB_STEP: u32 = 3
const PRIV_STEP: u32 = 5
pub type PubWord = u32
type PrivWord = u32
pub struct PubPair { a: u32, b: u32 }
struct PrivPair { a: u32 }
pub enum PubState { Idle, Active }
enum PrivState { Off, On }
pub const fn pub_double(v: u32) -> u32 { return v + v }
const fn priv_triple(v: u32) -> u32 { return v + v + v }
impl PubPair {
  pub const SCALE: u32 = 2
  const HIDDEN: u32 = 9
  pub fn step(&mut self) {
    self.a += Self::HIDDEN
    cant self.internal_bump()
  }
  fn internal_bump(&mut self) {
    self.b += 1
  }
}
fn internal_helper(x: &mut u32) {
  x += PRIV_STEP + priv_triple(1)
}
pub fn apply(p: &mut PubPair, x: &mut PubWord) {
  cant internal_helper(&mut x)
  cant p.step()
}
"#,
    );

    dir.write(
        "impl_lib.rc",
        r#"edition "2027"
pub struct Boxed<const N: u32> { buf: [u32; N] }
pub struct Token { v: u32 }
struct PrivOnly { v: u32 }
impl<const N: u32> Boxed<N> {
  pub fn open(&mut self) { cant self.secret_method() }
  fn secret_method(&mut self) { self.buf[0] += 1 }
}
impl Token {
  pub const PUBLIC_TAG: u32 = 3
  const HIDDEN_TAG: u32 = 7
}
fn priv_gen<const N: u32>(a: &mut [u32; N]) { a[0] += 1 }
pub fn pub_gen<const N: u32>(a: &mut [u32; N]) { a[0] += 1 }
"#,
    );

    dir.write(
        "leaf.rc",
        r#"edition "2027"
fn secret_leaf(x: &mut u32) { x += 1 }
pub fn public_leaf(x: &mut u32) { cant secret_leaf(&mut x) }
"#,
    );
    dir.write(
        "mid_bad.rc",
        r#"edition "2027"
import "leaf.rc"
pub fn mid_call(x: &mut u32) { cant secret_leaf(&mut x) }
"#,
    );
    dir.write(
        "enum_shadow_lib.rc",
        r#"edition "2027"
const v: u32 = 99
pub enum Opt { None, Some(u32) }
"#,
    );

    let cases = [
        (
            "priv_fn_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nx: u32\nfn main() { cant @internal_helper(&mut x) }\n",
        ),
        (
            "priv_fn_alias.rc",
            "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() { cant @lib::internal_helper(&mut x) }\n",
        ),
        (
            "priv_const_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nx: u32\nfn main() { x += @PRIV_STEP }\n",
        ),
        (
            "priv_const_alias.rc",
            "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() { x += @lib::PRIV_STEP }\n",
        ),
        (
            "priv_type_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nx: @PrivWord\nfn main() { x += 1 }\n",
        ),
        (
            "priv_struct_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\ns: @PrivPair\nfn main() { s.a += 1 }\n",
        ),
        (
            "priv_enum_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\ne: @PrivState\nfn main() { skip }\n",
        ),
        (
            "priv_const_fn.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nconst BAD: u32 = @priv_triple(2)\nx: u32\nfn main() { x += BAD }\n",
        ),
        (
            "priv_method_dot.rc",
            "edition \"2027\"\nimport \"lib.rc\"\np: PubPair\nfn main() { cant p.@internal_bump() }\n",
        ),
        (
            "priv_method_dot_alias.rc",
            "edition \"2027\"\nimport \"lib.rc\" as lib\np: lib::PubPair\nfn main() { cant p.@internal_bump() }\n",
        ),
        (
            "priv_method_ufcs.rc",
            "edition \"2027\"\nimport \"lib.rc\"\np: PubPair\nfn main() { cant @PubPair::internal_bump(&mut p) }\n",
        ),
        (
            "priv_assoc_const.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nx: u32\nfn main() { x += @PubPair::HIDDEN }\n",
        ),
        (
            "generic_priv_fn.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\na: [u32; 4]\nfn main() { cant @priv_gen::<4>(&mut a) }\n",
        ),
        (
            "generic_priv_method.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nb: Boxed<4>\nfn main() { cant b.@secret_method() }\n",
        ),
        (
            "alias_priv_const_stmt.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\ntype A = Token\nx: u32\nfn main() { x += @A::HIDDEN_TAG }\n",
        ),
        (
            "alias_priv_const_decl.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\ntype A = Token\nconst BAD: u32 = @A::HIDDEN_TAG\nx: u32\nfn main() { x += BAD }\n",
        ),
        (
            "aliased_owner_priv_const_stmt.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\" as il\ntype A = il::Token\nx: u32\nfn main() { x += @A::HIDDEN_TAG }\n",
        ),
        (
            "aliased_owner_priv_const_decl.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\" as il\ntype A = il::Token\nconst BAD: u32 = @A::HIDDEN_TAG\nx: u32\nfn main() { x += BAD }\n",
        ),
        (
            "var_same_name_as_priv_type.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nPrivOnly: @PrivOnly\nfn main() { PrivOnly.v += 1 }\n",
        ),
        (
            "tuple_nested_priv_type.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nPrivOnly: (u32, @PrivOnly)\nfn main() { skip }\n",
        ),
        (
            "array_nested_priv_type.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nPrivOnly: [[@PrivOnly; 2]; 2]\nfn main() { skip }\n",
        ),
        (
            "enum_payload_priv_type.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nPrivOnly: u32\nenum Wrap { Hold(@PrivOnly) }\nfn main() { PrivOnly += 1 }\n",
        ),
        (
            "type_alias_tuple_priv_type.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nPrivOnly: u32\ntype PairT = (u32, @PrivOnly)\nfn main() { PrivOnly += 1 }\n",
        ),
        (
            "if_let_else_no_leak.rc",
            "edition \"2027\"\nimport \"enum_shadow_lib.rc\"\no: Opt\nout: u32\nfn main() {\n  if let Opt::Some(v) = o { out += v } else { out += @v }\n}\n",
        ),
        (
            "match_guard_payload_shadows_priv.rc",
            "edition \"2027\"\nimport \"enum_shadow_lib.rc\"\no: Opt\nout: u32\nfn main() {\n  match o {\n    Opt::Some(v) if v != 0 => { out += v },\n    Opt::None => { out += @v }\n  }\n}\n",
        ),
        (
            "transitive_priv.rc",
            "edition \"2027\"\n@import \"mid_bad.rc\"\nx: u32\nfn main() { cant mid_call(&mut x) }\n",
        ),
        (
            "transitive_alias_priv.rc",
            "edition \"2027\"\n@import \"mid_bad.rc\" as mid\nx: u32\nfn main() { cant mid::mid_call(&mut x) }\n",
        ),
    ];

    for (file, marked_src) in cases {
        check_file_refusal(&dir, file, marked_src);
    }
}

#[test]
fn stage1_refuses_effect_errors_at_exact_offsets() {
    refuse_marked(&[
        "edition \"2027\"\nfn main() needs [@Quantum] { skip }\n",
        "edition \"2027\"\nfn main() needs [@Bounds] { skip }\n",
        "edition \"2027\"\nfn main() fails [@Burn] { skip }\n",
        "edition \"2027\"\nfn main() fails [@Overflow] { skip }\n",
        "edition \"2027\"\nfn main() needs [Burn, @Burn] { skip }\n",
        "edition \"2027\"\nfn main() fails [Assert, @Assert] { skip }\n",
        "edition \"2027\"\nfn main() needs [Burn] @needs [Memory] { skip }\n",
        "edition \"2027\"\nfn main() fails [Assert] @fails [Bounds] { skip }\n",
        "edition \"2027\"\nfn main() needs @Burn { skip }\n",
        "edition \"2027\"\nfn main() needs [Burn @{ skip }\n",
        "edition \"2027\"\nfn main() needs [@1] { skip }\n",
        "edition \"2027\"\nfn main() needs [Burn @Memory] { skip }\n",
        "edition \"2027\"\nfn main() needs [@,] { skip }\n",
        "edition \"2027\"\nx: u32\nfn f() needs [] { @burn x }\nfn main() { cant f() }\n",
        "edition \"2027\"\nx: u32\nfn leaf() { burn x }\nfn top() needs [] { @cant leaf() }\nfn main() { cant top() }\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\nfn leaf() { x ^= a[0] }\nfn top() needs [] { @recant leaf() }\nfn main() { cant top() }\n",
        "edition \"2027\"\nx: u32\nfn f() needs [] { @park x; wake x }\nfn main() { cant f() }\n",
        "edition \"2027\"\nx: u32\nfn f() needs [] { @out_commit x }\nfn main() { cant f() }\n",
        "edition \"2027\"\nx: u32\nfn f() needs [] { @in_end x }\nfn main() { cant f() }\n",
        "edition \"2027\"\nx: word\nfn f() needs [] fails [Bounds] { @x ^= m[0] }\nfn main() { cant f() }\n",
        "edition \"2027\"\nx: word\nfn f() needs [Memory] fails [] { @x ^= m[0] }\nfn main() { cant f() }\n",
        "edition \"2027\"\nx: u32\ny: u32\nz: u32\nfn f() fails [] { x += @y / z }\nfn main() { skip }\n",
        "edition \"2027\"\nx: u32\ny: u32\nfn f() fails [] { x += @y / 0 }\nfn main() { skip }\n",
        "edition \"2027\"\nx: i32\ny: i32\nfn f() fails [] { x += @y /$ -1 }\nfn main() { skip }\n",
        "edition \"2027\"\nx: i64\ny: i64\nfn f() fails [] { x += @y /$ -1 }\nfn main() { skip }\n",
        "edition \"2027\"\na: [u32; 4]\nfn bump(v: &mut u32) { v += 1 }\nfn f() needs [] fails [] { cant bump(&mut @a[0]) }\nfn main() { cant f() }\n",
        "edition \"2027\"\na: [u32; 4]\ni: u32\nfn bump(v: &mut u32) { v += 1 }\nfn f() needs [Memory] fails [] { cant bump(&mut @a[i]) }\nfn main() { cant f() }\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\ny: u32\nfn bump(v: &mut u32) { v += 1 }\nfn f() needs [Memory] fails [Bounds] { cant bump(&mut a[@x / y]) }\nfn main() { cant f() }\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\nfn f() needs [] { @x ^= a[0]; burn x }\nfn main() { cant f() }\n",
        "edition \"2027\"\nx: u32\ny: u32\nz: u32\nfn f() fails [] { @assert x == 0; x += y / z }\nfn main() { skip }\n",
        "edition \"2027\"\nx: u32\ny: u32\nz: u32\nfn f() needs [] fails [] { x += @y / z; burn x }\nfn main() { skip }\n",
        "edition \"2027\"\nx: u32\ny: u32\nz: u32\nfn f() needs [] fails [] { with { let t: u32 = @y / z } do { x ^= t } }\nfn main() { cant f() }\n",
        "edition \"2027\"\nx: u32\nfn f() fails [] { @assert x == 0 }\nfn main() { skip }\n",
        "edition \"2027\"\nx: u32\nfn f() fails [] { @local t: u32 = 0 { x += t } delocal t = 0 }\nfn main() { skip }\n",
        "edition \"2027\"\nx: u32\nfn f() fails [] { @from x == 0 { x += 1 } until x == 1 }\nfn main() { skip }\n",
        "edition \"2027\"\nx: u32\nfn f() fails [] { if x != 0 { x += 1 } fi @x != 0 }\nfn main() { skip }\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\ni: u32\nfn f() needs [Memory] fails [] { @x ^= a[i] }\nfn main() { skip }\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\nfn f(s: &[u32], out: &mut u32) needs [Memory] fails [] { @out ^= s[0] }\nfn main() { cant f(&a[0..2], &mut x) }\n",
        "edition \"2027\"\nx: u32\nfn erase() needs [Burn] fails [] { burn x }\nfn rev_bad() needs [Burn] fails [] { @recant erase() }\nfn main() { skip }\n",
        "edition \"2027\"\nx: u32\nfn erase() { burn x }\nfn mid() { cant erase() }\nfn rev_bad() needs [Burn] fails [] { @recant mid() }\nfn main() { skip }\n",
        "edition \"2027\"\nx: u32\nfn f() needs [Horizon] fails [] { @in_exch x }\nfn main() { skip }\n",
        "edition \"2027\"\nconst TABLE: [u32; 4] = [10, 20, 30, 40]\ni: u32\nout: u32\nfn f() needs [] fails [] { out ^= @TABLE[i] }\nfn main() { cant f() }\n",
        "edition \"2027\"\ngrid: [[u32; 2]; 2]\nfn f() needs [Memory] fails [Bounds] { @grid[0][0] <=> grid[0][0] }\nfn main() { cant f() }\n",
        "edition \"2027\"\narr: [u32; 4]\nn: u32\nfn rec_slice(s: &[u32], k: &mut u32) needs [] fails [Frame, Bounds, Assert] {\n  if k != 0 {\n    k -= 1\n    @cant rec_slice(&s[0..0], k)\n  } fi k == 0\n}\nfn main() { cant rec_slice(&arr[0..4], &mut n) }\n",
        "edition \"2027\"\nx: u32\nfn even() needs [Burn] fails [Assert] {\n  if x != 0 {\n    x -= 1\n    @cant odd()\n  } fi x == 0\n}\nfn odd() needs [Burn] fails [Frame, Assert] {\n  if x != 0 { burn x } fi x == 0\n  if x != 0 { cant even() } fi x == 0\n}\nfn main() needs [Burn] fails [Frame, Assert] { cant even() }\n",
        "edition \"2027\"\nx: u32\nfn even() needs [Burn] fails [Frame, Assert] {\n  if x != 0 {\n    x -= 1\n    cant odd()\n  } fi x == 0\n}\nfn odd() needs [Burn] fails [Frame, Assert] {\n  if x != 0 { burn x } fi x == 0\n  if x != 0 { cant even() } fi x == 0\n}\nfn main() needs [] fails [Frame, Assert] { @cant even() }\n",
        "edition \"2027\"\nstruct Ring<const N: u32> { buf: [u32; N] }\nr: Ring<4>\nimpl<const N: u32> Ring<N> {\n  fn touch(&mut self) needs [] fails [] { @self.buf[0] += 1 }\n}\nfn main() { cant r.touch() }\n",
    ]);

    let dir = ModDir::new("imp-eff");
    dir.write(
        "eff_lib.rc",
        "edition \"2027\"\npub fn bad_eff(x: &mut u32) needs [] { burn x }\n",
    );
    check_file_refusal(
        &dir,
        "main.rc",
        "edition \"2027\"\n@import \"eff_lib.rc\"\nx: u32\nfn main() { cant bad_eff(&mut x) }\n",
    );

    let extra_generic = "edition \"2027\"\na: [u32; 4]\nfn g<const N: u32>(arr: &mut [u32; N]) needs [] fails [] { @arr[0] += 1 }\nfn main() { cant g::<4>(&mut a) }\n";
    let (src, at) = marked(extra_generic);
    assert_eq!(first_diagnostic(&src), Some(at));
    assert_eq!(refused_at(&src), Some(at));
}
