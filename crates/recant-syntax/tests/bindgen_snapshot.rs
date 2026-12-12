#![doc = "Single-pass bindgen parsing reads each imported module once and matches the host layout and typed constant extractors."]

use recant_syntax::const_values;
use recant_syntax::contracts::{
    parse_file_for_bindgen, parse_file_for_bindgen_with, parse_file_with_layout,
};
use recant_syntax::host_layout::{Layout, read_file_tagged};
use recant_syntax::parse::with_concrete;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn create(tag: &str) -> Self {
        let pid = std::process::id();
        loop {
            let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("recant-bindgen-snap-{tag}-{pid}-{seq}"));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("create {}: {e}", path.display()),
            }
        }
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.0.join(rel);
        fs::create_dir_all(path.parent().expect("parent directory")).expect("mkdir");
        fs::write(&path, text).expect("write fixture");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MANIFEST: &str =
    "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = \"vendor/dep\"\n";

const LEAF: &str = "edition \"2027\"
const BASE: u32 = 10
enum Mode { Idle, Active }
struct Inner { v: u32 }
";

const LIB: &str = "edition \"2027\"
import \"leaf.rc\"
const fn offset(k: u32) -> u32 { BASE + k }
struct Pair { a: Inner, b: u32 }
fn bump(x: &mut u32) {
  x += BASE
}
";

const MAIN: &str = "edition \"2027\"
import \"dep/lib.rc\" as dep
enum Payload { Empty, Full(u32) }
const N: u32 = dep::offset(5)
const M: dep::Mode = dep::Mode::Active
const P: dep::Pair = dep::Pair { a: dep::Inner { v: 7 }, b: 9 }
const T: (u32, bool) = (3, true)
const A: [u32; 2] = [1, 2]
const SKIP_PAYLOAD: Payload = Payload::Full(4)
p: dep::Pair
mode: dep::Mode
arr: [u32; 4]
fn main() {
  local scratch: [u32; 2] {
    cant dep::bump(&mut p.b)
    arr[0] += N
    scratch[0] += 1
    scratch[0] -= 1
  } delocal scratch
}
";

fn assert_layout_matches(got: &Layout, want: &Layout) {
    assert_eq!(format!("{:?}", got.records), format!("{:?}", want.records));
    assert_eq!(format!("{:?}", got.globals), format!("{:?}", want.globals));
    assert_eq!(got.scalar_leaves, want.scalar_leaves);
    assert_eq!(
        format!("{:?}", got.wide_scalars),
        format!("{:?}", want.wide_scalars)
    );
    assert_eq!(got.wide_arrays, want.wide_arrays);
    assert_eq!(got.array_dims, want.array_dims);
    assert_eq!(got.array_leaves, want.array_leaves);
    assert_eq!(got.arrays, want.arrays);
    assert_eq!(got.enums, want.enums);
}

fn write_project(dir: &TempDir) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let manifest = dir.write("recant.toml", MANIFEST);
    let leaf = dir.write("vendor/dep/src/leaf.rc", LEAF);
    let lib = dir.write("vendor/dep/src/lib.rc", LIB);
    let main = dir.write("main.rc", MAIN);
    (manifest, leaf, lib, main)
}

#[test]
fn bindgen_single_pass_reads_each_import_once_under_disk_mutation() {
    let clean = TempDir::create("clean");
    let (_, _, _, clean_main) = write_project(&clean);
    let want_layout = read_file_tagged(&clean_main, MAIN, true).expect("legacy tagged layout");
    let want_consts = with_concrete(MAIN, |_, _| {
        const_values::typed(Some(&clean_main), MAIN, &|p| fs::read_to_string(p))
    })
    .expect("concrete parse")
    .expect("legacy typed consts");

    let live = TempDir::create("live");
    let (manifest_path, leaf_path, lib_path, main_path) = write_project(&live);
    let canon_lib = fs::canonicalize(&lib_path).expect("canonical lib");
    let canon_leaf = fs::canonicalize(&leaf_path).expect("canonical leaf");
    let shadow_lib = live.path().join("vendor/dep/lib.rc");

    let lib_reads = AtomicUsize::new(0);
    let leaf_reads = AtomicUsize::new(0);
    let other_reads = AtomicUsize::new(0);
    let read = |path: &Path| {
        let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let src = fs::read_to_string(path)?;
        if canon == canon_lib {
            lib_reads.fetch_add(1, Ordering::SeqCst);
            fs::write(
                &lib_path,
                "edition \"2027\"\nconst fn offset(k: u32) -> u32 { 999 }\n",
            )
            .expect("mutate lib");
            fs::write(&shadow_lib, "edition \"2027\"\nbroken syntax !!").expect("write shadow");
            fs::write(&manifest_path, "[broken\n").expect("corrupt manifest");
        } else if canon == canon_leaf {
            leaf_reads.fetch_add(1, Ordering::SeqCst);
            fs::remove_file(&leaf_path).expect("delete leaf");
        } else {
            other_reads.fetch_add(1, Ordering::SeqCst);
        }
        Ok(src)
    };

    let parsed = parse_file_for_bindgen_with(&main_path, MAIN, true, &read)
        .expect("single-pass bindgen parse");
    assert_eq!(lib_reads.load(Ordering::SeqCst), 1);
    assert_eq!(leaf_reads.load(Ordering::SeqCst), 1);
    assert_eq!(other_reads.load(Ordering::SeqCst), 0);

    let got_layout = parsed
        .host_layout
        .expect("host layout captured")
        .expect("host layout ok");
    assert_layout_matches(&got_layout, &want_layout);
    assert!(
        got_layout
            .arrays
            .iter()
            .any(|(name, _, _)| name.starts_with("$local_")),
        "expected local array region in {:?}",
        got_layout.arrays
    );
    assert_eq!(parsed.typed_consts, want_consts);
    let names: Vec<&str> = parsed
        .typed_consts
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(names, vec!["N", "M", "P", "T", "A"]);
}

#[test]
fn bindgen_single_pass_preserves_cpp_layout_order_and_optional_consts() {
    let dir = TempDir::create("single");
    let src = "edition \"2027\"
struct Zeta { z: u32 }
struct Alpha { a: u32 }
enum Color { Red, Blue }
const FLAG: Color = Color::Blue
const PAIR: (u32, bool) = (4, false)
z: Zeta
a: Alpha
t: (u32, u32)
c: Color
fn main() {
  z.z += 1
  a.a += 1
  t.0 += 1
}
";
    let path = dir.write("single.rc", src);

    let want_cpp = read_file_tagged(&path, src, true).expect("cpp layout");
    let (_, non_cpp, _) =
        parse_file_with_layout(&path, src, true).expect("non-cpp single-pass layout");
    let non_cpp = non_cpp.expect("non-cpp layout captured");
    let want_consts = with_concrete(src, |_, _| {
        const_values::typed(Some(&path), src, &|p| fs::read_to_string(p))
    })
    .expect("concrete parse")
    .expect("typed consts");

    let with_consts = parse_file_for_bindgen(&path, src, true).expect("bindgen with consts");
    let layout = with_consts
        .host_layout
        .expect("layout present")
        .expect("layout ok");
    assert_layout_matches(&layout, &want_cpp);
    let cpp_names: Vec<&str> = layout.records.iter().map(|r| r.name.as_str()).collect();
    let non_cpp_names: Vec<&str> = non_cpp.records.iter().map(|r| r.name.as_str()).collect();
    assert_ne!(cpp_names, non_cpp_names, "cpp order must differ");
    assert_eq!(with_consts.typed_consts, want_consts);

    let without_consts = parse_file_for_bindgen(&path, src, false).expect("bindgen without consts");
    assert!(without_consts.typed_consts.is_empty());
    let layout_no_consts = without_consts
        .host_layout
        .expect("layout present")
        .expect("layout ok");
    assert_layout_matches(&layout_no_consts, &want_cpp);
}

#[test]
fn bindgen_single_pass_handles_const_generic_and_type_alias_imports() {
    let dir = TempDir::create("generics");
    dir.write(
        "dep.rc",
        "edition \"2027\"
const WIDTH: u32 = 3
type Lane = u32
struct Ring<const K: u32> { buf: [u32; K], head: u32 }
impl<const K: u32> Ring<K> {
  fn bump(&mut self) { self.buf[self.head] += K }
}
",
    );
    let src = "edition \"2027\"
import \"dep.rc\" as dep
type Small = dep::Ring<4>
const TOTAL: dep::Lane = dep::WIDTH + 1
const CELLS: [dep::Lane; 2] = [dep::WIDTH, TOTAL]
state: Small
fn main() {
  cant state.bump()
}
";
    let path = dir.write("main.rc", src);

    let want_layout = read_file_tagged(&path, src, true).expect("legacy generic layout");
    let want_consts = with_concrete(src, |_, _| {
        const_values::typed(Some(&path), src, &|p| fs::read_to_string(p))
    })
    .expect("concrete parse")
    .expect("legacy generic consts");

    let parsed = parse_file_for_bindgen(&path, src, true).expect("bindgen generic parse");
    let got_layout = parsed
        .host_layout
        .expect("layout captured")
        .expect("layout ok");
    assert_layout_matches(&got_layout, &want_layout);
    assert_eq!(parsed.typed_consts, want_consts);
}

#[test]
fn bindgen_single_pass_reports_diagnostics_without_panicking_on_broken_imports() {
    let dir = TempDir::create("broken-imports");
    dir.write("recant.toml", MANIFEST);
    dir.write(
        "vendor/dep/src/leaf.rc",
        "edition \"2027\"\nstruct Inner { v: Missing }\nconst BAD: u32 = nope\n",
    );
    dir.write(
        "vendor/dep/src/lib.rc",
        "edition \"2027\"\nimport \"leaf.rc\"\nstruct Pair { inner: Inner, b: u32 }\nconst LEN: u32 = BAD\n",
    );
    let src = "edition \"2027\"
import \"dep/lib.rc\" as dep
p: dep::Pair
arr: [u32; dep::LEN]
fn main() {
  p.b += 1
}
";
    let path = dir.write("main.rc", src);

    let err = parse_file_for_bindgen(&path, src, true)
        .err()
        .expect("broken imported type and const must report diagnostics");
    assert!(
        err.iter()
            .any(|d| d.message.contains("Missing") || d.message.contains("unknown")),
        "{err:?}"
    );
    let err_layout = parse_file_with_layout(&path, src, true)
        .expect_err("parse_file_with_layout must also report diagnostics without panicking");
    assert!(!err_layout.is_empty());

    let two_err_src =
        "edition \"2027\"\ntype Empty = [u32; 0]\nconst BAD: u32 = nope\nfn main() {}\n";
    let two_err_path = dir.write("two_errors.rc", two_err_src);
    let tagged_errs = read_file_tagged(&two_err_path, two_err_src, true)
        .expect_err("read_file_tagged must keep both const and array-alias diagnostics");
    let codes: Vec<String> = tagged_errs.iter().map(|d| d.code.id()).collect();
    assert!(
        codes.iter().any(|c| c == "R-WF-017") && codes.iter().any(|c| c == "R-WF-014"),
        "expected both R-WF-017 and R-WF-014, got {codes:?}: {tagged_errs:?}"
    );
}
