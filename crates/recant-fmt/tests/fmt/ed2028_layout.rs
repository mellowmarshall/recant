use crate::cli_fixture::{assert_idempotent, comments, has, spellings, status, stdin, text};
use crate::round_trip::assert_source_round_trips;
use recant_ast::runs::{Outcome, runs_with_io};
use recant_fmt::{
    JsonEntry, apply_edits, format_edits, format_json_with_edits, format_lines, format_str,
};
use recant_mir::interp::{State, Stop, Streams, run_seen_io, run_state};
use recant_mir::ir::{Dir, Module};
use recant_syntax::{parse_checked, spatial};
use std::path::Path;

const DOCUMENTED: &str = include_str!("fixtures/spatial.rc");

fn graph(source: &str) -> spatial::SpatialGraph {
    let mut graph = spatial::parse(source).unwrap();
    for region in &mut graph.regions {
        region.span = Default::default();
    }
    for channel in &mut graph.channels {
        channel.span = Default::default();
        for site in &mut channel.sites {
            site.span = Default::default();
        }
    }
    graph
}

#[track_caller]
fn equivalent(source: &str, formatted: &str) -> Module {
    let checked = |src: &str| parse_checked(src).unwrap_or_else(|ds| panic!("{ds:?}\n{src}"));
    let before = checked(source);
    let after = checked(formatted);
    assert_eq!(before.unspanned(), after.unspanned(), "{formatted}");
    assert_eq!(graph(source), graph(formatted), "{formatted}");
    let module = recant_mir::lower::lower(&after).unwrap();
    assert_eq!(recant_mir::lower::lower(&before).unwrap(), module);
    module
}

#[track_caller]
fn syntax_round_trip(source: &str) -> String {
    let formatted = assert_idempotent(source);
    assert_eq!(spellings(source), spellings(&formatted));
    assert_eq!(comments(source), comments(&formatted));
    formatted
}

#[track_caller]
fn canonical(source: &str) -> String {
    let formatted = syntax_round_trip(source);
    equivalent(source, &formatted);
    formatted
}

#[test]
fn corpus_preserves_concrete_trees_graphs_and_execution() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/ed2028");
    for (path, source, formatted) in assert_source_round_trips(&root) {
        let module = equivalent(&source, &formatted);
        let checked = recant_mir::wf::check(&module).unwrap();
        let vectors = runs_with_io(&formatted).unwrap();
        assert!(!vectors.is_empty(), "{}", path.display());
        for vector in vectors {
            let run = vector.run;
            let start = State::flat(module.vars.len(), &run.start).unwrap();
            let mut io = Streams {
                input: vector.input.into(),
                output: Vec::new(),
            };
            let result = run_seen_io(
                &checked,
                Dir::Forward,
                (run.fuel, run.budget),
                start.clone(),
                &mut io,
                |_| {},
            );
            assert_eq!(io.output, vector.output);
            match run.want {
                Outcome::Stop(reason) => assert_eq!(result.unwrap_err().name(), reason),
                Outcome::Ok(words) => {
                    let end = result.unwrap();
                    assert_eq!(end.words(), words);
                    let inverse = run_state(&checked, Dir::Backward, run.fuel, run.budget, end);
                    assert_eq!(
                        inverse,
                        if run.horizon {
                            Err(Stop::Horizon)
                        } else {
                            Ok(start)
                        }
                    );
                }
            }
        }
    }
}

#[test]
fn documented_regions_keep_paragraphs_comments_and_trailing_semicolons() {
    let source = DOCUMENTED
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("\r\n")
        .replace("\r\n\r\n", "\r\n\r\n\r\n")
        .replace(": ", " :")
        .replace(", ", "  ,")
        .replace("Stream<", "Stream  < ")
        .replace('>', " >")
        .replace("needs(", "needs  ( ")
        .replace("needs [", "needs[");
    assert_eq!(canonical(&source), DOCUMENTED);
    status(&stdin(&["--check", "-"], &source), 1);
    status(&stdin(&["--check", "-"], DOCUMENTED), 0);
}

#[test]
fn line_comments_can_interrupt_every_spatial_token() {
    let mut source = String::new();
    let tokens = spellings(DOCUMENTED);
    for (i, (_, token)) in tokens.iter().enumerate() {
        source.push_str(&format!("{token}   /// token {i}\r\n"));
    }
    let formatted = canonical(&source);
    assert_eq!(
        formatted.lines().filter(|line| !line.is_empty()).count(),
        tokens.len()
    );
    assert!(!formatted.contains('\r'));
}

#[test]
fn region_targets_and_legacy_state_forms() {
    let source = r#"edition"2028";region A at pisa{ };;region B at 2lal{}
region C at s2lal{  }region D at rtwo{}region E at optical{ }
region F at native{}region G{u32 n array u32 data [ 3 ];tag; fn idle(){}};fn main(){}"#;
    assert_eq!(
        canonical(source),
        r#"edition "2028";

region A at pisa {};;
region B at 2lal {}
region C at s2lal {}
region D at rtwo {}
region E at optical {}
region F at native {}
region G {
  u32 n
  array u32 data[3];
  tag;
  fn idle() {}
};
fn main() {}
"#
    );
}

#[test]
fn region_state_and_public_procedures_keep_contextual_at() {
    let source = r#"edition "2028"
region at at pisa{at:u32;lanes:simd < u32,4 >;grid:[[u32;2];3];
#[budget(erased_bits<=0)]pub fn at()needs ( ){at+=1}}
fn main(){}"#;
    has(
        &canonical(source),
        &[
            "region at at pisa {\n  at: u32;\n  lanes: simd<u32, 4>;\n  grid: [[u32; 2]; 3];\n",
            "  #[budget(erased_bits <= 0)]\n  pub fn at() needs() {\n    at += 1\n  }\n}",
        ],
    );
}

#[test]
fn parenthesized_effects_on_laws_proofs_and_functions() {
    let source = r#"edition "2028"
law hold()needs ( Horizon ){}
proof check for hold()needs ( Horizon ){}
fn main()needs ( Horizon , Memory ){}"#;
    has(
        &syntax_round_trip(source),
        &[
            "law hold() needs(Horizon) {}",
            "proof check for hold() needs(Horizon) {}",
            "fn main() needs(Horizon, Memory) {}",
        ],
    );
}

#[test]
fn channel_types_capacities_and_routes_are_kept_in_source_order() {
    let name = "sample".repeat(24);
    let source = format!(
        r#"edition "2028"
const N:u32=2
region A{{x:[u32;2];fn put(){{send {name} ,x [ 1+ - 1 ]}}}}region B{{y:u32;fn get(){{recv {name},y}}}}
channel {name}:Stream < u32,N +1 >from A to B via hybrid_bond;
channel ack : Stream <q16 ,1 > from B to A via wdm;;channel spare:Stream< i64, 4>from A to B
fn main(){{cant A :: put ( );cant B :: get( )}}"#
    );
    let formatted = canonical(&source);
    has(
        &formatted,
        &[
            &format!("    send {name}, x[1 + -1]\n"),
            &format!("    recv {name}, y\n"),
            &format!("channel {name}: Stream<u32, N + 1> from A to B via hybrid_bond;\n"),
            "channel ack: Stream<q16, 1> from B to A via wdm;;\nchannel spare: Stream<i64, 4> from A to B\n",
            "fn main() {\n  cant A::put();\n  cant B::get()\n}",
        ],
    );
}

#[test]
fn scalar_streams_keep_capacity_expressions_distinct_from_the_angle_brackets() {
    for scalar in [
        "bool", "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64", "q16", "q32",
    ] {
        let source = format!(
            r#"edition "2028"
region A{{x:{scalar};fn emit(){{send data,x}}}}region B{{y:{scalar};fn get(){{recv data,y}}}}
channel data:Stream <{scalar},3+ - 1>from A to B
fn main(){{cant A::emit();cant B::get()}}"#
        );
        let expected = format!("channel data: Stream<{scalar}, 3 + -1> from A to B");
        assert!(canonical(&source).contains(&expected));
    }
}

#[test]
fn stream_capacity_casts_keep_separate_closing_angles() {
    for stream in [
        "Stream<u32, 1 as Foo<2> >",
        "Stream<u32, 1 as Foo<Foo<u32>> >",
        "Stream<u32, 1 as Foo<Foo<Foo<u32>>> >",
        "Stream<u32, 1 as Foo<2> // capacity\n>",
        "Stream<u32, 1 as Foo<Foo<u32> > // capacity\n>",
        "Stream<u32, 1 as Foo<Foo<u32> > + 1>",
        "Stream<u32, (8 >> 1)>",
    ] {
        let source = format!(
            r#"edition "2028"
region A{{}}region B{{}}
channel q:{stream}from A to B
fn main(){{}}"#
        );
        let formatted = syntax_round_trip(&source);
        let expected = format!("channel q: {stream} from A to B\n");
        assert!(formatted.contains(&expected), "{formatted}");
    }
}

#[test]
fn nested_transfers_preserve_places_and_control_flow() {
    let source = r#"edition "2028"
const N=2
region A{flag:u32;xs:[u32;N]
fn emit(){for i in 0 .. N{if flag==1{send q , xs [ i ]}else{send q,xs[i]}}}}
region B{ys:[u32;N]fn take(){for i in 0 .. N{recv q ,ys [i]}}}
channel q:Stream <u32,N>from A to B
fn main(){cant A::emit();cant B::take()}"#;
    has(
        &canonical(source),
        &[
            "region A {\n  flag: u32;\n  xs: [u32; N]\n  fn emit() {\n    for i in 0..N {\n      if flag == 1 {\n        send q, xs[i]\n      } else {\n        send q, xs[i]\n      }\n    }\n  }\n}",
            "    for i in 0..N {\n      recv q, ys[i]\n    }",
        ],
    );
}

#[test]
fn channel_statements_in_with_loops_matches_and_locals() {
    let source = r#"edition "2028"
enum Pick{First,Last}
region A{xs:[u32;2];fn put(){with{let j:u32=0}do{send q , xs [ j ]}}}
region B{choice:Pick;i:u32;y:u32;ys:[u32;2];fn take()needs(Horizon){
from i==0{commit q}loop{i+=1}until i==1
match choice{Pick::First=>{recv q ,y},Pick::Last=>{commit q}}
local j:u32=1{recv q,ys [ j ]}delocal j=1}}
channel q:Stream<u32,4>from A to B
fn main(){}"#;
    has(
        &syntax_round_trip(source),
        &[
            "    with {\n      let j: u32 = 0\n    } do {\n      send q, xs[j]\n    }",
            "    from i == 0 {\n      commit q\n    } loop {\n      i += 1\n    } until i == 1",
            "    match choice {\n      Pick::First => {\n        recv q, y\n      },",
            "      Pick::Last => {\n        commit q\n      }\n    }",
            "    local j: u32 = 1 {\n      recv q, ys[j]\n    } delocal j = 1",
        ],
    );
}

#[test]
fn method_endpoints_and_generic_region_procedures() {
    let source = r#"edition "2028"
struct Word{v:u32}
trait Push{fn put(&mut self) fn forward(&mut self){cant self.put()}}
impl Push for Word{fn put(&mut self){send q , self . v}}
impl Word{fn take(&mut self){recv q,self . v}}
region A{a:Word;fn emit(){cant Push::forward(&mut a)}}
region B{b:Word;fn read<const N:u32>(){cant b.take(); b.v+=N}
fn take(){cant read :: < 1 > ( )}}
channel q:Stream<u32,1>from A to B
fn main(){cant A::emit();cant B::take()}"#;
    has(
        &canonical(source),
        &[
            "trait Push {\n  fn put(&mut self)\n  fn forward(&mut self) {\n    cant self.put()\n  }\n}",
            "impl Push for Word {\n  fn put(&mut self) {\n    send q, self.v\n  }\n}",
            "impl Word {\n  fn take(&mut self) {\n    recv q, self.v\n  }\n}",
            "  fn read<const N: u32>() {\n    cant b.take();\n    b.v += N\n  }",
            "  fn take() {\n    cant read::<1>()\n  }",
        ],
    );
}

#[test]
fn commit_in_an_inherent_method_and_composite_region_state() {
    let source = r#"edition "2028"
struct Port<const N:u32>{buffer:[u32;N]}
impl Port<2>{fn flush(&mut self)needs (Horizon) {commit out}}
region A{pair:(u32,u32);fn put(){send out,pair . 0}}
region B{p:Port <2>;fn take()needs(Horizon){cant p.flush()}}
channel out:Stream <u32,1> from A to B
fn main()needs(Horizon){cant A::put();cant B::take()}"#;
    has(
        &canonical(source),
        &[
            "  fn flush(&mut self) needs(Horizon) {\n    commit out\n  }",
            "  pair: (u32, u32);\n  fn put() {\n    send out, pair.0",
            "  p: Port<2>;\n  fn take() needs(Horizon) {",
        ],
    );
}

#[test]
fn json_ranges_preserve_unselected_bytes_and_defer_channel_joins() {
    let source = r#"edition "2028"

region A at pisa{
x:u32;z:u32
fn put(){
send q ,x;
send log,z
}
}
region B{y:u32
fn drain()needs ( Horizon ){
recv q , y
commit log
}
}
channel q : Stream < u32 ,
1 >from A to B
channel log : Stream< u32 ,1> from A to B
fn main()needs(Horizon){cant A::put();cant B::drain()}
"#
    .replace('\n', "\r\n");
    let full = canonical(&source);
    let report = JsonEntry {
        path: "-",
        changed: true,
        diff: None,
    };
    for (first, last, replacement) in [
        (
            3,
            9,
            "region A at pisa {\n  x: u32;\n  z: u32\n  fn put() {\n    send q, x;\n    send log, z\n  }\n}\n",
        ),
        (4, 4, "  x: u32;\n  z: u32\n"),
        (6, 6, "    send q, x;\n"),
        (12, 13, "    recv q, y\n    commit log\n"),
        (16, 16, "channel q: Stream<u32,\r\n"),
        (
            16,
            18,
            "channel q: Stream<u32, 1> from A to B\nchannel log: Stream<u32, 1> from A to B\n",
        ),
        (1, 19, full.as_str()),
    ] {
        let mut lines = source.split_inclusive('\n');
        let before: String = lines.by_ref().take(first - 1).collect();
        let after: String = lines.skip(last - first + 1).collect();
        let expected = format!("{before}{replacement}{after}");
        assert_eq!(format_lines(&source, first, last).unwrap(), expected);
        equivalent(&source, &expected);
        assert_eq!(format_str(&expected).unwrap(), full);
        let edits = format_edits(&source, &expected);
        assert!(
            edits
                .iter()
                .all(|e| e.start_line >= first && e.end_line <= last)
        );
        assert_eq!(apply_edits(&source, &edits).unwrap(), expected);
        let flag = format!("--lines={first}:{last}");
        let output = stdin(&["--json", "--edits", "--check", &flag, "-"], &source);
        status(&output, 1);
        assert!(output.stderr.is_empty());
        assert_eq!(
            text(&output.stdout),
            format_json_with_edits("check", &[(report, &edits)])
        );
    }
}

#[test]
fn trait_defaults_and_invalid_endpoints_keep_their_diagnostics() {
    let source = r#"edition "2028"
trait Transfer{fn push(&mut self){send q,self . v}
fn take(&mut self)needs ( Horizon ){recv q,self . v;commit q}}
region A{}region B{}channel q:Stream<u32,2>from A to B
fn main(){}"#;
    let formatted = assert_idempotent(source);
    has(
        &formatted,
        &[
            "trait Transfer {\n  fn push(&mut self) {\n    send q, self.v\n  }",
            "  fn take(&mut self) needs(Horizon) {\n    recv q, self.v;\n    commit q\n  }\n}",
        ],
    );
    for (input, code) in [
        (source.to_owned(), "R-SPT-004"),
        (DOCUMENTED.replace("2lal", "bogus"), "R-SPT-003"),
        (DOCUMENTED.replace("via wire", "via bogus"), "R-SPT-003"),
        (DOCUMENTED.replace("needs(Horizon,)", ""), "R-SPT-008"),
        (DOCUMENTED.replace("to Sink", "to Missing"), "R-SPT-002"),
    ] {
        let diagnostics = |src: &str| {
            parse_checked(src)
                .unwrap_err()
                .into_iter()
                .map(|d| (d.code.id(), d.message))
                .collect::<Vec<_>>()
        };
        let original = diagnostics(&input);
        assert_eq!(original[0].0, code);
        assert_eq!(diagnostics(&assert_idempotent(&input)), original);
    }
}

#[test]
fn malformed_or_partial_spatial_programs_return_diagnostics_without_edits() {
    for item in [
        "region A at",
        "region A { fn f() { send q,",
        "region A { fn f() { recv q, x[ } }",
        "region A { fn f() { commit } }",
        "region A { fn f() { send q, x + 1 } }",
        "channel a: Stream<",
        "channel a: Stream<u32, 1,> from A to B",
        "channel a: Stream<Pair<u8>, 1> from A to B",
        "channel a: Stream<[u32; 2], 1> from A to B",
        "channel a: Stream<(u32, u32), 1> from A to B",
        "channel a: Stream<u32, 1> from A to B via",
        "fn f() needs(Horizon { commit q }",
    ] {
        let source = format!("edition \"2028\"\n{item}");
        assert!(!format_str(&source).unwrap_err().is_empty(), "{item}");
        let output = stdin(
            &["--json", "--edits", "--lines=1:1", "--check", "-"],
            &source,
        );
        status(&output, 2);
        assert!(output.stdout.is_empty());
        assert!(text(&output.stderr).contains("R-SYN-001"), "{item}");
    }
}

#[test]
fn earlier_editions_still_accept_spatial_names_as_identifiers() {
    for name in [
        "region", "at", "channel", "Stream", "via", "send", "recv", "commit",
    ] {
        let legacy = format!("edition \"2026\"\nu32 {name}\nprocedure main\n  {name}+=1");
        let modern = format!("edition \"2027\"\n{name}:u32\nfn main(){{{name}+=1}}");
        assert_eq!(
            assert_idempotent(&legacy),
            format!("edition \"2026\"\n\nu32 {name}\nprocedure main\n  {name} += 1\n")
        );
        assert_eq!(
            assert_idempotent(&modern),
            format!("edition \"2027\"\n\n{name}: u32\nfn main() {{\n  {name} += 1\n}}\n")
        );
    }
}
