use crate::cli_harness::{
    assert_stats_match_trace, emu_program, emu_stdin, extract_json_field, field_u64, ok_text,
};

#[test]
fn stats_exch_unchanged_reverted_mxor_and_bitset_boundaries() {
    let out = emu_program("op_exch.s", &["--reg", "r2=99", "--stats", "--json"]);
    let j = ok_text(&out);
    let stats = extract_json_field(&j, "stats");
    assert_eq!(field_u64(stats, "steps"), 3);
    assert_eq!(field_u64(extract_json_field(stats, "ops"), "memory"), 2);
    assert_eq!(field_u64(stats, "mem_touched"), 1);

    let rt = ok_text(&emu_program(
        "op_exch.s",
        &["--reg", "r2=99", "--round-trip", "--stats", "--json"],
    ));
    let rt_stats = extract_json_field(&rt, "stats");
    assert_eq!(
        field_u64(extract_json_field(rt_stats, "forward"), "mem_touched"),
        1
    );
    assert_eq!(
        field_u64(extract_json_field(rt_stats, "backward"), "mem_touched"),
        1
    );

    let mxor = ok_text(&emu_program(
        "op_mxor.s",
        &["--round-trip", "--stats", "--json"],
    ));
    let mxor_stats = extract_json_field(&mxor, "stats");
    for leg in ["forward", "backward"] {
        let s = extract_json_field(mxor_stats, leg);
        assert_eq!(field_u64(extract_json_field(s, "ops"), "memory"), 2);
        assert_eq!(field_u64(s, "mem_touched"), 0);
    }

    let boundary = "\
.mem 66
.data 0, 5
.data 63, 7
.data 64, 9
        ADDI r1, 5
        EXCH r1, [r0]
        ADDI r1, 1
        EXCH r1, [r0]
        EXCH r1, [r0]
        ADDI r2, 63
        ADDI r3, 11
        EXCH r3, [r2]
        ADDI r2, 1
        EXCH r3, [r2]
        ADDI r2, 1
        MXOR r4, [r2]
        HALT
";
    let plain = ok_text(&emu_stdin(&["--round-trip", "--stats", "--json"], boundary));
    let traced = ok_text(&emu_stdin(
        &["--round-trip", "--stats", "--trace", "--json"],
        boundary,
    ));
    let s_plain = extract_json_field(&plain, "stats");
    let s_traced = extract_json_field(&traced, "stats");
    assert_eq!(s_plain, s_traced);
    for (leg, dir) in [("forward", "F"), ("backward", "B")] {
        let s = extract_json_field(s_plain, leg);
        assert_eq!(field_u64(s, "mem_touched"), 3, "{leg}: {s}");
        assert_eq!(field_u64(extract_json_field(s, "ops"), "memory"), 6);
        assert_stats_match_trace(&traced, dir, s);
    }
}

#[test]
fn stats_park_initial_peak_transitions_and_backward_round_trip() {
    let initial_only = "\
.park r1, 1
.park r2, 2
.park r3, 7
        HALT
";
    let j = ok_text(&emu_stdin(&["--stats", "--json"], initial_only));
    let s = extract_json_field(&j, "stats");
    assert_eq!(field_u64(s, "steps"), 0);
    assert_eq!(field_u64(s, "peak_parked"), 3);
    assert_eq!(field_u64(s, "final_parked"), 3);

    let transitions = "\
.park r1, 1
.park r2, 2
        PARK  r3
        PARKZ r4
        WAKE  r1
        WAKEZ r2
        PARK  r5
        HALT
";
    let plain = ok_text(&emu_stdin(
        &["--round-trip", "--stats", "--json"],
        transitions,
    ));
    let traced = ok_text(&emu_stdin(
        &["--round-trip", "--stats", "--trace", "--json"],
        transitions,
    ));
    let s_plain = extract_json_field(&plain, "stats");
    assert_eq!(s_plain, extract_json_field(&traced, "stats"));
    let fwd = extract_json_field(s_plain, "forward");
    assert_eq!(field_u64(fwd, "steps"), 5);
    assert_eq!(field_u64(extract_json_field(fwd, "ops"), "park"), 5);
    assert_eq!(field_u64(fwd, "peak_parked"), 4);
    assert_eq!(field_u64(fwd, "final_parked"), 3);
    let bwd = extract_json_field(s_plain, "backward");
    assert_eq!(field_u64(bwd, "steps"), 5);
    assert_eq!(field_u64(extract_json_field(bwd, "ops"), "park"), 5);
    assert_eq!(field_u64(bwd, "peak_parked"), 4);
    assert_eq!(field_u64(bwd, "final_parked"), 2);

    let park_trap = ok_text(&emu_program("trap_park_flag.s", &["--stats", "--json"]));
    let ts = extract_json_field(&park_trap, "stats");
    assert_eq!(field_u64(ts, "steps"), 0);
    assert_eq!(field_u64(extract_json_field(ts, "ops"), "park"), 0);
    assert_eq!(field_u64(ts, "peak_parked"), 1);
    assert_eq!(field_u64(ts, "final_parked"), 1);
}
