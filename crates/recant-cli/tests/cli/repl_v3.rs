//! `recant repl` v3 (#1572): `:mir invert|stats|callgraph`, `:trace`/`:rtrace`
//! and `:asm stats`, through the real binary.

use crate::repl_v2::{json, repl};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const PAIR: &str = "x: u32; y: u32; fn main() { x += 3; y += x; }";

const MIR: &str = "vars x y

proc main
begin(%0, %1)
  %2 := %0 += 3
  %3 := %1 += %2
  end(%2, %3)
";

const BURN: &str = "a: u32; b: u32; arr: [u32; 2]; fn main() { b += a; burn a; arr[1] += b; }";

const CALLS: &str =
    "x: u32; fn inc() { x += 1; }; fn main() { call inc(); uncall inc(); call inc(); }";

fn after(out: &str, marker: &str) -> String {
    out.split_once(marker)
        .map(|(_, rest)| format!("{marker}{rest}"))
        .unwrap_or_else(|| panic!("{marker:?} not in {out}"))
}

fn defined(out: &str) -> String {
    out.lines()
        .filter(|l| !l.starts_with("defined ") && !l.starts_with("opt is "))
        .map(|l| format!("{l}\n"))
        .collect()
}

#[test]
fn repl_v3_mir_listing_inverse_stats_and_callgraph() {
    assert_eq!(defined(&repl(&[], &format!("{PAIR}; :mir"))), MIR);
    let forward = recant_mir::parse::parse(MIR).unwrap();
    let inverse = defined(&repl(&[], &format!("{PAIR}; :mir invert")));
    let parsed = recant_mir::parse::parse(&inverse).unwrap();
    assert_eq!(parsed, recant_mir::invert::module(&forward), "{inverse}");
    assert!(recant_mir::wf::check(&parsed).is_ok());
    assert_eq!(
        inverse,
        recant_mir::print::print(&recant_mir::invert::module(&forward))
    );
    assert!(
        inverse.contains("%1 := %3 -= %2") && inverse.contains("%0 := %2 -= 3"),
        "{inverse}"
    );
    let stats = defined(&repl(&[], &format!("{PAIR}; :mir stats")));
    assert!(
        stats.starts_with("vars 2  memory 0  opt false\nproc "),
        "{stats}"
    );
    assert!(
        stats
            .lines()
            .any(|l| l.split_whitespace().collect::<Vec<_>>()[..4] == ["main", "1", "2", "2"]),
        "{stats}"
    );
    let graph = defined(&repl(&[], &format!("{CALLS}; :mir callgraph")));
    assert!(graph.starts_with("procs main inc\n"), "{graph}");
    assert!(
        graph.contains("main -> inc [call x2]\nmain -> inc [uncall x1]\n"),
        "{graph}"
    );
    assert_eq!(
        defined(&repl(&[], &format!("{PAIR}; :mir callgraph"))),
        "procs main\n(no calls)\n"
    );
    let bad = repl(&[], &format!("{PAIR}; :mir bogus"));
    assert!(
        bad.ends_with("error: :mir expects invert, stats or callgraph\n"),
        "{bad}"
    );
    json(
        &repl(
            &["--json"],
            &format!("{PAIR}; :mir; :mir invert; :mir stats; {CALLS}; :mir callgraph; :mir bogus"),
        ),
        "m=[j for j in r[1:] if j['kind']=='mir']\n\
         assert m[0]['ok'] and 'mode' not in m[0] and m[0]['text'].startswith('vars x y')\n\
         assert m[1]['mode']=='invert' and '-= 3' in m[1]['text']\n\
         assert m[2]['mode']=='stats' and m[2]['stats']['schema']=='recant.mir.stats.v1'\n\
         assert m[2]['stats']['total']['instructions']==2 and m[2]['stats']['memory']==0\n\
         assert m[3]['mode']=='callgraph' and m[3]['callgraph']['schema']=='recant.mir.callgraph.v1'\n\
         assert {(e['to'],e['dir'],e['count']) for e in m[3]['callgraph']['edges']}=={('inc','call',2),('inc','uncall',1)}\n\
         assert m[4]['ok'] is False and m[4]['error']==':mir expects invert, stats or callgraph'",
    );
}

#[test]
fn repl_v3_opt_reaches_mir_inverse_stats_and_asm_stats() {
    let src = "x: u32; fn main() { x += 3; x += 4 }";
    let out = repl(
        &[],
        &format!("{src}; :mir stats; :opt on; :mir; :mir invert; :mir stats; :asm stats"),
    );
    let on = after(&out, "opt is on");
    assert!(out.contains("vars 1  memory 0  opt false\n"), "{out}");
    assert!(on.contains("+= 7") && !on.contains("+= 3"), "{out}");
    assert!(on.contains("-= 7") && !on.contains("-= 4"), "{out}");
    assert!(on.contains("vars 1  memory 0  opt true\n"), "{out}");
    assert!(on.contains("PISA-T stats: 2 code words"), "{out}");
    json(
        &repl(
            &["--json", "--opt"],
            &format!("{src}; :mir stats; :asm stats"),
        ),
        "assert r[3]['stats']['opt'] is True and r[3]['stats']['total']['updates']==1\n\
         assert r[4]['code_words']==2 and r[4]['families']['alu']==1",
    );
}

#[test]
fn repl_v3_trace_and_rtrace_show_steps_and_leave_the_store() {
    let setup = format!("{PAIR}; :set x 5");
    let out = repl(
        &[],
        &format!("{setup}; :store; :trace; :rtrace; :trace x += 3; :rtrace y += 2; :store"),
    );
    let stores: Vec<&str> = out
        .matches("x = 5 (0x00000005)\ny = 0 (0x00000000)\n")
        .collect();
    assert_eq!(stores.len(), 2, "{out}");
    let fwd = after(&out, "trace (mir, forward)\n");
    assert!(
        fwd.starts_with(
            "trace (mir, forward)\n\
             1 main fwd depth=0 update Add x: 5 -> 8\n\
             2 main fwd depth=0 update Add y: 0 -> 8\n\
             3 main fwd depth=0 return\n\
             steps 3\n\
             x: 5 -> 8 (0x00000008)\ny: 0 -> 8 (0x00000008)\n\
             trace (mir, backward)\n\
             1 main bwd depth=0 update Sub y: 0 -> 4294967291\n\
             2 main bwd depth=0 update Sub x: 5 -> 2\n\
             3 main bwd depth=0 return\n\
             steps 3\n\
             x: 5 -> 2 (0x00000002)\ny: 0 -> 4294967291 (0xfffffffb)\n\
             trace (mir, forward)\n\
             1 main fwd depth=0 update Add x: 5 -> 8\n\
             2 main fwd depth=0 return\n\
             steps 2\n\
             x: 5 -> 8 (0x00000008)\n\
             trace (mir, backward)\n\
             1 main bwd depth=0 update Sub y: 0 -> 4294967294\n\
             2 main bwd depth=0 return\n\
             steps 2\n"
        ),
        "{out}"
    );
    let undo = repl(&[], &format!("{setup}; :trace; :undo; :store"));
    assert!(
        undo.ends_with("undone\nx = 0 (0x00000000)\ny = 0 (0x00000000)\n"),
        "{undo}"
    );
    let emu = repl(&[], &format!("{setup}; :engine emu; :trace"));
    assert!(emu.contains("engine: emu\ntrace (mir, forward)\n"), "{emu}");
    let none = repl(&[], "x: u32; :trace; :rtrace");
    assert_eq!(
        none.matches("error: no `fn main` is defined; give a statement: :run STMT\n")
            .count(),
        2,
        "{none}"
    );
    let bad = repl(&[], "x: u32; :trace x += nope");
    assert!(bad.contains("error: "), "{bad}");
    json(
        &repl(
            &["--json"],
            &format!("{setup}; :trace; :rtrace x += 1; :trace x += nope"),
        ),
        "t=[j for j in r[1:] if j['kind'] in ('trace','rtrace')]\n\
         assert [j['kind'] for j in t]==['trace','rtrace','trace']\n\
         assert t[0]['ok'] and t[0]['engine']=='mir' and t[0]['direction']=='forward'\n\
         assert t[0]['steps']==3 and t[0]['events_shown']==3 and t[0]['truncated'] is False\n\
         assert t[0]['trace_ok'] is True and t[0]['stop'] is None and t[0]['output']==[]\n\
         assert t[1]['direction']=='backward' and t[1]['steps']==2\n\
         assert t[1]['store']=={'vars':{'x':5,'y':0},'arrays':{}}\n\
         assert t[2]['ok'] is False and 'trace_ok' not in t[2]",
    );
}

#[test]
fn repl_v3_trace_reports_horizon_fuel_and_truncation() {
    let out = repl(&[], &format!("{BURN}; :set a 3; :run; :rtrace; :store"));
    assert!(
        out.contains(
            "trace (mir, backward)\n\
             1 main bwd depth=0 branch\n\
             2 main bwd depth=0 branch\n\
             3 main bwd depth=0 mem Exch _arr: 0 -> 3 arr[1]: 3 -> 0\n\
             4 main bwd depth=0 update Sub _arr: 3 -> 0\n\
             5 main bwd depth=0 mem Exch\n\
             6 main bwd depth=0 branch\n\
             7 main bwd depth=0 branch\n\
             8 main bwd depth=0 flag Unburn\n\
             steps 8\nstop SHorizon\nbacktrace:\n  main bwd depth=0\n\
             store at stop:\narr[1]: 3 -> 0 (0x00000000)\n"
        ),
        "{out}"
    );
    assert!(
        out.ends_with(
            "a = 0 (0x00000000)\nb = 3 (0x00000003)\narr = [0, 3]\n  arr[1] = 3 (0x00000003)\n"
        ),
        "{out}"
    );
    let loops = "x: u32; fn main() { for i in 0..5 { x += 1; } }";
    let fuel = repl(&["--fuel", "2"], &format!("{loops}; :trace; :store"));
    assert!(
        fuel.contains(
            "stop SFuel\nbacktrace:\n  main fwd depth=0\nstore at stop:\nx: 0 -> 1 (0x00000001)\n"
        ),
        "{fuel}"
    );
    assert!(fuel.ends_with("x = 0 (0x00000000)\n"), "{fuel}");
    let long = "arr: [u32; 3]; fn main() { for i in 0..1500 { arr[1] += 1; } }";
    let flags = ["--fuel", "5000", "--budget", "5000"];
    let big = repl(&flags, &format!("{long}; :trace"));
    assert!(big.contains("\n1000 main fwd depth=0 "), "{big}");
    assert!(!big.contains("\n1001 main"), "{big}");
    assert!(
        big.ends_with(
            "(trace truncated, showing the first 1000)\narr[1]: 0 -> 1500 (0x000005dc)\n"
        ),
        "{big}"
    );
    json(
        &repl(&["--json"], &format!("{BURN}; :set a 3; :run; :rtrace")),
        "t=r[-1]\nassert t['ok'] is True and t['kind']=='rtrace'\n\
         assert t['trace_ok'] is False and t['stop']=='SHorizon' and t['steps']==8\n\
         assert 'stop SHorizon' in t['text']",
    );
    json(
        &repl(
            &["--json", "--fuel", "5000", "--budget", "5000"],
            &format!("{long}; :trace"),
        ),
        "t=r[-1]\nassert t['truncated'] is True and t['events_shown']==1000 and t['steps']>1000\n\
         assert t['trace_ok'] is True",
    );
}

#[test]
fn repl_v3_asm_stats_matches_the_build_and_bare_asm_is_unchanged() {
    let out = defined(&repl(&[], &format!("{PAIR}; :asm")));
    assert!(
        out.starts_with(
            "; PISA-T: 3 code words, 0 ancillas, 0 spills\n; R-MIR compiled by recant-backend"
        ),
        "{out}"
    );
    assert!(
        out.ends_with("    ADDI r1, 3\nmain_b0_s1:\n    ADD r2, r1\nmain_halt: HALT\n"),
        "{out}"
    );
    let zero = defined(&repl(&[], &format!("{PAIR}; :asm stats")));
    assert_eq!(
        zero,
        "PISA-T stats: 3 code words, 2 vars (2 registers, 0 spills), 0 ancillas, msize 0\n\
         families: alu 2, shift 0, branch 0, memory 0, swap 0, park 0, io 0, burn 0, control 1\n\
         zero-burn: yes (0 burn instructions)\n"
    );
    let (src, bin) = (Temp::new("repl-v3-burn.rc"), Temp::new("repl-v3-burn.bin"));
    let file = src.path().to_str().unwrap();
    let burn = repl(
        &[],
        &format!("{BURN}; :save {file}; :asm stats; :asm bogus"),
    );
    assert!(
        burn.contains("zero-burn: no (2 burn instructions)\n"),
        "{burn}"
    );
    assert!(!burn.contains("HALT"), "{burn}");
    assert!(burn.ends_with("error: :asm expects stats\n"), "{burn}");
    let built = recant(&["build", file, "--json", "-o", bin.path().to_str().unwrap()]);
    assert_eq!(built.code, Exit::Ok, "{built:?}");
    json(
        &format!(
            "{}{}",
            repl(
                &["--json"],
                &format!("{BURN}; :asm; :asm stats; :asm bogus")
            ),
            built.out
        ),
        "b=r[-1]\na=[j for j in r[1:-1] if j['kind']=='asm']\n\
         assert set(a[0])>={'code_words','ancillas','spills'} and 'families' not in a[0]\n\
         s=a[1]\n\
         assert (s['code_words'],s['vars'],s['registers'],s['spills'],s['msize'])==(b['instructions'],b['vars'],b['registers'],b['spills'],b['msize'])\n\
         assert s['families']==b['families'] and s['burn_instructions']==b['burn_instructions']==2\n\
         assert s['zero_burn'] is False and s['ancillas']==a[0]['ancillas'] and s['code_words']==a[0]['code_words']\n\
         assert a[2]['ok'] is False and a[2]['error']==':asm expects stats'",
    );
}

#[test]
fn repl_v3_help_lists_the_new_commands() {
    let help = repl(&[], ":help");
    for line in [
        "  :trace [STMT]        trace STMT (or fn main) forward on R-MIR",
        "  :rtrace [STMT]       trace STMT (or fn main) backward on R-MIR",
        "  :asm [stats]         print the session's PISA-T assembly",
        "  :mir [invert|stats|callgraph]\n",
        "instruction counts or its call graph (optimized with :opt on)\n",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
    assert!(!help.contains("--opt"), "{help}");
}
