#![doc = "`recant repl` v12 (#1772): `:clear marks|m | history|h | all`, and the `:parks` and `:ios` lists of park/wake and I/O sites, through the real binary."]

use crate::repl_v2::{json, repl, repl_skipped};

const COUNTER: &str = "x: u32; fn main() { x += 1 }; ";
const COUNTER_OUT: &str = "defined x\ndefined main\n";
const SITES: &str = "struct Point { x: u32, y: u32 }; p: Point; x: u32; z: u32; \
    fn helper() { park p.x; wake p.x; in_exch p.x; out_commit p.x }; \
    fn main() { park x; parkz z; wakez z; wake x; in_exch x; out_commit x; call helper() }; ";
const SITES_OUT: &str = "defined Point\ndefined p\ndefined x\ndefined z\ndefined helper\n\
    defined main\n";
const PARKS: &str = "parks (6):\n  main: park x\n  main: parkz z\n  main: wakez z\n  \
    main: wake x\n  helper: park p.x\n  helper: wake p.x\n";
const IOS: &str = "ios (4):\n  main: in_exch x\n  main: out_commit x\n  helper: in_exch p.x\n  \
    helper: out_commit p.x\n";
const EXPECTS: &str = "error: :clear expects marks|m, history|h or all\n";
const LIMITS: &str = "limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";
const ITEMS: &str = "declarations:\n  x: u32\nitems:\n  fn main() { x += 1 }\n";

#[doc = "The output of `commands` after `setup`, whose own output must be `setup_out`."]
fn after(setup: &str, setup_out: &str, commands: &str) -> String {
    after_skipped(setup, setup_out, commands, 0)
}

#[doc = "[`after`] with `warned` I/O skip warnings of `:opt on` on stderr (`repl_skipped`)."]
fn after_skipped(setup: &str, setup_out: &str, commands: &str, warned: usize) -> String {
    let out = repl_skipped(&[], &format!("{setup}{commands}"), warned);
    out.strip_prefix(setup_out)
        .unwrap_or_else(|| panic!("the setup output is not at the start of {out}"))
        .to_owned()
}

fn counter(commands: &str) -> String {
    after(COUNTER, COUNTER_OUT, commands)
}

fn sites(commands: &str, warned: usize) -> String {
    after_skipped(SITES, SITES_OUT, commands, warned)
}

#[test]
fn repl_v12_clear_counts_zero_one_and_two_of_each_bucket() {
    assert_eq!(
        counter(
            ":clear marks; :clear m; :clear history; :clear h; :clear all; :mark a; \
             :clear marks; :mark a; :mark b; :clear m; :run; :clear history; :run; :run; \
             :clear h; :mark a; :run; :clear all; :mark a; :mark b; :run; :run; :clear all; \
             :marks; :history; :back"
        ),
        "cleared 0 marks\ncleared 0 marks\ncleared 0 runs\ncleared 0 runs\n\
         cleared 0 marks, 0 runs\nmarked a (2 items)\ncleared 1 mark\nmarked a (2 items)\n\
         marked b (2 items)\ncleared 2 marks\nx: 0 -> 1 (0x00000001)\ncleared 1 run\n\
         x: 1 -> 2 (0x00000002)\nx: 2 -> 3 (0x00000003)\ncleared 2 runs\nmarked a (2 items)\n\
         x: 3 -> 4 (0x00000004)\ncleared 1 mark, 1 run\nmarked a (2 items)\n\
         marked b (2 items)\nx: 4 -> 5 (0x00000005)\nx: 5 -> 6 (0x00000006)\n\
         cleared 2 marks, 2 runs\nno marks\nno run history\nerror: no :run to reverse\n"
    );
}

#[test]
fn repl_v12_clear_marks_keeps_everything_else() {
    let status = |marks: usize| {
        format!("items: 2, vars: 1, arrays: 0, runs: 2, undo: 4, redo: 1, marks: {marks}\n{LIMITS}")
    };
    for verb in ["marks", "m"] {
        assert_eq!(
            counter(&format!(
                ":run; :run; :mark a; :set x 9; :undo; :status; :clear {verb}; :status; \
                 :history; :marks; :items; :store; :restore @a; :redo; :store; :undo; :back; \
                 :store"
            )),
            format!(
                "x: 0 -> 1 (0x00000001)\nx: 1 -> 2 (0x00000002)\nmarked a (2 items)\n\
                 x = 9 (0x00000009)\nundone\n{}cleared 1 mark\n{}  1: fn main\n  2: fn main\n\
                 no marks\n{ITEMS}x = 2 (0x00000002)\nerror: no mark `a`\nredone\n\
                 x = 9 (0x00000009)\nundone\nx: 2 -> 1 (0x00000001)\nx = 1 (0x00000001)\n",
                status(1),
                status(0)
            )
        );
    }
}

#[test]
fn repl_v12_clear_history_keeps_everything_else() {
    let status = |runs: usize| {
        format!("items: 2, vars: 1, arrays: 0, runs: {runs}, undo: 4, redo: 1, marks: 1\n{LIMITS}")
    };
    for verb in ["history", "h"] {
        assert_eq!(
            counter(&format!(
                ":run; :run; :mark a; :set x 9; :undo; :status; :clear {verb}; :status; \
                 :marks; :history; :back; :items; :store; :redo; :store; :undo; :undo; \
                 :history; :store"
            )),
            format!(
                "x: 0 -> 1 (0x00000001)\nx: 1 -> 2 (0x00000002)\nmarked a (2 items)\n\
                 x = 9 (0x00000009)\nundone\n{}cleared 2 runs\n{}a  (2 items, 2 runs)\n\
                 no run history\nerror: no :run to reverse\n{ITEMS}x = 2 (0x00000002)\n\
                 redone\nx = 9 (0x00000009)\nundone\nundone\n  1: fn main\n\
                 x = 1 (0x00000001)\n",
                status(2),
                status(0)
            )
        );
    }
}

#[test]
fn repl_v12_clear_all_keeps_definitions_store_undo_and_redo() {
    assert_eq!(
        counter(
            ":run; :run; :mark a; :mark b; :set x 9; :undo; :clear all; :status; :marks; \
             :history; :back; :items; :store; :redo; :store; :undo; :run; :store"
        ),
        format!(
            "x: 0 -> 1 (0x00000001)\nx: 1 -> 2 (0x00000002)\nmarked a (2 items)\n\
             marked b (2 items)\nx = 9 (0x00000009)\nundone\ncleared 2 marks, 2 runs\n\
             items: 2, vars: 1, arrays: 0, runs: 0, undo: 4, redo: 1, marks: 0\n{LIMITS}\
             no marks\nno run history\nerror: no :run to reverse\n{ITEMS}\
             x = 2 (0x00000002)\nredone\nx = 9 (0x00000009)\nundone\n\
             x: 2 -> 3 (0x00000003)\nx = 3 (0x00000003)\n"
        )
    );
}

#[test]
fn repl_v12_clear_errors_remove_nothing() {
    assert_eq!(
        counter(
            ":run; :mark a; :set x 9; :undo; :clear; :clear nope; :clear m h; :clear ALL; \
             :clear Marks; :clear all all; :clear  ; :status; :marks; :history; :redo; \
             :undo; :back; :store"
        ),
        format!(
            "x: 0 -> 1 (0x00000001)\nmarked a (2 items)\nx = 9 (0x00000009)\nundone\n\
             {}items: 2, vars: 1, arrays: 0, runs: 1, undo: 3, redo: 1, marks: 1\n{LIMITS}\
             a  (2 items, 1 runs)\n  1: fn main\nredone\nundone\nx: 1 -> 0 (0x00000000)\n\
             x = 0 (0x00000000)\n",
            EXPECTS.repeat(7)
        )
    );
}

#[test]
fn repl_v12_json_clear_fields() {
    json(
        &repl(
            &["--json"],
            &format!(
                "{COUNTER}:clear marks; :clear m; :clear history; :clear h; :clear all; \
                 :mark a; :clear m; :mark a; :mark b; :clear marks; :run; :clear h; :run; \
                 :run; :clear history; :mark a; :run; :clear all; :mark a; :mark b; :run; \
                 :run; :set x 9; :undo; :status; :clear; :clear nope; :clear m h; \
                 :clear ALL; :status; :clear all; :status; :back; :redo"
            ),
        ),
        "c=[j for j in r if j.get('kind')=='clear']\n\
         s=[j for j in r if j.get('kind')=='status']\n\
         ok=[j for j in c if j['ok']]\n\
         got=[(j['target'],j['marks'],j['runs'],j['text']) for j in ok]\n\
         want=[('marks',0,0,'cleared 0 marks\\n'),('marks',0,0,'cleared 0 marks\\n'),\
         ('history',0,0,'cleared 0 runs\\n'),('history',0,0,'cleared 0 runs\\n'),\
         ('all',0,0,'cleared 0 marks, 0 runs\\n'),('marks',1,0,'cleared 1 mark\\n'),\
         ('marks',2,0,'cleared 2 marks\\n'),('history',0,1,'cleared 1 run\\n'),\
         ('history',0,2,'cleared 2 runs\\n'),('all',1,1,'cleared 1 mark, 1 run\\n'),\
         ('all',2,2,'cleared 2 marks, 2 runs\\n')]\n\
         assert got==want, got\n\
         assert all(type(j['marks']) is int and type(j['runs']) is int for j in ok)\n\
         assert all('value' not in j for j in ok)\n\
         bad=[j for j in c if not j['ok']]\n\
         assert [j['input'] for j in bad]==[':clear',':clear nope',':clear m h',':clear ALL']\n\
         assert all(j['error']==':clear expects marks|m, history|h or all' for j in bad)\n\
         assert all('target' not in j and 'marks' not in j and 'runs' not in j for j in bad)\n\
         v=lambda j:[j['items'],j['runs'],j['undo'],j['redo'],j['marks']]\n\
         assert v(s[0])==v(s[1])==[2,2,8,1,2], s[0]\n\
         assert v(s[2])==[2,0,8,1,0], s[2]\n\
         assert all(j['store']=={'vars':{'x':6},'arrays':{}} for j in s+bad+ok[-1:])\n\
         b=[j for j in r if j.get('kind')=='back']\n\
         assert b[0]['ok'] is False and b[0]['error']=='no :run to reverse'\n\
         d=[j for j in r if j.get('kind')=='redo']\n\
         assert d[0]['ok'] is True and d[0]['store']['vars']=={'x':9}\n\
         assert len(c)==15 and len(ok)==11",
    );
}

#[test]
fn repl_v12_parks_lists_each_site_by_procedure() {
    assert_eq!(
        repl(
            &[],
            ":parks; x: u32; :parks; fn helper() { parkz x; wakez x }; :parks; \
             fn main() { park x; wake x; call helper() }; :parks; :drop main; :parks; \
             :drop helper; :parks"
        ),
        "no park/wake sites\ndefined x\nno park/wake sites\ndefined helper\n\
         parks (2):\n  helper: parkz x\n  helper: wakez x\ndefined main\n\
         parks (4):\n  main: park x\n  main: wake x\n  helper: parkz x\n  helper: wakez x\n\
         dropped main\nparks (2):\n  helper: parkz x\n  helper: wakez x\ndropped helper\n\
         no park/wake sites\n"
    );
    assert_eq!(
        sites(
            ":parks; :opt on; :parks; :opt off; :parks; :parks x; :parks  a b",
            1
        ),
        format!(
            "{PARKS}opt is on\n{PARKS}opt is off\n{PARKS}error: :parks takes no argument\n\
             error: :parks takes no argument\n"
        )
    );
}

#[test]
fn repl_v12_ios_lists_each_site_by_procedure() {
    assert_eq!(
        repl(
            &[],
            ":ios; x: u32; :ios; fn helper() { out_commit x }; :ios; \
             fn main() { in_exch x; call helper() }; :ios; :drop main; :ios; :drop helper; \
             :ios"
        ),
        "no I/O sites\ndefined x\nno I/O sites\ndefined helper\nios (1):\n  \
         helper: out_commit x\ndefined main\nios (2):\n  main: in_exch x\n  \
         helper: out_commit x\ndropped main\nios (1):\n  helper: out_commit x\n\
         dropped helper\nno I/O sites\n"
    );
    assert_eq!(
        sites(":ios; :opt on; :ios; :opt off; :ios; :ios x; :ios  a b", 1),
        format!(
            "{IOS}opt is on\n{IOS}opt is off\n{IOS}error: :ios takes no argument\n\
             error: :ios takes no argument\n"
        )
    );
}

#[test]
fn repl_v12_parks_and_ios_follow_a_variable_through_other_instructions() {
    assert_eq!(
        repl(
            &[],
            "x: u32; y: u32; a: [u32; 2]; \
             fn main() { x += 1; x <=> y; y <=> a[0]; park y; wake y; x ^= 3; out_commit x; \
             if y == 0 { park x; wake x } else { in_exch y } fi y == 0 }; :parks; :ios"
        ),
        "defined x\ndefined y\ndefined a\ndefined main\n\
         parks (4):\n  main: park y\n  main: wake y\n  main: park x\n  main: wake x\n\
         ios (2):\n  main: out_commit x\n  main: in_exch y\n"
    );
}

#[test]
fn repl_v12_parks_and_ios_change_nothing() {
    let status = "items: 2, vars: 1, arrays: 0, runs: 1, undo: 3, redo: 1, marks: 1\n";
    let probes = ":parks; :ios; :parks x; :ios x";
    let probed = "parks (2):\n  main: park x\n  main: wake x\nno I/O sites\n\
        error: :parks takes no argument\nerror: :ios takes no argument\n";
    assert_eq!(
        repl(
            &[],
            &format!(
                "x: u32; fn main() {{ x += 5; park x; wake x }}; :run; :set x 9; :undo; \
                 :mark k; :status; :store; :marks; :history; {probes}; :status; :store; \
                 :marks; :history; :redo; :store; :undo; :back; :store"
            )
        ),
        format!(
            "defined x\ndefined main\nx: 0 -> 5 (0x00000005)\nx = 9 (0x00000009)\nundone\n\
             marked k (2 items)\n{status}{LIMITS}x = 5 (0x00000005)\nk  (2 items, 1 runs)\n  \
             1: fn main\n{probed}{status}{LIMITS}x = 5 (0x00000005)\nk  (2 items, 1 runs)\n  \
             1: fn main\nredone\nx = 9 (0x00000009)\nundone\nx: 5 -> 0 (0x00000000)\n\
             x = 0 (0x00000000)\n"
        )
    );
}

#[test]
fn repl_v12_json_parks_and_ios_fields() {
    json(
        &repl_skipped(
            &["--json"],
            &format!(
                ":parks; :ios; {SITES}:parks; :ios; :opt on; :parks; :ios; :opt off; \
                 :parks x; :ios x; :drop main; :parks; :ios"
            ),
            2,
        ),
        "p=[j for j in r if j.get('kind')=='parks']\n\
         i=[j for j in r if j.get('kind')=='ios']\n\
         v=lambda j:[(s['proc'],s['op'],s['var']) for s in j['sites']]\n\
         assert (p[0]['count'],p[0]['sites'],p[0]['text'])==(0,[],'no park/wake sites\\n')\n\
         assert (i[0]['count'],i[0]['sites'],i[0]['text'])==(0,[],'no I/O sites\\n')\n\
         parks=[('main','park','x'),('main','parkz','z'),('main','wakez','z'),\
         ('main','wake','x'),('helper','park','p.x'),('helper','wake','p.x')]\n\
         ios=[('main','in_exch','x'),('main','out_commit','x'),('helper','in_exch','p.x'),\
         ('helper','out_commit','p.x')]\n\
         assert v(p[1])==parks and p[1]['count']==6, p[1]\n\
         assert v(i[1])==ios and i[1]['count']==4, i[1]\n\
         assert p[1]['text']=='parks (6):\\n'+''.join('  %s: %s %s\\n'%s for s in parks)\n\
         assert i[1]['text']=='ios (4):\\n'+''.join('  %s: %s %s\\n'%s for s in ios)\n\
         assert v(p[2])==parks and v(i[2])==ios\n\
         assert [j['opt'] for j in p[:3]]==[False,False,True]\n\
         assert [j['opt'] for j in i[:3]]==[False,False,True]\n\
         assert all(set(s)=={'proc','op','var'} for j in p[:3]+i[:3] for s in j['sites'])\n\
         assert all(j['ok'] is True and 'value' not in j for j in p[:3]+i[:3])\n\
         assert p[3]['ok'] is False and p[3]['error']==':parks takes no argument'\n\
         assert i[3]['ok'] is False and i[3]['error']==':ios takes no argument'\n\
         assert all('sites' not in j and 'count' not in j for j in [p[3],i[3]])\n\
         assert v(p[4])==parks[4:] and v(i[4])==ios[2:]\n\
         assert all(j['store']==p[1]['store'] for j in p[1:]+i[1:])\n\
         assert len(p)==5 and len(i)==5",
    );
}

#[test]
fn repl_v12_help_lists_clear_parks_and_ios() {
    let help = repl(&[], ":help");
    for line in [
        "  :clear marks|m | history|h | all\n",
        "                       forget every mark, the :run history (:back with no STMT then\n",
        "                       has no :run to reverse) or both; the definitions, the store,\n",
        "                       :undo and :redo are not changed\n",
        "  :parks               list the park, parkz, wake and wakez sites of the session by\n",
        "                       procedure, in the order of :procs, each with its variable\n",
        "                       (optimized with :opt on); nothing is changed\n",
        "  :ios                 list the in_exch, in_end and out_commit sites of the session and\n",
        "                       their inverses, as :parks lists its sites; nothing is changed\n",
        "  :procs               list the procedures the session compiles to, as :mir names them,\n",
        "  :items | :list       list the session's imports and definitions\n",
        "  :status              print the counts of definitions, store variables and arrays,\n",
        "  :quit | :q           leave\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
