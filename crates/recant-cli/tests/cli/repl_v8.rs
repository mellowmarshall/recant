#![doc = "`recant repl` v8 (#1673): named session bookmarks (`:mark`, `:marks`, `:unmark`, `:restore @NAME`, `:diff @NAME`), through the real binary."]

use crate::repl_v2::{json, repl};

const INVALID: &str = "start with a letter or _, then use letters, digits, _, or -";

#[test]
fn repl_v8_mark_lists_replaces_and_unmarks() {
    assert_eq!(
        repl(
            &[],
            ":marks; x: u32; :set x 5; :mark a; :mark _b-1; fn main() { x += 1 }; :run; :run; \
             :mark zero; :marks; :mark a; :marks; :unmark a; :marks; :unmark _b-1; \
             :unmark zero; :marks"
        ),
        "no marks\ndefined x\nx = 5 (0x00000005)\nmarked a (1 items)\nmarked _b-1 (1 items)\n\
         defined main\nx: 5 -> 6 (0x00000006)\nx: 6 -> 7 (0x00000007)\nmarked zero (2 items)\n\
         _b-1  (1 items, 0 runs)\na  (1 items, 0 runs)\nzero  (2 items, 2 runs)\n\
         marked a (2 items)\n\
         _b-1  (1 items, 0 runs)\na  (2 items, 2 runs)\nzero  (2 items, 2 runs)\n\
         unmarked a\n_b-1  (1 items, 0 runs)\nzero  (2 items, 2 runs)\n\
         unmarked _b-1\nunmarked zero\nno marks\n"
    );
}

#[test]
fn repl_v8_rejects_bad_arguments_and_names() {
    assert_eq!(
        repl(
            &[],
            ":mark; :mark a b; :mark 1x; :mark a!; :mark -a; :mark @a; :marks x; :unmark; \
             :unmark a b; :unmark nope; :restore; :restore a; :restore @; :restore @nope; \
             :restore @a b; :diff @; :diff @nope; :diff @a b; :diff a; :marks; :undo; :redo"
        ),
        format!(
            "error: :mark needs a name\nerror: :mark takes one name\n\
             error: invalid mark name `1x`: {INVALID}\nerror: invalid mark name `a!`: {INVALID}\n\
             error: invalid mark name `-a`: {INVALID}\nerror: invalid mark name `@a`: {INVALID}\n\
             error: :marks takes no argument\nerror: :unmark needs a name\n\
             error: :unmark takes one name\nerror: no mark `nope`\n\
             error: :restore needs a mark: :restore @NAME\n\
             error: :restore expects `@NAME`, not `a`\nerror: empty mark name after '@'\n\
             error: no mark `nope`\nerror: :restore takes one mark: :restore @NAME\n\
             error: empty mark name after '@'\nerror: no mark `nope`\n\
             error: :diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `@a b`\n\
             error: :diff takes 0 to 2 targets (`prev`, `zero`, `now`, or `@NAME`), not `a`\n\
             no marks\nerror: nothing to undo\nerror: nothing to redo\n"
        )
    );
}

#[test]
fn repl_v8_restore_brings_back_definitions_store_and_runs() {
    assert_eq!(
        repl(
            &[],
            "x: u32; :set x 5; :mark base; fn main() { x += 1 }; :run; :run; :mark ran; \
             :restore @base; :store; :items; :back; :undo; :store; :redo; :store; \
             :restore @ran; :back; :back; :back; :store; :restore @ran; :store; :marks"
        ),
        "defined x\nx = 5 (0x00000005)\nmarked base (1 items)\ndefined main\n\
         x: 5 -> 6 (0x00000006)\nx: 6 -> 7 (0x00000007)\nmarked ran (2 items)\n\
         restored @base (1 items)\nx = 5 (0x00000005)\ndeclarations:\n  x: u32\n\
         error: no :run to reverse\nundone\nx = 7 (0x00000007)\nredone\nx = 5 (0x00000005)\n\
         restored @ran (2 items)\nx: 7 -> 6 (0x00000006)\nx: 6 -> 5 (0x00000005)\n\
         error: no :run to reverse\nx = 5 (0x00000005)\n\
         restored @ran (2 items)\nx = 7 (0x00000007)\n\
         base  (1 items, 0 runs)\nran  (2 items, 2 runs)\n"
    );
}

#[test]
fn repl_v8_marks_keep_redo_and_a_failed_restore_changes_nothing() {
    assert_eq!(
        repl(
            &[],
            "x: u32; :set x 5; :undo; :mark m; :marks; :unmark m; :mark m; :diff @m; \
             :restore @nope; :restore m; :redo; :store; :diff @m; :restore @m; :redo; \
             :restore @m; :undo; :undo; :store; :redo; :redo; :store"
        ),
        "defined x\nx = 5 (0x00000005)\nundone\nmarked m (1 items)\nm  (1 items, 0 runs)\n\
         unmarked m\nmarked m (1 items)\nno changes\nerror: no mark `nope`\n\
         error: :restore expects `@NAME`, not `m`\nredone\nx = 5 (0x00000005)\n\
         x: 0 -> 5 (0x00000005)\nrestored @m (1 items)\nerror: nothing to redo\n\
         restored @m (1 items)\nundone\nundone\nx = 5 (0x00000005)\nredone\nredone\n\
         x = 0 (0x00000000)\n"
    );
}

#[test]
fn repl_v8_diff_against_a_mark_and_a_mark_named_zero() {
    assert_eq!(
        repl(
            &[],
            "x: u32; a: [u32; 2]; :set x 5; :mark zero; :set x 7; :set a[1] 9; :diff @zero; \
             :diff zero; :diff; :drop x; :diff @zero; y: u32; :set y 2; :diff @zero; \
             :undo; :redo; :restore @zero; :diff @zero; :diff zero; :store"
        ),
        "defined x\ndefined a\nx = 5 (0x00000005)\nmarked zero (2 items)\nx = 7 (0x00000007)\n\
         a[1] = 9 (0x00000009)\nx: 5 -> 7 (0x00000007)\nm[1]: 0 -> 9 (0x00000009)\n\
         x: 0 -> 7 (0x00000007)\nm[1]: 0 -> 9 (0x00000009)\nm[1]: 0 -> 9 (0x00000009)\n\
         dropped x\nx: 5 -> 0 (0x00000000)\nm[1]: 0 -> 9 (0x00000009)\n\
         defined y\ny = 2 (0x00000002)\ny: 0 -> 2 (0x00000002)\nx: 5 -> 0 (0x00000000)\n\
         m[1]: 0 -> 9 (0x00000009)\nundone\nredone\nrestored @zero (2 items)\nno changes\n\
         x: 0 -> 5 (0x00000005)\nx = 5 (0x00000005)\na = [0, 0]\n"
    );
}

#[test]
fn repl_v8_reset_keeps_the_marks() {
    assert_eq!(
        repl(
            &[],
            "x: u32; :set x 5; :mark keep; :reset; :store; :marks; :diff @keep; \
             :restore @keep; :store; :undo; :store; :undo; :store"
        ),
        "defined x\nx = 5 (0x00000005)\nmarked keep (1 items)\nreset\nthe store is empty\n\
         keep  (1 items, 0 runs)\nx: 5 -> 0 (0x00000000)\nrestored @keep (1 items)\n\
         x = 5 (0x00000005)\nundone\nthe store is empty\nundone\nx = 5 (0x00000005)\n"
    );
}

#[test]
fn repl_v8_json_fields() {
    json(
        &repl(
            &["--json"],
            "x: u32; :mark a; :mark a; :mark b; :marks; :set x 3; :diff @a; :restore @a; \
             :restore @q; :restore a; :unmark a; :unmark a; :unmark b; :marks; :mark 9; \
             :diff @a",
        ),
        "k=lambda n:[j for j in r if j.get('kind')==n]\n\
         m=k('mark')\n\
         assert [j.get('replaced') for j in m]==[False,True,False,None]\n\
         assert m[0]['mark']=='a' and m[0]['items']==1 and m[0]['text']=='marked a (1 items)\\n'\n\
         assert m[3]['ok'] is False and m[3]['error'].startswith('invalid mark name `9`: start')\n\
         l=k('marks')\n\
         assert l[0]['marks']==[{'name':'a','items':1,'runs':0},{'name':'b','items':1,'runs':0}]\n\
         assert l[0]['text']=='a  (1 items, 0 runs)\\nb  (1 items, 0 runs)\\n'\n\
         assert l[1]['marks']==[] and l[1]['text']=='no marks\\n'\n\
         d=k('diff')\n\
         assert d[0]['changes']==[{'target':'x','before':0,'after':3}]\n\
         assert d[0]['store']=={'vars':{'x':3},'arrays':{}}\n\
         assert d[1]['ok'] is False and d[1]['error']=='no mark `a`'\n\
         s=k('restore')\n\
         assert s[0]['ok'] is True and s[0]['mark']=='a' and s[0]['items']==1\n\
         assert s[0]['text']=='restored @a (1 items)\\n' and s[0]['store']['vars']=={'x':0}\n\
         assert s[1]['error']=='no mark `q`' and 'mark' not in s[1]\n\
         assert s[2]['error']==':restore expects `@NAME`, not `a`'\n\
         u=k('unmark')\n\
         assert u[0]['ok'] is True and u[0]['mark']=='a' and u[0]['text']=='unmarked a\\n'\n\
         assert u[1]['ok'] is False and u[1]['error']=='no mark `a`' and u[2]['mark']=='b'",
    );
}

#[test]
fn repl_v8_help_lists_the_mark_commands() {
    let help = repl(&[], ":help");
    for line in [
        "  :diff [FROM [TO]]    print the store words that differ from FROM to TO, each prev (the\n",
        "                       one), now or @NAME (the state a mark holds); FROM is prev and\n",
        "  :mark NAME           save the session, the store and the :run history as NAME,\n",
        "  :marks               list the marks by name\n",
        "  :unmark NAME         forget one mark\n",
        "  :restore @NAME       return to the state a mark holds; the mark stays, and :undo\n",
        "                       or :reset, or the last :restore\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
