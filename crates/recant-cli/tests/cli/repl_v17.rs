#![doc = "`recant repl` v17 (#1888): `:ins [PROC]` and `:outs [PROC]` static R-MIR I/O audits, through the real binary."]

use crate::repl_v2::{json, repl};

const DEFS: &str = "struct Pt { x: u32, y: u32 }; p: Pt; x: u32; y: u32; \
    fn helper() { in_exch p.x; burn p.x; out_commit p.y }; \
    fn quiet() { x <=> y; burn x }; \
    fn main() { in_exch x; out_commit y; call helper(); call quiet() }; ";
const DEFS_OUT: &str = "defined Pt\ndefined p\ndefined x\ndefined y\n\
    defined helper\ndefined quiet\ndefined main\n";
const INS: &str = "ins (2):\n  main: in_exch x\n  helper: in_exch p.x\n";
const OUTS: &str = "outs (2):\n  main: out_commit y\n  helper: out_commit p.y\n";
const LIMITS: &str = "limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";

fn session(commands: &str) -> String {
    let out = repl(&[], &format!("{DEFS}{commands}"));
    out.strip_prefix(DEFS_OUT)
        .unwrap_or_else(|| panic!("the setup output is not at the start of {out}"))
        .to_owned()
}

#[test]
fn repl_v17_empty_session_has_no_ins_or_outs_and_rejects_unknown_proc() {
    assert_eq!(
        repl(
            &[],
            ":ins; :ins main; :outs; :outs main; x: u32; :ins; :ins x; :outs; :outs x"
        ),
        "no ins\nerror: unknown procedure `main`\nno outs\nerror: unknown procedure `main`\n\
         defined x\nno ins\nerror: unknown procedure `x`\nno outs\nerror: unknown procedure `x`\n"
    );
}

#[test]
fn repl_v17_ins_and_outs_list_sites_filter_by_proc_and_track_drops() {
    assert_eq!(
        session(
            ":procs; :ins; :ins main; :ins  helper ; :ins quiet; \
             :outs; :outs main; :outs  helper ; :outs quiet"
        ),
        format!(
            "procedures (3):\n  main\n  helper\n  quiet\n\
             {INS}ins in main (1):\n  main: in_exch x\n\
             ins in helper (1):\n  helper: in_exch p.x\n\
             no ins in quiet\n\
             {OUTS}outs in main (1):\n  main: out_commit y\n\
             outs in helper (1):\n  helper: out_commit p.y\n\
             no outs in quiet\n"
        )
    );
    assert_eq!(
        session(
            ":drop main; :ins; :ins main; :outs; :outs main; \
             :drop helper; :ins; :outs"
        ),
        "dropped main\nins (1):\n  helper: in_exch p.x\nerror: unknown procedure `main`\n\
         outs (1):\n  helper: out_commit p.y\nerror: unknown procedure `main`\n\
         dropped helper\nno ins\nno outs\n"
    );
}

#[test]
fn repl_v17_opt_and_validation_leave_session_state_intact() {
    let status = "items: 7, vars: 4, arrays: 0, runs: 0, undo: 8, redo: 1, marks: 1\n";
    assert_eq!(
        session(
            ":set x 7; :mark m0; :set x 11; :undo; :status; :ins; :outs; :opt on; :ins; :outs; \
             :opt off; :ins a b; :ins ghost; :outs a b; :outs ghost; :status; :limits; \
             :p x; :redo; :p x; :restore @m0; :p x"
        ),
        format!(
            "x = 7 (0x00000007)\nmarked m0 (7 items)\nx = 11 (0x0000000b)\nundone\n\
             {status}{LIMITS}{INS}{OUTS}\
             opt is on\n{INS}{OUTS}opt is off\n\
             error: expected :ins [PROC]\n\
             error: unknown procedure `ghost`\n\
             error: expected :outs [PROC]\n\
             error: unknown procedure `ghost`\n\
             {status}{LIMITS}fuel = 4\nbudget = 0\nsteps = 1000000\nengine = mir\nopt = off\n\
             x = 7\nredone\nx = 11\nrestored @m0 (7 items)\nx = 7\n"
        )
    );
}

#[test]
fn repl_v17_json_emits_full_ins_and_outs_schema() {
    json(
        &repl(
            &["--json"],
            &format!(
                "{DEFS}:ins; :ins helper; :ins quiet; :opt on; :ins main; :ins a b; :ins ghost; \
                 :opt off; :outs; :outs helper; :outs quiet; :opt on; :outs main; :outs a b; :outs ghost"
            ),
        ),
        r#"
ins = [j for j in r if j.get('kind') == 'ins']
assert all(j['ok'] for j in ins[:4]), ins
assert (ins[0]['target'], ins[0]['count'], ins[0]['opt']) == (None, 2, False)
assert ins[0]['sites'] == [
    {'proc': 'main', 'op': 'in_exch', 'var': 'x'},
    {'proc': 'helper', 'op': 'in_exch', 'var': 'p.x'},
]
assert (ins[1]['target'], ins[1]['count'], ins[1]['sites']) == (
    'helper',
    1,
    [{'proc': 'helper', 'op': 'in_exch', 'var': 'p.x'}],
)
assert (ins[2]['target'], ins[2]['count'], ins[2]['sites']) == ('quiet', 0, [])
assert (ins[3]['target'], ins[3]['count'], ins[3]['opt']) == ('main', 1, True)
assert not ins[4]['ok'] and ins[4]['error'] == 'expected :ins [PROC]'
assert not ins[5]['ok'] and ins[5]['error'] == 'unknown procedure `ghost`'

outs = [j for j in r if j.get('kind') == 'outs']
assert all(j['ok'] for j in outs[:4]), outs
assert (outs[0]['target'], outs[0]['count'], outs[0]['opt']) == (None, 2, False)
assert outs[0]['sites'] == [
    {'proc': 'main', 'op': 'out_commit', 'var': 'y'},
    {'proc': 'helper', 'op': 'out_commit', 'var': 'p.y'},
]
assert (outs[1]['target'], outs[1]['count'], outs[1]['sites']) == (
    'helper',
    1,
    [{'proc': 'helper', 'op': 'out_commit', 'var': 'p.y'}],
)
assert (outs[2]['target'], outs[2]['count'], outs[2]['sites']) == ('quiet', 0, [])
assert (outs[3]['target'], outs[3]['count'], outs[3]['opt']) == ('main', 1, True)
assert not outs[4]['ok'] and outs[4]['error'] == 'expected :outs [PROC]'
assert not outs[5]['ok'] and outs[5]['error'] == 'unknown procedure `ghost`'
"#,
    );
}

#[test]
fn repl_v17_preserves_local_names_nested_records_and_wide_labels() {
    let setup = "struct Inner { v: u32 }; struct Outer { inner: Inner }; o: Outer; w: u64; \
        fn main() { local tmp__word: u32 = 0 { in_exch tmp__word; out_commit tmp__word; burn tmp__word } \
        delocal tmp__word = 0; in_exch o.inner.v; out_commit o.inner.v; in_exch w__lo; out_commit w__hi }; ";
    let out = repl(&[], &format!("{setup}:ins; :outs"));
    assert!(
        out.contains(
            "ins (3):\n  main: in_exch tmp__word\n  main: in_exch o.inner.v\n  main: in_exch w.lo\n"
        ),
        "local `__`, nested record, and wide `.lo` labels failed in :ins: {out}"
    );
    assert!(
        out.contains(
            "outs (3):\n  main: out_commit tmp__word\n  main: out_commit o.inner.v\n  main: out_commit w.hi\n"
        ),
        "local `__`, nested record, and wide `.hi` labels failed in :outs: {out}"
    );
    json(
        &repl(
            &["--json"],
            &format!("{setup}:ins; :outs; :opt on; :ins; :outs"),
        ),
        r#"
ins = [j for j in r if j.get('kind') == 'ins']
assert len(ins) == 2 and all(j['ok'] for j in ins), ins
for row in ins:
    assert row['sites'] == [
        {'proc': 'main', 'op': 'in_exch', 'var': 'tmp__word'},
        {'proc': 'main', 'op': 'in_exch', 'var': 'o.inner.v'},
        {'proc': 'main', 'op': 'in_exch', 'var': 'w.lo'},
    ], row
outs = [j for j in r if j.get('kind') == 'outs']
assert len(outs) == 2 and all(j['ok'] for j in outs), outs
for row in outs:
    assert row['sites'] == [
        {'proc': 'main', 'op': 'out_commit', 'var': 'tmp__word'},
        {'proc': 'main', 'op': 'out_commit', 'var': 'o.inner.v'},
        {'proc': 'main', 'op': 'out_commit', 'var': 'w.hi'},
    ], row
"#,
    );
}

#[test]
fn repl_v17_help_documents_ins_and_outs() {
    let help = repl(&[], ":help");
    for line in [
        "  :ins [PROC]          list the lowered R-MIR input sites (in_exch and un_in_exch) of\n",
        "                       the session by procedure, in the order of :procs, or only those\n",
        "                       of PROC, each with its variable (optimized with :opt on);\n",
        "                       nothing is changed\n",
        "  :outs [PROC]         list the lowered R-MIR output sites (out_commit and\n",
        "                       un_out_commit) of the session by procedure, in the order of\n",
        "                       :procs, or only those of PROC, each with its variable (optimized\n",
        "                       with :opt on); nothing is changed\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}

#[test]
fn repl_manifest_dependencies_tools_and_audits_preserve_labels() {
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let pid = std::process::id();
    let dir = loop {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("recant-repl-single-pass-{pid}-{seq}"));
        match fs::create_dir(&path) {
            Ok(()) => break TempDir(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("create {}: {e}", path.display()),
        }
    };
    fs::create_dir_all(dir.0.join("vendor/dep/src")).unwrap();
    fs::write(
        dir.0.join("recant.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = \"vendor/dep\"\n",
    )
    .unwrap();
    fs::write(
        dir.0.join("vendor/dep/src/leaf.rc"),
        "edition \"2027\"\nstruct Inner { v: u32 }\n",
    )
    .unwrap();
    fs::write(
        dir.0.join("vendor/dep/src/lib.rc"),
        "edition \"2027\"\nimport \"leaf.rc\"\nstruct Pair { inner: Inner, b: u32 }\nconst STEP: u32 = 3\n",
    )
    .unwrap();
    let script = concat!(
        "import \"dep/lib.rc\" as dep; ",
        "p: dep::Pair; w: u64; arr: [u32; 2]; ",
        "fn helper() { p.inner.v += dep::STEP; p.inner.v <=> p.b; p.b <=> arr[0]; park p.b; wake p.b }; ",
        "fn main() { local tmp__word: u32 = 0 { tmp__word += 1; in_exch tmp__word; burn tmp__word; out_commit p.inner.v; w += 1; call helper() } delocal tmp__word = 0 }; ",
        ":set p.inner.v = 7; :p p; :vars; ",
        ":updates; :mems; :swaps; :burns; :parks; :horizons; :ins; :outs; :ios; :calls; :branches"
    );
    let out = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(&dir.0)
        .args(["repl", "--commands", script])
        .output()
        .expect("run recant repl");
    assert!(
        out.status.success(),
        "status={:?}\nstdout={}\nstderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for want in [
        "p.inner.v = 7 (0x00000007)\n",
        "p = { inner: { v: 7 }, b: 0 }\n",
        "  main: add tmp__word\n",
        "  main: add w.lo\n",
        "  main: add w.hi\n",
        "  helper: add p.inner.v\n",
        "  helper: exch p.b\n",
        "  helper: swap p.inner.v, p.b\n",
        "  helper: park p.b\n",
        "  helper: wake p.b\n",
        "  main: in_exch tmp__word\n",
        "  main: burn tmp__word\n",
        "  main: out_commit p.inner.v\n",
        "  main: call helper\n",
        "branches (3):\n",
    ] {
        assert!(stdout.contains(want), "missing {want:?} in:\n{stdout}");
    }

    let raw_script = concat!(
        "import \"dep/lib.rc\" as dep; ",
        "p: dep::Pair; w: u64; ",
        ":set p__inner__v 8; :set w__lo 7; :set ghost 7; :p p; :p w"
    );
    let raw_out = Command::new(env!("CARGO_BIN_EXE_recant"))
        .current_dir(&dir.0)
        .args(["repl", "--commands", raw_script])
        .output()
        .expect("run raw :set");
    assert!(raw_out.status.success(), "{raw_out:?}");
    let raw_stdout = String::from_utf8_lossy(&raw_out.stdout);
    for want in [
        "p.inner.v = 8 (0x00000008)\n",
        "w.lo = 7 (0x00000007)\n",
        "error: `ghost`: unknown variable `ghost`\n",
        "p = { inner: { v: 8 }, b: 0 }\n",
        "w = 7\n",
    ] {
        assert!(
            raw_stdout.contains(want),
            "missing {want:?} in:\n{raw_stdout}"
        );
    }
}

#[test]
fn repl_broken_transitive_import_reports_diagnostic_and_preserves_state() {
    use std::fs;
    use std::io::{BufRead, BufReader, Write};
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let pid = std::process::id();
    let dir = loop {
        let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("recant-repl-broken-import-{pid}-{seq}"));
        match fs::create_dir(&path) {
            Ok(()) => break TempDir(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("create {}: {e}", path.display()),
        }
    };
    fs::create_dir_all(dir.0.join("vendor/dep/src")).unwrap();
    fs::write(
        dir.0.join("recant.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = \"vendor/dep\"\n",
    )
    .unwrap();
    let leaf = dir.0.join("vendor/dep/src/leaf.rc");
    let valid_leaf = "edition \"2027\"\nstruct Inner { v: u32 }\n";
    let broken_leaf = "edition \"2027\"\nstruct Inner { v: Missing }\n";
    fs::write(&leaf, valid_leaf).unwrap();
    fs::write(
        dir.0.join("vendor/dep/src/lib.rc"),
        "edition \"2027\"\nimport \"leaf.rc\"\nstruct Pair { inner: Inner, b: u32 }\n",
    )
    .unwrap();

    for probe in [":state", ":p p", ":set p.inner.v 7", ":updates"] {
        fs::write(&leaf, valid_leaf).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
            .current_dir(&dir.0)
            .args(["repl", "--json"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn recant repl");
        let mut stdin = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(line.contains("\"event\":\"start\""), "{line}");

        let send = |stdin: &mut std::process::ChildStdin,
                    reader: &mut BufReader<std::process::ChildStdout>,
                    cmd: &str|
         -> String {
            writeln!(stdin, "{cmd}").unwrap();
            stdin.flush().unwrap();
            let mut resp = String::new();
            reader.read_line(&mut resp).unwrap();
            resp
        };

        for setup in [
            "import \"dep/lib.rc\" as dep",
            "p: dep::Pair",
            ":mark m0",
            ":set p.inner.v 3",
            ":undo",
        ] {
            let r = send(&mut stdin, &mut reader, setup);
            assert!(r.contains("\"ok\":true"), "{setup}: {r}");
        }

        fs::write(&leaf, broken_leaf).unwrap();
        let err = send(&mut stdin, &mut reader, probe);
        assert!(
            err.contains("\"ok\":false") && err.contains("R-WF-018"),
            "{probe}: {err}"
        );

        fs::write(&leaf, valid_leaf).unwrap();
        let marks = send(&mut stdin, &mut reader, ":marks");
        assert!(marks.contains("m0"), "{probe} marks: {marks}");
        let redo = send(&mut stdin, &mut reader, ":redo");
        assert!(redo.contains("\"ok\":true"), "{probe} redo: {redo}");
        let after = send(&mut stdin, &mut reader, ":p p");
        assert!(
            after.contains("\"ok\":true") && after.contains("v: 3"),
            "{probe} after redo: {after}"
        );

        let _ = send(&mut stdin, &mut reader, ":quit");
        drop(stdin);
        let status = child.wait().unwrap();
        assert!(status.success(), "{probe} exit: {status:?}");
    }
}
