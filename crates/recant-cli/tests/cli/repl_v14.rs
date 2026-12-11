#![doc = "`recant repl` v14 (#1828): the `:mems [PROC]` and `:swaps [PROC]` lists of R-MIR memory and swap sites, through the real binary."]

use crate::repl_v2::{json, repl};

const DEFS: &str = "struct Pt { x: u32, y: u32 }; p: Pt; arr: [u32; 4]; x: u32; y: u32; idx: u32; \
    fn helper() { p.x <=> arr[idx]; p.x <=> p.y }; \
    fn quiet() { x += 1 }; \
    fn main() { x <=> arr[idx]; x ^= arr[idx]; x <=> y; call helper(); call quiet() }; ";
const DEFS_OUT: &str = "defined Pt\ndefined p\ndefined arr\ndefined x\ndefined y\ndefined idx\n\
    defined helper\ndefined quiet\ndefined main\n";
const MEMS: &str = "mems (3):\n  main: exch x\n  main: xor x\n  helper: exch p.x\n";
const SWAPS: &str = "swaps (2):\n  main: swap x, y\n  helper: swap p.x, p.y\n";
const LIMITS: &str = "limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";

fn session(commands: &str) -> String {
    let out = repl(&[], &format!("{DEFS}{commands}"));
    out.strip_prefix(DEFS_OUT)
        .unwrap_or_else(|| panic!("the setup output is not at the start of {out}"))
        .to_owned()
}

#[test]
fn repl_v14_empty_session_has_no_sites_and_rejects_unknown_proc() {
    assert_eq!(
        repl(
            &[],
            ":mems; :swaps; :mems main; :swaps main; x: u32; :mems; :swaps; :mems x; :swaps x"
        ),
        "no mems\nno swaps\nerror: unknown procedure `main`\nerror: unknown procedure `main`\n\
         defined x\nno mems\nno swaps\nerror: unknown procedure `x`\nerror: unknown procedure `x`\n"
    );
}

#[test]
fn repl_v14_mems_and_swaps_list_sites_filter_by_proc_and_track_drops() {
    assert_eq!(
        session(
            ":procs; :mems; :mems main; :mems  helper ; :mems quiet; \
             :swaps; :swaps main; :swaps  helper ; :swaps quiet"
        ),
        format!(
            "procedures (3):\n  main\n  helper\n  quiet\n\
             {MEMS}mems in main (2):\n  main: exch x\n  main: xor x\n\
             mems in helper (1):\n  helper: exch p.x\nno mems in quiet\n\
             {SWAPS}swaps in main (1):\n  main: swap x, y\n\
             swaps in helper (1):\n  helper: swap p.x, p.y\nno swaps in quiet\n"
        )
    );
    assert_eq!(
        session(":drop main; :mems; :swaps; :mems main; :drop helper; :mems; :swaps"),
        "dropped main\nmems (1):\n  helper: exch p.x\nswaps (1):\n  helper: swap p.x, p.y\n\
         error: unknown procedure `main`\ndropped helper\nno mems\nno swaps\n"
    );
}

#[test]
fn repl_v14_opt_and_validation_leave_session_state_intact() {
    let status = "items: 9, vars: 5, arrays: 1, runs: 0, undo: 10, redo: 0, marks: 1\n";
    assert_eq!(
        session(
            ":set x 7; :mark m0; :status; :mems; :swaps; :opt on; :mems; :swaps; :opt off; \
             :mems a b; :swaps a b; :mems ghost; :swaps ghost; :status; :limits"
        ),
        format!(
            "x = 7 (0x00000007)\nmarked m0 (9 items)\n{status}{LIMITS}{MEMS}{SWAPS}\
             opt is on\n{MEMS}{SWAPS}opt is off\n\
             error: expected :mems [PROC]\nerror: expected :swaps [PROC]\n\
             error: unknown procedure `ghost`\nerror: unknown procedure `ghost`\n\
             {status}{LIMITS}fuel = 4\nbudget = 0\nsteps = 1000000\nengine = mir\nopt = off\n"
        )
    );
}

#[test]
fn repl_v14_json_emits_full_mems_and_swaps_schema() {
    json(
        &repl(
            &["--json"],
            &format!(
                "{DEFS}:mems; :mems helper; :mems quiet; :swaps; :swaps main; :swaps quiet; \
                 :opt on; :mems main; :swaps helper; :mems a b; :swaps ghost"
            ),
        ),
        r#"
m = [j for j in r if j.get('kind') == 'mems']
s = [j for j in r if j.get('kind') == 'swaps']
assert all(j['ok'] for j in m[:4]), m
assert all(j['ok'] for j in s[:4]), s
assert (m[0]['target'], m[0]['count'], m[0]['opt']) == (None, 3, False)
assert m[0]['sites'] == [
    {'proc': 'main', 'op': 'exch', 'var': 'x'},
    {'proc': 'main', 'op': 'xor', 'var': 'x'},
    {'proc': 'helper', 'op': 'exch', 'var': 'p.x'},
]
assert (m[1]['target'], m[1]['count'], m[1]['sites']) == (
    'helper',
    1,
    [{'proc': 'helper', 'op': 'exch', 'var': 'p.x'}],
)
assert (m[2]['target'], m[2]['count'], m[2]['sites']) == ('quiet', 0, [])
assert (m[3]['target'], m[3]['count'], m[3]['opt']) == ('main', 2, True)
assert not m[4]['ok'] and m[4]['error'] == 'expected :mems [PROC]'
assert (s[0]['target'], s[0]['count'], s[0]['opt']) == (None, 2, False)
assert s[0]['sites'] == [
    {'proc': 'main', 'left': 'x', 'right': 'y'},
    {'proc': 'helper', 'left': 'p.x', 'right': 'p.y'},
]
assert (s[1]['target'], s[1]['count'], s[1]['sites']) == (
    'main',
    1,
    [{'proc': 'main', 'left': 'x', 'right': 'y'}],
)
assert (s[2]['target'], s[2]['count'], s[2]['sites']) == ('quiet', 0, [])
assert (s[3]['target'], s[3]['count'], s[3]['opt']) == ('helper', 1, True)
assert not s[4]['ok'] and s[4]['error'] == 'unknown procedure `ghost`'
"#,
    );
}

#[test]
fn repl_v14_help_lists_mems_and_swaps() {
    let help = repl(&[], ":help");
    for line in [
        "  :mems [PROC]         list the memory exch and xor sites of the session by procedure,\n",
        "                       in the order of :procs, or only those of PROC, each with its\n",
        "                       variable (optimized with :opt on); nothing is changed\n",
        "  :swaps [PROC]        list the swap sites of the session by procedure, in the order\n",
        "                       of :procs, or only those of PROC, each with both swapped\n",
        "                       variables (optimized with :opt on); nothing is changed\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
