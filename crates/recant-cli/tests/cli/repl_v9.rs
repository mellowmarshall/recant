#![doc = "`recant repl` v9 (#1687): the two-endpoint `:diff [FROM [TO]]` over `prev`, `zero`, `now` and `@NAME`, and the `:status` session summary, through the real binary."]

use crate::repl_v2::{json, repl};

const TARGETS: &str = "error: :diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not";
const LIMITS: &str = "limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";

fn status(items: u32, counts: [u32; 6]) -> String {
    let [vars, arrays, runs, undo, redo, marks] = counts;
    format!(
        "items: {items}, vars: {vars}, arrays: {arrays}, runs: {runs}, undo: {undo}, \
         redo: {redo}, marks: {marks}\n"
    )
}

#[test]
fn repl_v9_diff_one_keyword_and_keyword_pairs() {
    assert_eq!(
        repl(
            &[],
            ":diff prev; :diff now; x: u32; :diff prev; :diff now; :set x 5; :diff prev; \
             :diff; :diff prev now; :diff now prev; :diff prev prev; :diff zero prev; \
             :diff prev zero; :diff zero zero; :diff now now; :diff zero now; :diff zero; \
             :diff now zero"
        ),
        "no previous state to diff\nno changes\ndefined x\nno changes\nno changes\n\
         x = 5 (0x00000005)\nx: 0 -> 5 (0x00000005)\nx: 0 -> 5 (0x00000005)\n\
         x: 0 -> 5 (0x00000005)\nx: 5 -> 0 (0x00000000)\nno changes\nno changes\n\
         no changes\nno changes\nno changes\nx: 0 -> 5 (0x00000005)\n\
         x: 0 -> 5 (0x00000005)\nx: 5 -> 0 (0x00000000)\n"
    );
}

#[test]
fn repl_v9_diff_zero_follows_the_other_endpoint() {
    assert_eq!(
        repl(
            &[],
            "x: u32; :set x 5; :set x 7; :diff zero prev; :diff prev zero; :diff zero now; \
             :diff now zero; :diff prev prev; :diff zero zero"
        ),
        "defined x\nx = 5 (0x00000005)\nx = 7 (0x00000007)\nx: 0 -> 5 (0x00000005)\n\
         x: 5 -> 0 (0x00000000)\nx: 0 -> 7 (0x00000007)\nx: 7 -> 0 (0x00000000)\n\
         no changes\nno changes\n"
    );
}

#[test]
fn repl_v9_diff_between_marks_and_keywords() {
    let forward = "x: 5 -> 7 (0x00000007)\nm[1]: 0 -> 9 (0x00000009)\n";
    let reverse = "x: 7 -> 5 (0x00000005)\nm[1]: 9 -> 0 (0x00000000)\n";
    assert_eq!(
        repl(
            &[],
            "x: u32; a: [u32; 2]; :set x 5; :mark a; :set x 7; :set a[1] 9; :mark b; \
             :set x 1; :diff @a @b; :diff @b @a; :diff zero @a; :diff @a zero; \
             :diff zero @b; :diff @b zero; :diff prev @a; :diff @a prev; :diff @a now; \
             :diff now @a; :diff @a @a; :diff @a; :store"
        ),
        format!(
            "defined x\ndefined a\nx = 5 (0x00000005)\nmarked a (2 items)\n\
             x = 7 (0x00000007)\na[1] = 9 (0x00000009)\nmarked b (2 items)\n\
             x = 1 (0x00000001)\n{forward}{reverse}x: 0 -> 5 (0x00000005)\n\
             x: 5 -> 0 (0x00000000)\nx: 0 -> 7 (0x00000007)\nm[1]: 0 -> 9 (0x00000009)\n\
             x: 7 -> 0 (0x00000000)\nm[1]: 9 -> 0 (0x00000000)\n{reverse}{forward}\
             x: 5 -> 1 (0x00000001)\nm[1]: 0 -> 9 (0x00000009)\n\
             x: 1 -> 5 (0x00000005)\nm[1]: 9 -> 0 (0x00000000)\nno changes\n\
             x: 5 -> 1 (0x00000001)\nm[1]: 0 -> 9 (0x00000009)\n\
             x = 1 (0x00000001)\na = [0, 9]\n  a[1] = 9 (0x00000009)\n"
        )
    );
}

#[test]
fn repl_v9_diff_marks_with_different_definitions() {
    assert_eq!(
        repl(
            &[],
            "x: u32; a: [u32; 2]; :set x 5; :set a[0] 3; :mark a; :drop x; y: u32; \
             :set y 2; :set a[0] 4; :set a[1] 8; :mark b; :diff @a @b; :diff @b @a; \
             :diff zero @b; :diff @b zero"
        ),
        "defined x\ndefined a\nx = 5 (0x00000005)\na[0] = 3 (0x00000003)\n\
         marked a (2 items)\ndropped x\ndefined y\ny = 2 (0x00000002)\n\
         a[0] = 4 (0x00000004)\na[1] = 8 (0x00000008)\nmarked b (2 items)\n\
         y: 0 -> 2 (0x00000002)\nx: 5 -> 0 (0x00000000)\nm[0]: 3 -> 4 (0x00000004)\n\
         m[1]: 0 -> 8 (0x00000008)\n\
         x: 0 -> 5 (0x00000005)\ny: 2 -> 0 (0x00000000)\nm[0]: 4 -> 3 (0x00000003)\n\
         m[1]: 8 -> 0 (0x00000000)\n\
         y: 0 -> 2 (0x00000002)\nm[0]: 0 -> 4 (0x00000004)\nm[1]: 0 -> 8 (0x00000008)\n\
         y: 2 -> 0 (0x00000000)\nm[0]: 4 -> 0 (0x00000000)\nm[1]: 8 -> 0 (0x00000000)\n"
    );
}

#[test]
fn repl_v9_marks_named_as_the_keywords_do_not_collide() {
    assert_eq!(
        repl(
            &[],
            "x: u32; :mark zero; :set x 1; :mark prev; :set x 2; :mark now; :set x 3; \
             :diff @zero @prev; :diff @prev @now; :diff @now now; :diff prev @prev; \
             :diff zero @zero; :diff zero @now; :diff @zero zero; :diff @now; :diff @prev; \
             :diff now @zero; :diff prev; :diff now; :diff zero"
        ),
        "defined x\nmarked zero (1 items)\nx = 1 (0x00000001)\nmarked prev (1 items)\n\
         x = 2 (0x00000002)\nmarked now (1 items)\nx = 3 (0x00000003)\n\
         x: 0 -> 1 (0x00000001)\nx: 1 -> 2 (0x00000002)\nx: 2 -> 3 (0x00000003)\n\
         x: 2 -> 1 (0x00000001)\nno changes\nx: 0 -> 2 (0x00000002)\nno changes\n\
         x: 2 -> 3 (0x00000003)\nx: 1 -> 3 (0x00000003)\nx: 3 -> 0 (0x00000000)\n\
         x: 2 -> 3 (0x00000003)\nno changes\nx: 0 -> 3 (0x00000003)\n"
    );
}

#[test]
fn repl_v9_diff_error_precedence() {
    assert_eq!(
        repl(
            &[],
            ":diff prev bogus; :diff bogus prev; :diff prev @nope; :diff @nope prev; \
             :diff @ @a; :diff @a @; :mark a; :diff @ @a; :diff @a @; :diff prev @a; \
             :diff @a prev; :diff a b c; :diff @a @a @a; :diff foo; :diff @nope @; \
             :diff @ bogus; :diff PREV now; :diff prev; :undo; :redo"
        ),
        format!(
            "{TARGETS} `prev bogus`\n{TARGETS} `bogus prev`\nerror: no mark `nope`\n\
             error: no mark `nope`\nerror: empty mark name after '@'\nerror: no mark `a`\n\
             marked a (0 items)\nerror: empty mark name after '@'\n\
             error: empty mark name after '@'\nerror: no previous state to diff\n\
             error: no previous state to diff\n{TARGETS} `a b c`\n{TARGETS} `@a @a @a`\n\
             {TARGETS} `foo`\nerror: no mark `nope`\n{TARGETS} `@ bogus`\n\
             {TARGETS} `PREV now`\nno previous state to diff\nerror: nothing to undo\n\
             error: nothing to redo\n"
        )
    );
}

#[test]
fn repl_v9_diff_and_status_keep_redo_and_the_live_state() {
    assert_eq!(
        repl(
            &[],
            "x: u32; :set x 5; :mark a; :set x 7; :mark b; :undo; :diff @a @b; :diff @b @a; \
             :diff prev now; :diff zero @b; :diff @b zero; :diff now prev; :diff prev @nope; \
             :status; :status extra; :store; :redo; :store; :redo; :undo; :undo; :store"
        ),
        format!(
            "defined x\nx = 5 (0x00000005)\nmarked a (1 items)\nx = 7 (0x00000007)\n\
             marked b (1 items)\nundone\nx: 5 -> 7 (0x00000007)\nx: 7 -> 5 (0x00000005)\n\
             x: 0 -> 5 (0x00000005)\nx: 0 -> 7 (0x00000007)\nx: 7 -> 0 (0x00000000)\n\
             x: 5 -> 0 (0x00000000)\nerror: no mark `nope`\n{}{LIMITS}\
             error: :status takes no argument\nx = 5 (0x00000005)\nredone\n\
             x = 7 (0x00000007)\nerror: nothing to redo\nundone\nundone\n\
             x = 0 (0x00000000)\n",
            status(1, [1, 0, 0, 2, 1, 2])
        )
    );
}

#[test]
fn repl_v9_status_follows_the_session() {
    assert_eq!(
        repl(
            &[],
            ":status; x: u32; a: [u32; 2]; g: [[u32; 2]; 2]; :status; :set x 5; \
             fn main() { x += 1 }; :run; :run; :status; :mark m; :mark n; :undo; :undo; \
             :status; :redo; :status; :limits fuel 7; :limits budget 0; :limits steps 9; \
             :opt on; :engine emu; :status; :limits reset; :status; :back; :status; \
             :reset; :status; :redo"
        ),
        format!(
            "{}{LIMITS}defined x\ndefined a\ndefined g\n{}{LIMITS}x = 5 (0x00000005)\n\
             defined main\nx: 5 -> 6 (0x00000006)\nx: 6 -> 7 (0x00000007)\n{}{LIMITS}\
             marked m (4 items)\nmarked n (4 items)\nundone\nundone\n{}{LIMITS}redone\n\
             {}{LIMITS}fuel = 7\nbudget = 0\nsteps = 9\nopt is on\nengine: emu\n{}\
             limits: engine=emu opt=on fuel=7 budget=0 steps=9\n\
             fuel = 4\nbudget = 0\nsteps = 1000000\nengine = mir\nopt = off\n{}{LIMITS}\
             x: 6 -> 5 (0x00000005)\n{}{LIMITS}reset\n{}{LIMITS}error: nothing to redo\n",
            status(0, [0; 6]),
            status(3, [1, 2, 0, 3, 0, 0]),
            status(4, [1, 2, 2, 7, 0, 0]),
            status(4, [1, 2, 0, 5, 2, 2]),
            status(4, [1, 2, 1, 6, 1, 2]),
            status(4, [1, 2, 1, 6, 1, 2]),
            status(4, [1, 2, 1, 6, 1, 2]),
            status(4, [1, 2, 0, 7, 0, 2]),
            status(0, [0, 0, 0, 8, 0, 2]),
        )
    );
}

#[test]
fn repl_v9_status_reports_the_command_line_limits() {
    assert_eq!(
        repl(
            &[
                "--opt", "--engine", "emu", "--fuel", "3", "--budget", "4", "--steps", "5"
            ],
            ":status"
        ),
        format!(
            "{}limits: engine=emu opt=on fuel=3 budget=4 steps=5\n",
            status(0, [0; 6])
        )
    );
}

#[test]
fn repl_v9_json_fields() {
    json(
        &repl(
            &["--json"],
            ":diff prev; :diff prev now; x: u32; a: [u32; 2]; :set x 5; :mark a; :set x 7; \
             :set a[1] 9; :mark b; :undo; :diff @a @b; :diff @b @a; :diff zero @a; \
             :diff @a zero; :diff now; :diff zero zero; :diff prev @nope; :diff @ now; \
             :diff a b; :diff a b c; :status; :status extra; :redo; :status; :diff prev; \
             :limits fuel 7; :opt on; :engine emu; :status",
        ),
        "d=[j for j in r if j.get('kind')=='diff']\n\
         c=lambda t,b,a:{'target':t,'before':b,'after':a}\n\
         assert d[0]['ok'] is True and d[0]['changes']==[]\n\
         assert d[0]['text']=='no previous state to diff\\n'\n\
         assert d[1]['ok'] is False and d[1]['error']=='no previous state to diff'\n\
         assert 'changes' not in d[1]\n\
         assert d[2]['changes']==[c('x',5,7),c('m[1]',0,9)]\n\
         assert d[2]['text']=='x: 5 -> 7 (0x00000007)\\nm[1]: 0 -> 9 (0x00000009)\\n'\n\
         assert d[3]['changes']==[c('x',7,5),c('m[1]',9,0)]\n\
         assert d[4]['changes']==[c('x',0,5)] and d[5]['changes']==[c('x',5,0)]\n\
         assert all(j['store']=={'vars':{'x':7},'arrays':{'a':[0,0]}} for j in d[2:6])\n\
         assert d[6]['changes']==[] and d[6]['text']=='no changes\\n'\n\
         assert d[7]['changes']==[] and d[7]['text']=='no changes\\n'\n\
         assert d[8]['error']=='no mark `nope`'\n\
         assert d[9]['error']==\"empty mark name after '@'\"\n\
         e=':diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `'\n\
         assert d[10]['error']==e+'a b`' and d[11]['error']==e+'a b c`'\n\
         assert d[12]['changes']==[c('m[1]',0,9)]\n\
         s=[j for j in r if j.get('kind')=='status']\n\
         k=['items','vars','arrays','runs','undo','redo','marks','engine','opt','fuel','budget','steps']\n\
         v=lambda j:[j[n] for n in k]\n\
         assert v(s[0])==[2,1,1,0,4,1,2,'mir',False,4,0,1000000]\n\
         assert s[0]['text']=='items: 2, vars: 1, arrays: 1, runs: 0, undo: 4, redo: 1, marks: 2\\n\
         limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\\n'\n\
         assert s[1]['ok'] is False and s[1]['error']==':status takes no argument'\n\
         assert 'items' not in s[1]\n\
         assert v(s[2])==[2,1,1,0,5,0,2,'mir',False,4,0,1000000]\n\
         assert v(s[3])==[2,1,1,0,5,0,2,'emu',True,7,0,1000000]\n\
         assert s[3]['text'].endswith('limits: engine=emu opt=on fuel=7 budget=0 steps=1000000\\n')\n\
         assert [j['ok'] for j in r if j.get('kind')=='redo']==[True]",
    );
}

#[test]
fn repl_v9_help_lists_the_two_endpoint_diff_and_status() {
    let help = repl(&[], ":help");
    for line in [
        "  :diff [FROM [TO]]    print the store words that differ from FROM to TO, each prev (the\n",
        "                       state :undo returns to), zero (the all-zero store of the other\n",
        "                       one), now or @NAME (the state a mark holds); FROM is prev and\n",
        "                       TO is now by default; nothing is changed\n",
        "  :status              print the counts of definitions, store variables and arrays,\n",
        "                       :run history, :undo and :redo states and marks, and the\n",
        "                       limits; nothing is changed\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
