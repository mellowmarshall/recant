#![doc = "`recant repl` v11 (#1751): `:p TARGET` (`:print TARGET`) unformatted target inspection, the `:procs` list of compiled procedures and the `:check` session summary, through the real binary."]

use crate::repl_v2::{json, repl};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SETUP: &str = "struct Point { x: u32, y: u32 }; enum Mode { Off, On }; x: u32; n: i32; \
    w: u64; s: i64; flag: bool; mode: Mode; p: Point; t: (u32, u32); a: [u32; 3]; \
    pts: [Point; 2]; :set x 5; :set n -2; :set w 0x100000002; :set s -3; :set flag true; \
    :set mode Mode::On; :set p.x 7; :set t.0 4; :set a[1] 9; :set pts[0].x 6; ";
const SETUP_OUT: &str = "defined Point\ndefined Mode\ndefined x\ndefined n\ndefined w\n\
    defined s\ndefined flag\ndefined mode\ndefined p\ndefined t\ndefined a\ndefined pts\n\
    x = 5 (0x00000005)\nn = -2\nw = 4294967298\ns = -3\nflag = true\nmode = Mode::On (1)\n\
    p.x = 7 (0x00000007)\nt.0 = 4 (0x00000004)\na[1] = 9 (0x00000009)\n\
    pts[0].x = 6 (0x00000006)\n";
const PROCS: &str = "struct Point { x: u32, y: u32 }; \
    impl Point { fn shift(&mut self) { self.x += 1 } }; p: Point; a: [u32; 3]; x: u32; \
    fn helper() { x += 1 }; ";
const PROCS_OUT: &str = "defined Point\n\
    defined impl Point { fn shift(&mut self) { self.x += 1 } }\ndefined p\ndefined a\n\
    defined x\ndefined helper\n";
const EMPTY: &str = "check ok: 0 procedures, 0 vars, 0 memory words, zero-burn yes (0 burns)\n";

#[doc = "The output of `commands` after `setup`, whose own output must be `setup_out`."]
fn after(setup: &str, setup_out: &str, commands: &str) -> String {
    let out = repl(&[], &format!("{setup}{commands}"));
    out.strip_prefix(setup_out)
        .unwrap_or_else(|| panic!("the setup output is not at the start of {out}"))
        .to_owned()
}

fn session(commands: &str) -> String {
    after(SETUP, SETUP_OUT, commands)
}

#[test]
fn repl_v11_print_decodes_every_typed_shape() {
    assert_eq!(
        session(
            ":p x; :print n; :p w; :p s; :p flag; :p mode; :p p; :p p.x; :p t.0; :p t; \
             :p a[1]; :p a; :p pts[0].x; :p pts[0]"
        ),
        "x = 5\nn = -2\nw = 4294967298\ns = -3\nflag = true\nmode = { tag: 1 }\n\
         p = { x: 7, y: 0 }\np.x = 7\nt.0 = 4\nt = (4, 0)\na[1] = 9\na = [0, 9, 0]\n\
         pts[0].x = 6\npts[0] = { x: 6, y: 0 }\n"
    );
}

#[test]
fn repl_v11_print_and_p_agree_with_state_on_typed_paths() {
    let targets = [
        "x", "n", "w", "s", "flag", "mode", "p", "p.x", "t.0", "a[1]", "pts[0].x",
    ];
    let run = |verb: &str| {
        let commands: Vec<String> = targets.iter().map(|t| format!(":{verb} {t}")).collect();
        session(&commands.join("; "))
    };
    let state = run("state");
    assert_eq!(run("p"), state);
    assert_eq!(run("print"), state);
    assert_eq!(state.lines().count(), targets.len(), "{state}");
}

#[test]
fn repl_v11_print_lowered_variables_and_memory_words() {
    assert_eq!(
        session(
            ":p p__x; :print p__y; :p w__lo; :p w__hi; :p t__0; :p mode__tag; :p m[0]; \
             :p m[1]; :print m[0x1]; :p m[0X3]; :p m[6]"
        ),
        "p__x = 7 (0x00000007)\np__y = 0 (0x00000000)\nw__lo = 2 (0x00000002)\n\
         w__hi = 1 (0x00000001)\nt__0 = 4 (0x00000004)\nmode__tag = 1 (0x00000001)\n\
         m[0] = 0 (0x00000000)\nm[1] = 9 (0x00000009)\nm[1] = 9 (0x00000009)\n\
         m[3] = 6 (0x00000006)\nm[6] = 0 (0x00000000)\n"
    );
}

#[test]
fn repl_v11_print_matches_the_mem_line_of_the_same_word() {
    for at in 0..7 {
        assert_eq!(
            session(&format!(":p m[{at}]")),
            session(&format!(":mem {at} 1"))
        );
    }
}

#[test]
fn repl_v11_print_errors() {
    assert_eq!(
        session(
            ":p m[99]; :p m[7]; :p m[nope]; :p m[-1]; :p m[]; :p $t; :print $t; :p nope; \
             :p p.nope; :p a[3]; :p; :print; :p x y; :print x y; :p   ; :p x  "
        ),
        "error: m[99] is outside the data memory (7 words)\n\
         error: m[7] is outside the data memory (7 words)\n\
         error: `m[nope]` is not a memory address\nerror: `m[-1]` is not a memory address\n\
         error: `m[]` is not a memory address\n\
         error: `$t` is internal compiler scratch and cannot be inspected\n\
         error: `$t` is internal compiler scratch and cannot be inspected\n\
         error: `nope`: unknown variable `nope`\nerror: `p.nope`: unknown field `nope`\n\
         error: `a[3]`: index 3 is out of bounds for axis 0 of `a` (length 3)\n\
         error: :p requires a target\nerror: :print requires a target\n\
         error: :p takes one target\nerror: :print takes one target\n\
         error: :p requires a target\nx = 5\n"
    );
}

#[test]
fn repl_v11_print_on_an_empty_store() {
    assert_eq!(
        repl(
            &[],
            ":p x; :print p.x; :p m[0]; :p $t; :p; :print a b; const K: u32 = 3; :p K"
        ),
        "error: `x`: the store is empty\nerror: `p.x`: the store is empty\n\
         error: m[0] is outside the data memory (0 words)\n\
         error: `$t` is internal compiler scratch and cannot be inspected\n\
         error: :p requires a target\nerror: :print takes one target\ndefined K\n\
         error: `K`: the store is empty\n"
    );
}

#[test]
fn repl_v11_formatted_print_is_unchanged() {
    assert_eq!(
        session(
            ":p/x x; :print/x x; :state/x x; :p/d n; :print/u n; :p/x w; :p/b flag; \
             :p/x m[1]; :print/d p__x; :p/z x; :p/x; :print/x x y; :p/x p; :p/x $t"
        ),
        "x = 0x00000005\nx = 0x00000005\nx = 0x00000005\nn = -2\nn = 4294967294\n\
         w = 0x0000000100000002\nerror: format `/b` applies to integer targets, not `flag`\n\
         m[1] = 0x00000009\np__x = 7\n\
         error: unknown format in `:p/z`: use /x, /u, /d, or /b\n\
         error: :p/x requires a target\nerror: :print/x takes one target\n\
         error: format `/x` applies to integer targets, not `p`\n\
         error: `$t` is internal compiler scratch and cannot be inspected\n"
    );
}

#[test]
fn repl_v11_procs_leaves_the_stub_main_out() {
    assert_eq!(
        repl(
            &[],
            ":procs; x: u32; :procs; const fn f(n: u32) -> u32 { n + 1 }; :procs; \
             fn helper() { x += 1 }; :procs; fn main() { call helper() }; :procs; \
             :drop main; :procs; :drop helper; :procs"
        ),
        "no procedures\ndefined x\nno procedures\ndefined f\nno procedures\n\
         defined helper\nprocedures (1):\n  helper\ndefined main\n\
         procedures (2):\n  main\n  helper\ndropped main\nprocedures (1):\n  helper\n\
         dropped helper\nno procedures\n"
    );
}

#[test]
fn repl_v11_procs_lists_main_first_then_each_lowered_procedure() {
    let all = "procedures (3):\n  main\n  helper\n  Point::shift__p\n";
    assert_eq!(
        after(
            PROCS,
            PROCS_OUT,
            ":procs; fn main() { call helper(); call p.shift() }; :procs; :opt on; :procs; \
             :opt off; :mir; fn main() { call p.shift() }; :procs; :drop helper; :procs; \
             :undo; :procs; :procs extra; :procs  x y"
        ),
        format!(
            "procedures (1):\n  helper\ndefined main\n{all}opt is on\n{all}opt is off\n\
             vars p__x p__y x\n\nproc helper\nbegin(%0, %1, %2)\n  %3 := %2 += 1\n  \
             end(%0, %1, %3)\n\nproc Point::shift__p\nbegin(%0, %1, %2)\n  %3 := %0 += 1\n  \
             end(%3, %1, %2)\n\nproc main\nbegin(%0, %1, %2)\n  \
             (%3, %4, %5) := call helper(%0, %1, %2)\n  \
             (%6, %7, %8) := call Point::shift__p(%3, %4, %5)\n  end(%6, %7, %8)\n\
             defined main\n{all}dropped helper\nprocedures (2):\n  main\n  Point::shift__p\n\
             undone\n{all}error: :procs takes no argument\nerror: :procs takes no argument\n"
        )
    );
}

#[test]
fn repl_v11_check_counts_an_empty_and_a_clean_session() {
    assert_eq!(
        repl(
            &[],
            &format!(":check; {PROCS}:check; :check extra; :check  a b")
        ),
        format!(
            "{EMPTY}{PROCS_OUT}\
             check ok: 1 procedures, 3 vars, 3 memory words, zero-burn yes (0 burns)\n\
             error: :check takes no argument\nerror: :check takes no argument\n"
        )
    );
    assert_eq!(
        session(":check"),
        "check ok: 0 procedures, 12 vars, 7 memory words, zero-burn yes (0 burns)\n"
    );
    assert_eq!(
        after(
            PROCS,
            PROCS_OUT,
            "fn main() { call helper(); call p.shift() }; :check; :opt on; :check; :opt off; \
             :check"
        ),
        "defined main\n\
         check ok: 3 procedures, 3 vars, 3 memory words, zero-burn yes (0 burns)\nopt is on\n\
         check ok: 3 procedures, 3 vars, 3 memory words, zero-burn yes (0 burns)\n\
         opt is off\n\
         check ok: 3 procedures, 3 vars, 3 memory words, zero-burn yes (0 burns)\n"
    );
}

#[test]
fn repl_v11_check_counts_burns_as_zero_burn_does() {
    assert_eq!(
        repl(
            &[],
            "x: u32; fn h() { burn x }; :check; :zero-burn; \
             fn main() { burn x; call h() }; :check; :zero-burn; :drop main; :drop h; \
             :check; :zero-burn"
        ),
        "defined x\ndefined h\n\
         check ok: 1 procedures, 1 vars, 0 memory words, zero-burn no (1 burn)\n\
         zero-burn failed: 1 burn/unburn in `h`\ndefined main\n\
         check ok: 2 procedures, 1 vars, 0 memory words, zero-burn no (2 burns)\n\
         zero-burn failed: 2 burns/unburns in `main`, `h`\ndropped main\ndropped h\n\
         check ok: 0 procedures, 1 vars, 0 memory words, zero-burn yes (0 burns)\n\
         zero-burn ok\n"
    );
}

#[test]
fn repl_v11_inspection_changes_nothing() {
    let status = "items: 3, vars: 1, arrays: 1, runs: 1, undo: 4, redo: 1, marks: 1\n\
        limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";
    let store = "x = 5 (0x00000005)\na = [0, 0]\n";
    let probes = ":p x; :print a[1]; :p m[1]; :p x__q; :p nope; :p m[9]; :p; :print x y; \
        :p $t; :procs; :procs extra; :check; :check extra";
    let probed = "x = 5\na[1] = 0\nm[1] = 0 (0x00000000)\n\
        error: `x__q`: unknown variable `x__q`\nerror: `nope`: unknown variable `nope`\n\
        error: m[9] is outside the data memory (2 words)\nerror: :p requires a target\n\
        error: :print takes one target\n\
        error: `$t` is internal compiler scratch and cannot be inspected\n\
        procedures (1):\n  main\nerror: :procs takes no argument\n\
        check ok: 1 procedures, 1 vars, 2 memory words, zero-burn yes (0 burns)\n\
        error: :check takes no argument\n";
    assert_eq!(
        repl(
            &[],
            &format!(
                "x: u32; a: [u32; 2]; fn main() {{ x += 5 }}; :run; :set a[1] 9; :undo; \
                 :mark k; :status; :diff prev; :store; :marks; :history; {probes}; :status; \
                 :diff prev; :store; :marks; :history; :redo; :p a[1]; :undo; :undo; :p x; \
                 :undo; :procs; :check"
            )
        ),
        format!(
            "defined x\ndefined a\ndefined main\nx: 0 -> 5 (0x00000005)\n\
             a[1] = 9 (0x00000009)\nundone\nmarked k (3 items)\n{status}\
             x: 0 -> 5 (0x00000005)\n{store}k  (3 items, 1 runs)\n  1: fn main\n{probed}\
             {status}x: 0 -> 5 (0x00000005)\n{store}k  (3 items, 1 runs)\n  1: fn main\n\
             redone\na[1] = 9\nundone\nundone\nx = 0\nundone\nno procedures\n\
             check ok: 0 procedures, 1 vars, 2 memory words, zero-burn yes (0 burns)\n"
        )
    );
}

#[test]
fn repl_v11_json_print_fields() {
    json(
        &repl(
            &["--json"],
            &format!(
                ":p x; {SETUP}:p x; :print n; :p w; :p s; :p flag; :p mode; :p p; :p p.x; \
                 :p t.0; :p a[1]; :p pts[0].x; :p p__x; :p m[0]; :print m[0x1]; :p $t; \
                 :p m[99]; :p m[nope]; :p nope; :p; :print x y; :p/x x; :print/x x; :state x"
            ),
        ),
        "p=[j for j in r if j.get('kind')=='print']\n\
         assert p[0]=={'ok':False,'error':'`x`: the store is empty','kind':'print',\
         'input':':p x','store':{'vars':{},'arrays':{}}}, p[0]\n\
         t=p[1:12]\n\
         want=[('x','5'),('n','-2'),('w','4294967298'),('s','-3'),('flag','true'),\
         ('mode','{ tag: 1 }'),('p','{ x: 7, y: 0 }'),('p.x','7'),('t.0','4'),('a[1]','9'),\
         ('pts[0].x','6')]\n\
         got=[(j['target'],j['value']) for j in t]\n\
         assert got==want, got\n\
         assert all(j['ok'] is True and j['path']==j['target'] for j in t)\n\
         assert all(j['text']==j['target']+' = '+j['value']+'\\n' for j in t)\n\
         assert p[2]['input']==':print n'\n\
         w=p[12:15]\n\
         assert [(j['target'],j['value'],j['text']) for j in w]==[\
         ('p__x',7,'p__x = 7 (0x00000007)\\n'),('m[0]',0,'m[0] = 0 (0x00000000)\\n'),\
         ('m[1]',9,'m[1] = 9 (0x00000009)\\n')], w\n\
         assert all(j['ok'] is True and 'path' not in j and type(j['value']) is int for j in w)\n\
         e=[j.get('error') for j in p[15:21]]\n\
         assert e==['`$t` is internal compiler scratch and cannot be inspected',\
         'm[99] is outside the data memory (7 words)','`m[nope]` is not a memory address',\
         '`nope`: unknown variable `nope`',':p requires a target',':print takes one target'], e\n\
         assert all(j['ok'] is False and 'target' not in j and 'value' not in j for j in p[15:21])\n\
         f=p[21:]\n\
         assert [(j['target'],j['format'],j['text']) for j in f]==[\
         ('x','x','x = 0x00000005\\n')]*2, f\n\
         assert all('value' not in j and 'path' not in j for j in f)\n\
         s=[j for j in r if j.get('kind')=='state']\n\
         assert (s[0]['path'],s[0]['value'],s[0]['text'])==('x','5','x = 5\\n')\n\
         assert 'target' not in s[0]\n\
         assert all(j['store']==p[1]['store'] for j in p[1:])\n\
         assert len(p)==23 and len(s)==1",
    );
}

#[test]
fn repl_v11_json_procs_and_check_fields() {
    json(
        &repl(
            &["--json"],
            &format!(
                ":procs; :check; {PROCS}:procs; :check; \
                 fn main() {{ call helper(); call p.shift() }}; :procs; :check; :opt on; \
                 :procs; :check; :opt off; fn h() {{ burn x }}; :procs; :check; :drop helper; \
                 :procs extra; :check extra"
            ),
        ),
        "p=[j for j in r if j.get('kind')=='procs']\n\
         c=[j for j in r if j.get('kind')=='check']\n\
         assert (p[0]['count'],p[0]['procedures'],p[0]['text'])==(0,[],'no procedures\\n')\n\
         assert (p[1]['count'],p[1]['procedures'])==(1,['helper'])\n\
         assert p[1]['text']=='procedures (1):\\n  helper\\n'\n\
         full=['main','helper','Point::shift__p']\n\
         assert p[2]['procedures']==full and p[2]['count']==3\n\
         assert p[2]['text']=='procedures (3):\\n  main\\n  helper\\n  Point::shift__p\\n'\n\
         assert p[3]['procedures']==full\n\
         assert p[4]['procedures']==['main','helper','h','Point::shift__p']\n\
         assert p[4]['count']==4\n\
         assert all(j['ok'] is True and 'value' not in j for j in p[:5])\n\
         assert p[5]['ok'] is False and p[5]['error']==':procs takes no argument'\n\
         assert 'procedures' not in p[5] and 'count' not in p[5]\n\
         v=lambda j:[j['procedures'],j['vars'],j['memory_words'],j['burns'],j['zero_burn'],\
         j['opt']]\n\
         assert v(c[0])==[0,0,0,0,True,False], c[0]\n\
         assert c[0]['text']=='check ok: 0 procedures, 0 vars, 0 memory words, \
         zero-burn yes (0 burns)\\n'\n\
         assert v(c[1])==[1,3,3,0,True,False], c[1]\n\
         assert v(c[2])==[3,3,3,0,True,False], c[2]\n\
         assert v(c[3])==[3,3,3,0,True,True], c[3]\n\
         assert v(c[4])==[4,3,3,1,False,False], c[4]\n\
         assert c[4]['text']=='check ok: 4 procedures, 3 vars, 3 memory words, \
         zero-burn no (1 burn)\\n'\n\
         assert all(j['ok'] is True and type(j['zero_burn']) is bool for j in c[:5])\n\
         assert all(type(j[k]) is int for j in c[:5] \
         for k in ['procedures','vars','memory_words','burns'])\n\
         assert c[5]['ok'] is False and c[5]['error']==':check takes no argument'\n\
         assert 'burns' not in c[5] and 'zero_burn' not in c[5]\n\
         assert c[0]['store']=={'vars':{},'arrays':{}}\n\
         assert all(j['store']==c[1]['store'] for j in p[1:5]+c[1:5])\n\
         assert len(p)==6 and len(c)==6",
    );
}

#[test]
fn repl_v11_script_file() {
    let script = Temp::with(
        "script-repl-v11.txt",
        "x: u32\na: [u32; 2]\nfn main() { x += 1 }\n:set a[1] 3\n:p x\n:print m[0x1]\n\
         :procs\n:check\n:quit\n:procs\n",
    );
    let script = script.path().to_str().unwrap();
    let r = recant(&["repl", "--script", script]);
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (
            Exit::Ok,
            "defined x\ndefined a\ndefined main\na[1] = 3 (0x00000003)\nx = 0\n\
             m[1] = 3 (0x00000003)\nprocedures (1):\n  main\n\
             check ok: 1 procedures, 1 vars, 2 memory words, zero-burn yes (0 burns)\nbye\n",
            ""
        )
    );
    let r = recant(&["repl", "--json", "--script", script]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    json(
        &r.out,
        "k=[j['kind'] for j in r[1:]]\n\
         assert k==['define','define','define','set','print','print','procs','check','quit'], k\n\
         assert all(j['ok'] for j in r[1:])\n\
         assert r[5]['value']=='0' and r[6]['value']==3 and r[7]['procedures']==['main']\n\
         assert r[8]['procedures']==1 and r[8]['memory_words']==2",
    );
}

#[test]
fn repl_v11_help_lists_print_procs_and_check() {
    let help = repl(&[], ":help");
    for line in [
        "  :p TARGET            print one target: a typed path as :state PATH decodes it, or\n",
        "  | :print TARGET      p__x or m[addr] as decimal and hex; the store is not changed\n",
        "  :check               check the session and print its counts of procedures, store\n",
        "                       variables and data memory words and whether it is zero-burn\n",
        "                       (optimized with :opt on); nothing is changed\n",
        "  :procs               list the procedures the session compiles to, as :mir names them,\n",
        "                       fn main first when the session defines it; nothing is changed\n",
        "  :p/FMT TARGET        print one integer target at its declared width as hex (/x),\n",
        "  :mem[/FMT] [ADDR [LEN]]\n",
        "  :zero-burn           check that the session (optimized with :opt on) has no burn\n",
        "  :items | :list       list the session's imports and definitions\n",
        "  :quit | :q           leave\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
