use crate::cgen_helpers::width;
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
#[ignore = "audit: periodic selfhost parity matrix"]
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
#[ignore = "audit: periodic selfhost parity matrix"]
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

include!("selfhost_vis_eff_clauses.rs");
