#![doc = "`recant repl` v16 (#1883): `:horizons [PROC]` static R-MIR audit and local-slot name preservation, through the real binary."]

use crate::repl_v2::{json, repl, repl_skipped};

const DEFS: &str = "struct Pt { x: u32, y: u32 }; p: Pt; x: u32; y: u32; \
    fn helper() { in_exch p.x; burn p.x }; \
    fn quiet() { x <=> y }; \
    fn main() { out_commit y; call helper(); burn x; call quiet() }; ";
const DEFS_OUT: &str = "defined Pt\ndefined p\ndefined x\ndefined y\n\
    defined helper\ndefined quiet\ndefined main\n";
const HORIZONS: &str = "horizons (4):\n  main: out_commit y\n  main: burn x\n  \
    helper: in_exch p.x\n  helper: burn p.x\n";
const LIMITS: &str = "limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";

fn session(commands: &str) -> String {
    session_skipped(commands, 0)
}

#[doc = "[`session`] with `warned` I/O skip warnings of `:opt on` on stderr (`repl_skipped`)."]
fn session_skipped(commands: &str, warned: usize) -> String {
    let out = repl_skipped(&[], &format!("{DEFS}{commands}"), warned);
    out.strip_prefix(DEFS_OUT)
        .unwrap_or_else(|| panic!("the setup output is not at the start of {out}"))
        .to_owned()
}

#[test]
fn repl_v16_empty_session_has_no_horizons_and_rejects_unknown_proc() {
    assert_eq!(
        repl(
            &[],
            ":horizons; :horizons main; x: u32; :horizons; :horizons x"
        ),
        "no horizons\nerror: unknown procedure `main`\ndefined x\nno horizons\nerror: unknown procedure `x`\n"
    );
}

#[test]
fn repl_v16_horizons_lists_sites_filters_by_proc_and_tracks_drops() {
    assert_eq!(
        session(":procs; :horizons; :horizons main; :horizons  helper ; :horizons quiet"),
        format!(
            "procedures (3):\n  main\n  helper\n  quiet\n\
             {HORIZONS}horizons in main (2):\n  main: out_commit y\n  main: burn x\n\
             horizons in helper (2):\n  helper: in_exch p.x\n  helper: burn p.x\n\
             no horizons in quiet\n"
        )
    );
    assert_eq!(
        session(":drop main; :horizons; :horizons main; :drop helper; :horizons"),
        "dropped main\nhorizons (2):\n  helper: in_exch p.x\n  helper: burn p.x\n\
         error: unknown procedure `main`\ndropped helper\nno horizons\n"
    );
}

#[test]
fn repl_v16_opt_and_validation_leave_session_state_intact() {
    let status = "items: 7, vars: 4, arrays: 0, runs: 0, undo: 8, redo: 0, marks: 1\n";
    assert_eq!(
        session_skipped(
            ":set x 7; :mark m0; :status; :horizons; :opt on; :horizons; :opt off; \
             :horizons a b; :horizons ghost; :status; :limits",
            1
        ),
        format!(
            "x = 7 (0x00000007)\nmarked m0 (7 items)\n{status}{LIMITS}{HORIZONS}\
             opt is on\n{HORIZONS}opt is off\n\
             error: expected :horizons [PROC]\n\
             error: unknown procedure `ghost`\n\
             {status}{LIMITS}fuel = 4\nbudget = 0\nsteps = 1000000\nengine = mir\nopt = off\n"
        )
    );
}

#[test]
fn repl_v16_json_emits_full_horizons_schema() {
    json(
        &repl_skipped(
            &["--json"],
            &format!(
                "{DEFS}:horizons; :horizons helper; :horizons quiet; :opt on; \
                 :horizons main; :horizons a b; :horizons ghost"
            ),
            2,
        ),
        r#"
h = [j for j in r if j.get('kind') == 'horizons']
assert all(j['ok'] for j in h[:4]), h
assert (h[0]['target'], h[0]['count'], h[0]['opt']) == (None, 4, False)
assert h[0]['sites'] == [
    {'proc': 'main', 'op': 'out_commit', 'var': 'y'},
    {'proc': 'main', 'op': 'burn', 'var': 'x'},
    {'proc': 'helper', 'op': 'in_exch', 'var': 'p.x'},
    {'proc': 'helper', 'op': 'burn', 'var': 'p.x'},
]
assert (h[1]['target'], h[1]['count'], h[1]['sites']) == (
    'helper',
    2,
    [
        {'proc': 'helper', 'op': 'in_exch', 'var': 'p.x'},
        {'proc': 'helper', 'op': 'burn', 'var': 'p.x'},
    ],
)
assert (h[2]['target'], h[2]['count'], h[2]['sites']) == ('quiet', 0, [])
assert (h[3]['target'], h[3]['count'], h[3]['opt']) == ('main', 2, True)
assert not h[4]['ok'] and h[4]['error'] == 'expected :horizons [PROC]'
assert not h[5]['ok'] and h[5]['error'] == 'unknown procedure `ghost`'
"#,
    );
}

#[test]
fn repl_v16_preserves_double_underscore_local_variable_names_in_audits() {
    let setup = "fn main() { local tmp__word: u32 = 0 { tmp__word += 1; burn tmp__word } delocal tmp__word = 0 }; ";
    let out = repl(&[], &format!("{setup}:updates; :burns; :horizons"));
    assert!(
        out.contains(
            "updates (3):\n  main: xor tmp__word\n  main: add tmp__word\n  main: xor tmp__word\n"
        ),
        "local variable `__` must not become `.` in :updates: {out}"
    );
    assert!(
        out.contains("burns (1):\n  main: burn tmp__word\n"),
        "local variable `__` must not become `.` in :burns: {out}"
    );
    assert!(
        out.contains("horizons (1):\n  main: burn tmp__word\n"),
        "local variable `__` must not become `.` in :horizons: {out}"
    );

    json(
        &repl(
            &["--json"],
            &format!("{setup}:updates; :burns; :horizons; :opt on; :updates; :burns; :horizons"),
        ),
        r#"
u = [j for j in r if j.get('kind') == 'updates']
assert len(u) == 2 and all(j['ok'] for j in u), u
assert all(s['var'] == 'tmp__word' for row in u for s in row['sites']), u
assert [s['op'] for s in u[0]['sites']] == ['xor', 'add', 'xor'], u[0]
assert [s['op'] for s in u[1]['sites']] == ['add'], u[1]
for kind in ('burns', 'horizons'):
    rows = [j for j in r if j.get('kind') == kind]
    assert len(rows) == 2 and all(j['ok'] for j in rows), rows
    for row in rows:
        assert row['sites'] == [{'proc': 'main', 'op': 'burn', 'var': 'tmp__word'}], row
"#,
    );
}

#[test]
fn repl_v16_help_documents_horizons() {
    let help = repl(&[], ":help");
    for line in [
        "  :horizons [PROC]     list the lowered irreversible R-MIR horizon sites (burn, unburn,\n",
        "                       in_exch, in_end, out_commit, and their inverses) of the session by\n",
        "                       procedure, in the order of :procs, or only those of PROC, each\n",
        "                       with its variable (optimized with :opt on); nothing is changed\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
