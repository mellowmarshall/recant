#![doc = "Strict native C99 and differential execution against the Law L13 interpreter."]

#[path = "../../examples/spatial/fixtures.rs"]
mod fixtures;
#[path = "../../examples/spatial/native.rs"]
mod native;

mod contracts;

use fixtures::*;
use native::*;
use recant_mir::spatial::{ChannelOp::*, SchedulePolicy::*, *};

fn each_build(p: &SpatialProgram, check: impl Fn(&Native)) {
    for cc in compilers() {
        for level in LEVELS {
            check(&Native::compile(p, cc, &[level]));
        }
    }
}

#[test]
fn multi_island_matrix() {
    for (label, p) in suite() {
        each_build(&p, |bin| {
            let pairs = verify(bin, &p, &initial(&p));
            assert_eq!(pairs, if label == "horizon" { 0 } else { 16 });
            if pairs > 0 {
                assert_eq!(verify_issue_pairs(bin, &p, &initial(&p)), 16);
            }
        });
    }
}

#[test]
fn wrapped_transfers_and_reverse_traces() {
    for capacity in 1..=4 {
        let p = linear(capacity, 13);
        let start = initial(&p);
        let end = exec_forward(&p, &start, ProducerFirst).unwrap().state;
        each_build(&p, |bin| assert_eq!(verify(bin, &p, &start), 16));
        let inverse = p.invert().unwrap();
        let bin = Native::compile(&inverse, "cc", &["-O2"]);
        assert_eq!(verify(&bin, &inverse, &end), 16);
    }
}

#[test]
fn clock_edges_ties_and_rotations() {
    let mut p = pipeline();
    for r in &mut p.topology.regions {
        r.clock_period_ps = match r.id {
            A | B => u64::MAX,
            _ => 3,
        };
    }
    let bin = Native::compile(
        &p,
        "cc",
        &[
            "-O2",
            "-fsanitize=undefined",
            "-fno-sanitize-recover=undefined",
        ],
    );
    assert_eq!(verify(&bin, &p, &initial(&p)), 16);
}

#[test]
fn resident_words_and_credits() {
    let p = linear(3, 1);
    let bin = Native::compile(&p, "cc", &["-O2"]);
    let mut start = initial(&p);
    start.channels.get_mut(&AB).unwrap().extend([7, 0, 9]);
    for policy in SchedulePolicy::ALL {
        let run = exec_forward(&p, &start, policy).unwrap();
        assert_eq!(
            bin.success(&[
                "--json",
                "--input",
                &input(&start),
                "--queue",
                "c70:7,0,9",
                "--policy",
                policy_name(policy)
            ]),
            expected(&p, &run)
        );
        let undo = exec_backward(&p, &run.state, policy).unwrap();
        assert_eq!(undo.state, start);
        assert_eq!(
            bin.success(&[
                "--json",
                "--backward",
                "--input",
                &input(&run.state),
                "--queue",
                "c70:0,9,4294967295",
                "--policy",
                policy_name(policy)
            ]),
            expected(&p, &undo)
        );
    }
}

#[test]
fn empty_traces_and_unused_channels() {
    let unused = linear(3, 0);
    let mut local = unused.clone();
    local.topology.channels.clear();
    local.topology.regions[1].local_words = 1;
    local.regions[0].ops = vec![AddImm { reg: 0, imm: 4 }];
    for p in [SpatialProgram::default(), unused, local] {
        each_build(&p, |bin| {
            let oracle =
                exec_forward(&p, &SpatialState::zeroed(&p.topology).unwrap(), RoundRobin).unwrap();
            assert_eq!(bin.success(&["--json"]), expected(&p, &oracle));
            assert!(bin.success(&["--roundtrip"]).contains("restored"));
        });
    }
}

#[test]
fn names_are_data_even_across_literal_boundaries() {
    let mut p = diamond();
    let names = ["a\"b\\c", "int", "main", "r-0"];
    for (i, name) in names.iter().enumerate() {
        p.topology.regions[i].name = name.to_string();
        p.topology.channels[i].name = name.to_string();
    }
    each_build(&p, |bin| assert_eq!(verify(bin, &p, &initial(&p)), 16));
    let long = "??/\"%n\\λ".repeat(1100);
    p.topology.channels[0].name = long;
    p.topology.regions[0].name = "a\0b\n\t\u{1f}??/\"\\λ".into();
    for cc in compilers() {
        let bin = Native::compile(&p, cc, &["-O2"]);
        let json = bin.success(&["--json"]);
        assert!(json.contains(r#""name":"a\u0000b\u000a\u0009\u001f??/\"\\λ""#));
        assert!(json.contains(&cost::report(&p).unwrap().to_json()));
        assert!(
            bin.success(&[])
                .contains(cost::report(&p).unwrap().to_markdown().trim_end())
        );
    }
}

#[test]
fn issue_policy_orders_and_default_inverse() {
    let mut p = diamond();
    p.regions.swap(0, 3);
    let bin = Native::compile(&p, "cc", &["-O2"]);
    let seed = input(&initial(&p));
    let report = |policy| bin.success(&["--json", "--policy", policy, "--input", &seed]);
    assert_eq!(report("drain_consumer"), report("consumer_first"));
    assert!(report("reverse_round_robin").contains(r#""schedule":[17,2,17,93,2,93,2,93,0,0,0]"#));
    assert!(report("highest_channel").contains(r#""schedule":[17,17,93,2,2,2,93,93,0,0,0]"#));
    let default = bin.success(&[
        "--json",
        "--roundtrip",
        "--input",
        &seed,
        "--policy",
        "highest_channel",
    ]);
    assert_eq!(
        default,
        bin.success(&[
            "--json",
            "--roundtrip",
            "--input",
            &seed,
            "--policy",
            "highest_channel",
            "--backward-policy",
            "highest_channel"
        ])
    );
}
