#![doc = "`recant repl` v15 (#1831): the `:burns [PROC]` and `:updates [PROC]` lists of R-MIR burn/unburn and update sites, through the real binary."]

use crate::repl_v2::{json, repl};

const DEFS: &str = "struct Pt { x: u32, y: u32 }; p: Pt; x: u32; y: u32; \
    fn helper() { p.x -= 2; p.y rotl= 3; burn p.x }; \
    fn quiet() { x <=> y }; \
    fn main() { x += 1; y ^= 5; x rotr= 4; burn y; call helper(); call quiet() }; ";
const DEFS_OUT: &str = "defined Pt\ndefined p\ndefined x\ndefined y\n\
    defined helper\ndefined quiet\ndefined main\n";
const BURNS: &str = "burns (2):\n  main: burn y\n  helper: burn p.x\n";
const UPDATES: &str = "updates (5):\n  main: add x\n  main: xor y\n  main: rotr x\n  \
    helper: sub p.x\n  helper: rotl p.y\n";
const LIMITS: &str = "limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";

fn session(commands: &str) -> String {
    let out = repl(&[], &format!("{DEFS}{commands}"));
    out.strip_prefix(DEFS_OUT)
        .unwrap_or_else(|| panic!("the setup output is not at the start of {out}"))
        .to_owned()
}

#[test]
fn repl_v15_empty_session_has_no_sites_and_rejects_unknown_proc() {
    assert_eq!(
        repl(
            &[],
            ":burns; :updates; :burns main; :updates main; x: u32; :burns; :updates; \
             :burns x; :updates x"
        ),
        "no burns\nno updates\nerror: unknown procedure `main`\nerror: unknown procedure `main`\n\
         defined x\nno burns\nno updates\nerror: unknown procedure `x`\n\
         error: unknown procedure `x`\n"
    );
}

#[test]
fn repl_v15_burns_and_updates_list_sites_filter_by_proc_and_track_drops() {
    assert_eq!(
        session(
            ":procs; :burns; :burns main; :burns  helper ; :burns quiet; \
             :updates; :updates main; :updates  helper ; :updates quiet"
        ),
        format!(
            "procedures (3):\n  main\n  helper\n  quiet\n\
             {BURNS}burns in main (1):\n  main: burn y\n\
             burns in helper (1):\n  helper: burn p.x\nno burns in quiet\n\
             {UPDATES}updates in main (3):\n  main: add x\n  main: xor y\n  main: rotr x\n\
             updates in helper (2):\n  helper: sub p.x\n  helper: rotl p.y\nno updates in quiet\n"
        )
    );
    assert_eq!(
        session(":drop main; :burns; :updates; :burns main; :drop helper; :burns; :updates"),
        "dropped main\nburns (1):\n  helper: burn p.x\n\
         updates (2):\n  helper: sub p.x\n  helper: rotl p.y\n\
         error: unknown procedure `main`\ndropped helper\nno burns\nno updates\n"
    );
}

#[test]
fn repl_v15_opt_and_validation_leave_session_state_intact() {
    let status = "items: 7, vars: 4, arrays: 0, runs: 0, undo: 8, redo: 0, marks: 1\n";
    assert_eq!(
        session(
            ":set x 7; :mark m0; :status; :burns; :updates; :opt on; :burns; :updates; :opt off; \
             :burns a b; :updates a b; :burns ghost; :updates ghost; :status; :limits"
        ),
        format!(
            "x = 7 (0x00000007)\nmarked m0 (7 items)\n{status}{LIMITS}{BURNS}{UPDATES}\
             opt is on\n{BURNS}{UPDATES}opt is off\n\
             error: expected :burns [PROC]\nerror: expected :updates [PROC]\n\
             error: unknown procedure `ghost`\nerror: unknown procedure `ghost`\n\
             {status}{LIMITS}fuel = 4\nbudget = 0\nsteps = 1000000\nengine = mir\nopt = off\n"
        )
    );
}

#[test]
fn repl_v15_json_emits_full_burns_and_updates_schema() {
    json(
        &repl(
            &["--json"],
            &format!(
                "{DEFS}:burns; :burns helper; :burns quiet; :updates; :updates main; \
                 :updates quiet; :opt on; :burns main; :updates helper; :burns a b; \
                 :updates ghost"
            ),
        ),
        r#"
b = [j for j in r if j.get('kind') == 'burns']
u = [j for j in r if j.get('kind') == 'updates']
assert all(j['ok'] for j in b[:4]), b
assert all(j['ok'] for j in u[:4]), u
assert (b[0]['target'], b[0]['count'], b[0]['opt']) == (None, 2, False)
assert b[0]['sites'] == [
    {'proc': 'main', 'op': 'burn', 'var': 'y'},
    {'proc': 'helper', 'op': 'burn', 'var': 'p.x'},
]
assert (b[1]['target'], b[1]['count'], b[1]['sites']) == (
    'helper',
    1,
    [{'proc': 'helper', 'op': 'burn', 'var': 'p.x'}],
)
assert (b[2]['target'], b[2]['count'], b[2]['sites']) == ('quiet', 0, [])
assert (b[3]['target'], b[3]['count'], b[3]['opt']) == ('main', 1, True)
assert not b[4]['ok'] and b[4]['error'] == 'expected :burns [PROC]'
assert (u[0]['target'], u[0]['count'], u[0]['opt']) == (None, 5, False)
assert u[0]['sites'] == [
    {'proc': 'main', 'op': 'add', 'var': 'x'},
    {'proc': 'main', 'op': 'xor', 'var': 'y'},
    {'proc': 'main', 'op': 'rotr', 'var': 'x'},
    {'proc': 'helper', 'op': 'sub', 'var': 'p.x'},
    {'proc': 'helper', 'op': 'rotl', 'var': 'p.y'},
]
assert (u[1]['target'], u[1]['count']) == ('main', 3)
assert [s['op'] for s in u[1]['sites']] == ['add', 'xor', 'rotr']
assert (u[2]['target'], u[2]['count'], u[2]['sites']) == ('quiet', 0, [])
assert (u[3]['target'], u[3]['count'], u[3]['opt']) == ('helper', 2, True)
assert not u[4]['ok'] and u[4]['error'] == 'unknown procedure `ghost`'
"#,
    );
}

#[test]
fn repl_v15_help_lists_burns_and_updates() {
    let help = repl(&[], ":help");
    for line in [
        "  :burns [PROC]        list the lowered R-MIR burn and unburn sites of the session by\n",
        "                       procedure, in the order of :procs, or only those of PROC, each\n",
        "                       with its variable (optimized with :opt on; uncalled parameterized\n",
        "                       procedures have no lowered body, unlike :check and :zero-burn);\n",
        "                       nothing is changed\n",
        "  :updates [PROC]      list the update sites (add, sub, xor, rotl, rotr) of the session\n",
        "                       by procedure, in the order of :procs, or only those of PROC, each\n",
        "                       with its variable (optimized with :opt on); nothing is changed\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}

#[test]
fn repl_v15_preserves_double_underscore_names_and_documents_uncalled_param_procs() {
    let out = repl(
        &[],
        "struct S { a__b: u32 }; s__1: S; foo__bar: u32; \
         fn main() { foo__bar += 1; burn foo__bar; s__1.a__b ^= 2; burn s__1.a__b }; \
         :updates; :burns; :p foo__bar",
    );
    assert!(
        out.contains("updates (2):\n  main: add foo__bar\n  main: xor s__1.a__b\n"),
        "{out}"
    );
    assert!(
        out.contains("burns (2):\n  main: burn foo__bar\n  main: burn s__1.a__b\n"),
        "{out}"
    );
    assert!(out.contains("foo__bar = 0\n"), "{out}");

    json(
        &repl(
            &["--json"],
            "struct S { a__b: u32 }; s__1: S; foo__bar: u32; \
             fn main() { foo__bar += 1; burn foo__bar; s__1.a__b ^= 2; burn s__1.a__b }; \
             :updates; :burns",
        ),
        r#"
u = [j for j in r if j.get('kind') == 'updates'][0]
b = [j for j in r if j.get('kind') == 'burns'][0]
assert u['sites'] == [
    {'proc': 'main', 'op': 'add', 'var': 'foo__bar'},
    {'proc': 'main', 'op': 'xor', 'var': 's__1.a__b'},
], u
assert b['sites'] == [
    {'proc': 'main', 'op': 'burn', 'var': 'foo__bar'},
    {'proc': 'main', 'op': 'burn', 'var': 's__1.a__b'},
], b
"#,
    );

    let uncalled = repl(
        &[],
        "x: u32; fn param_burn(v: &mut u32) { burn v }; :burns; :check; :zero-burn; \
         fn main() { call param_burn(&mut x) }; :procs; :burns",
    );
    assert!(
        uncalled.contains(
            "no burns\ncheck ok: 0 procedures, 1 vars, 0 memory words, zero-burn no (1 burn)\n\
             zero-burn failed: 1 burn/unburn in `param_burn`\n"
        ),
        "{uncalled}"
    );
    assert!(
        uncalled.contains("burns (1):\n  param_burn__x: burn x\n"),
        "{uncalled}"
    );
}
