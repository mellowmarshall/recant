#![doc = "`recant repl` v10 (#1713): the `:mem[/x|u|d|b] [ADDR [LEN]]` data memory window and the `:history` (`:runs`) list of the `:run` history, through the real binary."]

use crate::repl_v2::{json, repl};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SETUP: &str = "a: [u32; 3]; grid: [[u32; 3]; 2]; big: [u32; 20]; :set a[1] 0xffffffff; \
    :set grid[1][2] 5; :set m[0] 7; :set big[19] 3; ";
const SETUP_OUT: &str = "defined a\ndefined grid\ndefined big\na[1] = 4294967295 (0xffffffff)\n\
    grid[1][2] = 5 (0x00000005)\na[0] = 7 (0x00000007)\nbig[19] = 3 (0x00000003)\n";
const RANGE: &str = "error: memory address out of range\n";
const BOUNDS: &str = "error: memory range out of bounds\n";
const NONE: &str = "no memory words\n";
const MAX: &str = "18446744073709551615";

#[doc = "The output of `commands` on the 29 word memory `SETUP` builds."]
fn session(commands: &str) -> String {
    let out = repl(&[], &format!("{SETUP}{commands}"));
    out.strip_prefix(SETUP_OUT)
        .unwrap_or_else(|| panic!("the setup output is not at the start of {out}"))
        .to_owned()
}

fn words(at: usize, ws: &[u32]) -> String {
    (at..)
        .zip(ws)
        .map(|(i, w)| format!("m[{i}] = {w} (0x{w:08x})\n"))
        .collect()
}

fn memory() -> Vec<u32> {
    let mut mem = vec![0u32; 29];
    (mem[0], mem[1], mem[8], mem[28]) = (7, u32::MAX, 5, 3);
    mem
}

#[test]
fn repl_v10_mem_default_window_is_at_most_16_words() {
    let mem = memory();
    assert_eq!(
        session(":mem; :mem 9; :mem 20; :mem 28; :mem 0x14"),
        [
            words(0, &mem[..16]),
            words(9, &mem[9..25]),
            words(20, &mem[20..]),
            words(28, &mem[28..]),
            words(20, &mem[20..]),
        ]
        .concat()
    );
}

#[test]
fn repl_v10_mem_explicit_address_and_length() {
    let mem = memory();
    assert_eq!(
        session(":mem 0 29; :mem 2 3; :mem 0x8 0x2; :mem 0X1c 1; :mem 7 2; :mem 0 1"),
        [
            words(0, &mem),
            words(2, &mem[2..5]),
            words(8, &mem[8..10]),
            words(28, &mem[28..]),
            words(7, &mem[7..9]),
            words(0, &mem[..1]),
        ]
        .concat()
    );
}

#[test]
fn repl_v10_mem_formats() {
    assert_eq!(
        session(
            ":mem/x 0 2; :mem/u 0 2; :mem/d 0 2; :mem/b 0 2; :mem/d 28; :mem/x 0x1c; \
             :mem/u 8 1; :mem/d 1 1"
        ),
        "m[0] = 0x00000007\nm[1] = 0xffffffff\nm[0] = 7\nm[1] = 4294967295\n\
         m[0] = 7\nm[1] = -1\nm[0] = 0b00000000000000000000000000000111\n\
         m[1] = 0b11111111111111111111111111111111\nm[28] = 3\nm[28] = 0x00000003\n\
         m[8] = 5\nm[1] = -1\n"
    );
    let window = session(":mem/x");
    assert_eq!(window.lines().count(), 16, "{window}");
    assert!(
        window.starts_with("m[0] = 0x00000007\nm[1] = 0xffffffff\nm[2] = 0x00000000\n"),
        "{window}"
    );
    assert!(window.ends_with("m[15] = 0x00000000\n"), "{window}");
}

#[test]
fn repl_v10_mem_negative_words_from_set() {
    assert_eq!(
        repl(
            &[],
            "a: [i32; 2]; :set a[0] -1; :set m[1] 0xffffffff; :mem; :mem/d; :mem/u; :mem/x"
        ),
        "defined a\na[0] = -1\na[1] = 4294967295 (0xffffffff)\n\
         m[0] = 4294967295 (0xffffffff)\nm[1] = 4294967295 (0xffffffff)\n\
         m[0] = -1\nm[1] = -1\nm[0] = 4294967295\nm[1] = 4294967295\n\
         m[0] = 0xffffffff\nm[1] = 0xffffffff\n"
    );
}

#[test]
fn repl_v10_mem_length_zero_and_empty_memory() {
    assert_eq!(
        session(":mem 0 0; :mem 28 0; :mem/x 5 0; :mem 29 0"),
        format!("{NONE}{NONE}{NONE}{RANGE}")
    );
    assert_eq!(
        repl(
            &[],
            ":mem; :mem 0; :mem 0 0; :mem/b; :mem/x 0 0; :mem 1; :mem 1 0; :mem 0 1; \
             x: u32; :set x 5; :mem; :mem 0 1"
        ),
        format!(
            "{NONE}{NONE}{NONE}{NONE}{NONE}{RANGE}{RANGE}{BOUNDS}defined x\n\
             x = 5 (0x00000005)\n{NONE}{BOUNDS}"
        )
    );
}

#[test]
fn repl_v10_mem_bounds_errors() {
    assert_eq!(
        session(&format!(
            ":mem 29; :mem 30 1; :mem {MAX}; :mem {MAX} 1; :mem/x 29; :mem 0 30; :mem 28 2; \
             :mem 1 {MAX}; :mem/x 28 0xffffffffffffffff; :mem 0 {MAX}; :mem/d 9 21"
        )),
        format!(
            "{RANGE}{RANGE}{RANGE}{RANGE}{RANGE}{BOUNDS}{BOUNDS}{BOUNDS}{BOUNDS}{BOUNDS}{BOUNDS}"
        )
    );
}

#[test]
fn repl_v10_mem_rejects_bad_formats_and_arguments() {
    let format =
        |verb: &str| format!("error: unknown format in `:{verb}`: use /x, /u, /d, or /b\n");
    let number = |what: &str, text: &str| {
        format!("error: memory {what} `{text}` is not a decimal or 0x hex number\n")
    };
    assert_eq!(
        session(
            ":mem/; :mem/z; :mem/X; :mem/xx; :mem/z 99 99 99; :mem 0 1 2; :mem/x 0 1 2; \
             :mem x; :mem -1; :mem 0 -1; :mem 0 y; :mem 18446744073709551616; :mem 0x; \
             :memx; :mem/x 99"
        ),
        [
            format("mem/"),
            format("mem/z"),
            format("mem/X"),
            format("mem/xx"),
            format("mem/z"),
            "error: :mem takes [ADDR [LEN]]\n".into(),
            "error: :mem/x takes [ADDR [LEN]]\n".into(),
            number("address", "x"),
            number("address", "-1"),
            number("length", "-1"),
            number("length", "y"),
            number("address", "18446744073709551616"),
            number("address", "0x"),
            "error: unknown command `:memx`; :help lists the commands\n".into(),
            RANGE.into(),
        ]
        .concat()
    );
}

#[test]
fn repl_v10_history_follows_run_back_undo_redo_marks_and_reset() {
    let both = "  1: fn main\n  2: x += 5\n";
    assert_eq!(
        repl(
            &[],
            ":history; :runs; x: u32; fn main() { x += 1; }; :history; :run; :history; \
             :run x += 5; :history; :runs; :back; :history; :undo; :history; :redo; :history; \
             :mark k; :run x += 2; :history; :restore @k; :history; :reset; :history; :undo; \
             :runs"
        ),
        format!(
            "no run history\nno run history\ndefined x\ndefined main\nno run history\n\
             x: 0 -> 1 (0x00000001)\n  1: fn main\nx: 1 -> 6 (0x00000006)\n{both}{both}\
             x: 6 -> 1 (0x00000001)\n  1: fn main\nundone\n{both}redone\n  1: fn main\n\
             marked k (2 items)\nx: 1 -> 3 (0x00000003)\n  1: fn main\n  2: x += 2\n\
             restored @k (2 items)\n  1: fn main\nreset\nno run history\nundone\n  1: fn main\n"
        )
    );
}

#[test]
fn repl_v10_history_keeps_only_forward_runs() {
    assert_eq!(
        repl(
            &[],
            "x: u32; :run x += 3; :back x += 1; :run x += 3; :rt x += 9; :trace x += 1; \
             :history; :back; :back; :history; :back"
        ),
        "defined x\nx: 0 -> 3 (0x00000003)\nx: 3 -> 2 (0x00000002)\nx: 2 -> 5 (0x00000005)\n\
         roundtrip PASS (mir, forward 2 steps, backward 2 steps, burns 0)\n\
         x: 5 -> 14 (0x0000000e)\ntrace (mir, forward)\n\
         1 main fwd depth=0 update Add x: 5 -> 6\n2 main fwd depth=0 return\nsteps 2\n\
         x: 5 -> 6 (0x00000006)\n  1: x += 3\n  2: x += 3\nx: 5 -> 2 (0x00000002)\nx: 2 -> 4294967295 (0xffffffff)\n\
         no run history\nerror: no :run to reverse\n"
    );
}

#[test]
fn repl_v10_history_takes_no_argument() {
    assert_eq!(
        repl(
            &[],
            "x: u32; :run x += 1; :history extra; :runs extra; :history 1; :runs 0 1; :history"
        ),
        "defined x\nx: 0 -> 1 (0x00000001)\nerror: :history takes no argument\n\
         error: :runs takes no argument\nerror: :history takes no argument\n\
         error: :runs takes no argument\n  1: x += 1\n"
    );
}

#[test]
fn repl_v10_mem_and_history_change_nothing() {
    let status = "items: 2, vars: 1, arrays: 1, runs: 1, undo: 3, redo: 1, marks: 1\n\
        limits: engine=mir opt=off fuel=4 budget=0 steps=1000000\n";
    let diff = "x: 0 -> 5 (0x00000005)\n";
    let store = "x = 5 (0x00000005)\na = [0, 0]\n";
    assert_eq!(
        repl(
            &[],
            "x: u32; a: [u32; 2]; :run x += 5; :set a[1] 9; :undo; :mark k; :status; \
             :diff prev; :store; :mem; :mem/x 1 1; :mem/d 0 2; :mem 0 0; :mem 9; :mem 0 9; \
             :mem/z; :mem 0 1 2; :history; :runs; :history extra; :status; :diff prev; \
             :store; :marks; :redo; :mem; :history; :undo; :undo; :history; :store"
        ),
        format!(
            "defined x\ndefined a\nx: 0 -> 5 (0x00000005)\na[1] = 9 (0x00000009)\nundone\n\
             marked k (2 items)\n{status}{diff}{store}{zeros}m[1] = 0x00000000\n\
             m[0] = 0\nm[1] = 0\n{NONE}{RANGE}{BOUNDS}\
             error: unknown format in `:mem/z`: use /x, /u, /d, or /b\n\
             error: :mem takes [ADDR [LEN]]\n  1: x += 5\n  1: x += 5\n\
             error: :history takes no argument\n{status}{diff}{store}k  (2 items, 1 runs)\nredone\n\
             {nine}  1: x += 5\nundone\nundone\nno run history\n\
             x = 0 (0x00000000)\na = [0, 0]\n",
            zeros = words(0, &[0, 0]),
            nine = words(0, &[0, 9]),
        )
    );
}

#[test]
fn repl_v10_json_fields() {
    json(
        &repl(
            &["--json"],
            ":mem; :history; a: [u32; 3]; :set a[1] 0xffffffff; :set a[2] 9; :mem; \
             :mem/x 1 2; :mem/d 0x1 1; :mem/u 2; :mem/b 0 0; :mem 3; :mem 0 4; :mem/z; \
             :mem 0 1 2; :mem q; fn main() { a[0] += 1; }; :run; :run a[0] += 2; :history; \
             :runs; :history extra; :back; :runs",
        ),
        "m=[j for j in r if j.get('kind')=='mem']\n\
         v=lambda j:[j['start'],j['count'],j['total'],j['words'],j.get('format')]\n\
         assert v(m[0])==[0,0,0,[],None] and m[0]['text']=='no memory words\\n'\n\
         assert 'format' not in m[0] and m[0]['ok'] is True\n\
         assert v(m[1])==[0,3,3,[0,4294967295,9],None]\n\
         assert m[1]['text']=='m[0] = 0 (0x00000000)\\nm[1] = 4294967295 (0xffffffff)\\n\
         m[2] = 9 (0x00000009)\\n'\n\
         assert v(m[2])==[1,2,3,[4294967295,9],'x']\n\
         assert m[2]['text']=='m[1] = 0xffffffff\\nm[2] = 0x00000009\\n'\n\
         assert v(m[3])==[1,1,3,[4294967295],'d'] and m[3]['text']=='m[1] = -1\\n'\n\
         assert v(m[4])==[2,1,3,[9],'u'] and m[4]['text']=='m[2] = 9\\n'\n\
         assert v(m[5])==[0,0,3,[],'b'] and m[5]['text']=='no memory words\\n'\n\
         e=[j.get('error') for j in m[6:]]\n\
         assert e==['memory address out of range','memory range out of bounds',\
         'unknown format in `:mem/z`: use /x, /u, /d, or /b',':mem takes [ADDR [LEN]]',\
         'memory address `q` is not a decimal or 0x hex number'], e\n\
         assert all(j['ok'] is False and 'words' not in j and 'start' not in j for j in m[6:])\n\
         assert all(j['store']=={'vars':{},'arrays':{'a':[0,4294967295,9]}} for j in m[1:])\n\
         assert all(type(w) is int for j in m[:6] for w in j['words'])\n\
         h=[j for j in r if j.get('kind')=='history']\n\
         assert h[0]['ok'] is True and h[0]['count']==0 and h[0]['runs']==[]\n\
         assert h[0]['text']=='no run history\\n'\n\
         assert h[1]['count']==2 and h[1]['runs']==['fn main','a[0] += 2']\n\
         assert h[1]['text']=='  1: fn main\\n  2: a[0] += 2\\n'\n\
         assert h[2]['runs']==h[1]['runs'] and h[2]['input']==':runs'\n\
         assert h[3]['ok'] is False and h[3]['error']==':history takes no argument'\n\
         assert 'runs' not in h[3] and 'count' not in h[3]\n\
         assert h[4]['count']==1 and h[4]['runs']==['fn main']\n\
         assert h[4]['store']=={'vars':{},'arrays':{'a':[1,4294967295,9]}}\n\
         assert len(m)==11 and len(h)==5",
    );
}

#[test]
fn repl_v10_script_file() {
    let script = Temp::with(
        "script-repl-v10.txt",
        "a: [u32; 2]\n:set a[1] 0xffffffff\n:mem/d 0x1 1\n:run a[0] += 2\n:history\n:mem\n\
         :runs\n:quit\n:mem\n",
    );
    let script = script.path().to_str().unwrap();
    let r = recant(&["repl", "--script", script]);
    assert_eq!(
        (r.code, r.out.as_str(), r.err.as_str()),
        (
            Exit::Ok,
            "defined a\na[1] = 4294967295 (0xffffffff)\nm[1] = -1\na[0]: 0 -> 2 (0x00000002)\n  \
             1: a[0] += 2\nm[0] = 2 (0x00000002)\nm[1] = 4294967295 (0xffffffff)\n  \
             1: a[0] += 2\nbye\n",
            ""
        )
    );
    let r = recant(&["repl", "--json", "--script", script]);
    assert_eq!((r.code, r.err.as_str()), (Exit::Ok, ""), "{r:?}");
    json(
        &r.out,
        "k=[j['kind'] for j in r[1:]]\n\
         assert k==['define','set','mem','run','history','mem','history','quit'], k\n\
         assert all(j['ok'] for j in r[1:])\n\
         assert r[3]['words']==[4294967295] and r[3]['format']=='d' and r[3]['start']==1\n\
         assert r[5]['runs']==['a[0] += 2'] and r[6]['words']==[2,4294967295]",
    );
}

#[test]
fn repl_v10_help_lists_mem_and_history() {
    let help = repl(&[], ":help");
    for line in [
        "  :mem[/FMT] [ADDR [LEN]]\n",
        "                       print LEN data memory words from ADDR (decimal or 0x hex), by\n",
        "                       default at most 16 from address 0, as decimal and hex or as\n",
        "                       /x, /u, /d or /b; nothing is changed\n",
        "  :history | :runs     list the :run history, oldest first, as :back with no STMT\n",
        "                       unwinds it from the end; nothing is changed\n",
        "  :diff [FROM [TO]]    print the store words that differ from FROM to TO, each prev (the\n",
        "  :status              print the counts of definitions, store variables and arrays,\n",
        "  :p/FMT TARGET        print one integer target at its declared width as hex (/x),\n",
        "  :quit | :q           leave\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
