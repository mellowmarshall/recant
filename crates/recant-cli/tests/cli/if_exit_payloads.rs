use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::PathBuf;

const ROOT: &str = "edition \"2027\"
struct Pt { x: u32, y: u32 }
enum Nest { Off, Pair(Pt) }
nest: Nest
nests: [Nest; 2]
i: u32
out: u32
fn rd(v: &Pt, o: &mut u32) { o += v.x }
fn bp(v: &mut Pt) { v.x += 1 }
fn tw(v: &mut Pt) { cant bp(&mut v) }
fn pr(n: &Nest, o: &mut u32) { match n { Nest::Pair(p) => { if p.x == 1 { cant rd(&p, &mut o) } }, Nest::Off => {} } }
";

const ROOT_MAIN: &str = "fn main() {
  match nests[i] { Nest::Pair(p) if p.x == 1 => { cant rd(&p, &mut out) }, Nest::Pair(p) => { cant rd(&p, &mut out); cant rd(&p, &mut out) }, Nest::Off => {} }
  match nest { Nest::Pair(p) => { if p.y == 2 { cant rd(&p, &mut out) } }, Nest::Off => {} }
  cant pr(&nest, &mut out)
}
";

const ROOT_VECTORS: [(&str, &str); 2] = [
    ("1,1,2,1,0,0,0,0,0,1,0,1,0,5", "1,1,2,1,3,0,0,0,0,1,0,1,0,5"),
    (
        "1,7,3,0,10,0,0,0,1,0,4,0,0,0",
        "1,7,3,0,18,0,0,0,1,0,4,0,0,0",
    ),
];

const LIB: &str = "edition \"2027\"
struct Pt { x: u32, y: u32 }
struct Inner { a: u32 }
struct Outer { inner: Inner, x: u32 }
struct WideInner { x: u64 }
enum Nest { Off, Pair(Pt) }
enum Deep { Off, Wrap(Outer) }
enum Wide { Off, Wrap(WideInner) }
fn bp(v: &mut Pt) { v.x += v.y }
fn rd(v: &Pt, o: &mut u32) { o += v.x }
fn bi(v: &mut Inner) { v.a += 1 }
fn bw(v: &mut WideInner) { v.x += 1 }
";

const MODULE: &str = "edition \"2027\"
import \"lib.rc\"
fn fa(xs: &mut [Nest; 2], j: &u32) { match xs[j] { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }
fn fd(d: &mut Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }
fn fw(x: &mut Wide) { match x { Wide::Wrap(w) => { cant bw(&mut w) }, Wide::Off => {} } }
fn fr(n: &Nest, o: &mut u32) { match n { Nest::Pair(p) => { if p.x == 5 { cant rd(&p, &mut o) } }, Nest::Off => {} } }
";

const IMPORTER: &str = "edition \"2027\"
import \"lib.rc\"
import \"pa.rc\"
import \"pb.rc\"
import \"mod.rc\"
na: Nest
nb: Nest
ns: [Nest; 2]
da: Deep
wa: Wide
k: u32
out: u32
fn main() { cant pa(&mut na); cant pb(&mut nb); cant fa(&mut ns, &k); cant fd(&mut da); cant fw(&mut wa); cant fr(&na, &mut out) }
";

const IMPORT_START: &str = "1,2,3,1,10,1,1,9,5,1,4294967295,0,1,0,0,0,0,0,1,0,4,0,6";
const IMPORT_END: &str = "1,5,3,1,11,1,1,10,5,1,0,1,1,5,0,0,0,0,1,0,10,0,6";

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let dir = Temp::new(tag).path().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn imports(tag: &str) -> (Dir, String) {
        let dir = Dir::new(tag);
        dir.write("lib.rc", LIB);
        dir.write("mod.rc", MODULE);
        for name in ["pa", "pb"] {
            dir.write(
                &format!("{name}.rc"),
                &format!("edition \"2027\"\nimport \"lib.rc\"\nfn {name}(n: &mut Nest) {{ match n {{ Nest::Pair(p) => {{ cant bp(&mut p) }}, Nest::Off => {{}} }} }}\n"),
            );
        }
        let main = dir.write("main.rc", IMPORTER);
        (dir, main)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn shown(store: &str) -> String {
    format!("[{}]", store.replace(',', ", "))
}

fn round_trip(path: &str, start: &str, end: &str) {
    for engine in ["mir", "emu"] {
        for opt in [false, true] {
            let mut forward = vec!["run", path, "--store", start, "--engine", engine];
            forward.extend(opt.then_some("--opt"));
            let ran = recant(&forward);
            assert_eq!(ran.code, Exit::Ok, "{engine} {opt}: {ran:?}");
            assert_eq!(ran.out.trim(), shown(end), "{engine} {opt}: {ran:?}");
            let mut backward = vec![
                "run",
                path,
                "--store",
                end,
                "--engine",
                engine,
                "--backward",
            ];
            backward.extend(opt.then_some("--opt"));
            let ran = recant(&backward);
            assert_eq!(ran.code, Exit::Ok, "{engine} {opt}: {ran:?}");
            assert_eq!(ran.out.trim(), shown(start), "{engine} {opt}: {ran:?}");
        }
    }
}

fn refused(path: &str, code: &str, context: &str) {
    let ran = recant(&["check", path]);
    assert_eq!(ran.code, Exit::Diagnostics, "{context}: {ran:?}");
    let report = format!("{}{}", ran.out, ran.err);
    assert!(report.contains(code), "{context}: {report}");
    assert!(
        !report.contains('$') && !report.contains("__") && !report.contains("payload_"),
        "{context}: {report}"
    );
}

#[test]
fn if_exit_payloads_read_only_conditions_check_and_round_trip() {
    let file = Temp::with("if-exit-payloads-root.rc", &format!("{ROOT}{ROOT_MAIN}"));
    let path = file.path().to_str().unwrap();
    let checked = recant(&["check", path]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    for (start, end) in ROOT_VECTORS {
        round_trip(path, start, end);
    }
}

#[test]
fn if_exit_payloads_imported_payload_procedures_check_and_round_trip() {
    let (_dir, main) = Dir::imports("if-exit-payloads-imports");
    let checked = recant(&["check", main.as_str()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    round_trip(&main, IMPORT_START, IMPORT_END);
}

#[test]
fn if_exit_payloads_check_reports_clean_root_rejections() {
    for (tag, body, code, says) in [
        (
            "omitted",
            "fn main() { match nests[i] { Nest::Pair(p) => { if p.x == 1 { cant tw(&mut p) } }, Nest::Off => {} } }",
            "R-WF-026",
            "`nests.p0` is modified",
        ),
        (
            "guard",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) if p.x == 1 => { cant bp(&mut p) }, Nest::Pair(p) => {}, Nest::Off => {} } }\nfn main() {}",
            "R-WF-026",
            "`n.p0` is modified",
        ),
        (
            "for",
            "fn main() { match nests[i] { Nest::Pair(p) => { for j in 0..p.x { cant bp(&mut p) } }, Nest::Off => {} } }",
            "R-WF-010",
            "must not write",
        ),
        (
            "with",
            "fn main() { match nests[i] { Nest::Pair(p) => { with { out += 1 } do { if p.x == 1 { cant bp(&mut p) } } }, Nest::Off => {} } }",
            "R-WF-026",
            "is modified",
        ),
    ] {
        let file = Temp::with(
            &format!("if-exit-payloads-{tag}.rc"),
            &format!("{ROOT}{body}\n"),
        );
        let path = file.path().to_str().unwrap();
        refused(path, code, tag);
        let report = recant(&["check", path]);
        assert!(
            format!("{}{}", report.out, report.err).contains(says),
            "{tag}: {report:?}"
        );
    }
}

#[test]
fn if_exit_payloads_check_reports_clean_imported_rejections() {
    for (tag, module, main, code) in [
        (
            "shared",
            "fn f(n: &Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
            "fn main() { cant f(&na) }",
            "R-CHG-009",
        ),
        (
            "alias",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { cant rd(&p, &mut p.y) }, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
            "R-CHG-010",
        ),
        (
            "omitted",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { if p.x == 1 { cant bp(&mut p) } }, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
            "R-WF-026",
        ),
        (
            "for",
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { for j in 0..p.x { cant bp(&mut p) } }, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
            "R-WF-010",
        ),
        (
            "with",
            "fn f(n: &mut Nest) { with { let d: Nest = n } do { match d { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } } }",
            "fn main() { cant f(&mut na) }",
            "R-WF-028",
        ),
    ] {
        let dir = Dir::new(&format!("if-exit-payloads-bad-{tag}"));
        dir.write("lib.rc", LIB);
        dir.write(
            "bad.rc",
            &format!("edition \"2027\"\nimport \"lib.rc\"\n{module}\n"),
        );
        let path = dir.write(
            "main.rc",
            &format!("edition \"2027\"\nimport \"lib.rc\"\nimport \"bad.rc\"\nna: Nest\n{main}\n"),
        );
        refused(&path, code, tag);
        let ran = recant(&["check", path.as_str()]);
        assert!(
            format!("{}{}", ran.out, ran.err).contains("in imported file `bad.rc`"),
            "{tag}: {ran:?}"
        );
    }
}
