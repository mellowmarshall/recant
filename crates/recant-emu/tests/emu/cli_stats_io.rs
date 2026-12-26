use crate::cli_harness::{
    assert_stats_match_trace, emu_program, emu_stdin, extract_json_field, field_u64, ok_text,
    trace_events,
};

#[test]
fn stats_io_horizons_return_traps_and_backward_branch_steps() {
    let out = emu_program(
        "op_out_commit.s",
        &["--round-trip", "--stats", "--trace", "--trace-limit", "2"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("... (trace truncated at 2 of 8 events)\n"),
        "{text}"
    );
    assert!(
        text.contains("failed: backward run stopped with THorizon after 1 of 5 steps"),
        "{text}"
    );
    assert!(text.contains("stats (forward):"), "{text}");
    assert!(text.contains("stats (backward):"), "{text}");

    let rt_out = emu_program("op_out_commit.s", &["--round-trip", "--stats", "--json"]);
    assert_eq!(rt_out.status.code(), Some(1));
    let j = String::from_utf8(rt_out.stdout).unwrap();
    let s = extract_json_field(&j, "stats");
    let fwd = extract_json_field(s, "forward");
    let bwd = extract_json_field(s, "backward");
    assert_eq!(field_u64(fwd, "steps"), 5);
    assert_eq!(field_u64(fwd, "output_words"), 2);
    assert_eq!(field_u64(bwd, "steps"), 1);
    assert_eq!(field_u64(bwd, "output_words"), 0);
    assert_eq!(field_u64(extract_json_field(bwd, "ops"), "io"), 0);

    let tin = ok_text(&emu_program(
        "op_in_exch.s",
        &["--input", "", "--stats", "--json"],
    ));
    let ts = extract_json_field(&tin, "stats");
    assert_eq!(extract_json_field(&tin, "trap"), "\"TIn\"");
    assert_eq!(field_u64(ts, "steps"), 0);
    assert_eq!(field_u64(extract_json_field(ts, "ops"), "io"), 0);
    assert_eq!(field_u64(ts, "output_words"), 0);

    let bwd_horizon = "\
.pc 2
.dir bwd
        ADDI r1, 7
        OUT_COMMIT r1
        HALT
";
    let bh = ok_text(&emu_stdin(
        &["--round-trip", "--stats", "--trace", "--json"],
        bwd_horizon,
    ));
    assert_eq!(extract_json_field(&bh, "restored"), "true");
    assert_eq!(
        extract_json_field(extract_json_field(&bh, "forward"), "trap"),
        "\"THorizon\""
    );
    let bhs = extract_json_field(&bh, "stats");
    assert_eq!(field_u64(extract_json_field(bhs, "forward"), "steps"), 0);
    assert_eq!(
        field_u64(extract_json_field(bhs, "forward"), "output_words"),
        0
    );
    assert_eq!(field_u64(extract_json_field(bhs, "backward"), "steps"), 0);

    let bwd_loop = "\
.pc 5
.dir bwd
.reg r2, 15
        ADDI r1, 5
top:    CBNZ r2, back
        ADD  r2, r1
        ADDI r1, -1
back:   BNZ  r1, top
        HALT
";
    let bl_plain = ok_text(&emu_stdin(&["--stats", "--json"], bwd_loop));
    let bl_traced = ok_text(&emu_stdin(&["--stats", "--trace", "--json"], bwd_loop));
    let bl_stats = extract_json_field(&bl_plain, "stats");
    assert_eq!(bl_stats, extract_json_field(&bl_traced, "stats"));
    assert_eq!(field_u64(bl_stats, "steps"), 21);
    assert_eq!(field_u64(extract_json_field(bl_stats, "ops"), "branch"), 10);
    assert_stats_match_trace(&bl_traced, "B", bl_stats);

    let j4 = ok_text(&emu_stdin(
        &["--stats", "--json", "--reg", "r1=9"],
        "OUT_COMMIT r1\nOUT_COMMIT r1\nHALT\n",
    ));
    assert_eq!(
        field_u64(extract_json_field(&j4, "stats"), "output_words"),
        2
    );
}

#[test]
fn stats_traps_invalid_addresses_and_step_limits() {
    let mem_trap_after_write = "\
.mem 4
.reg r1, 1
.reg r2, 10
.reg r3, -1
        EXCH r2, [r1]
        EXCH r2, [r3]
        HALT
";
    let j = ok_text(&emu_stdin(&["--stats", "--json"], mem_trap_after_write));
    assert_eq!(extract_json_field(&j, "trap"), "\"TMem\"");
    let s = extract_json_field(&j, "stats");
    assert_eq!(field_u64(s, "steps"), 1);
    assert_eq!(field_u64(extract_json_field(s, "ops"), "memory"), 1);
    assert_eq!(field_u64(s, "mem_touched"), 1);

    for prog in [
        "trap_mem_exch.s",
        "trap_alias_exch.s",
        "trap_reg.s",
        "trap_reg_parks.s",
        "trap_come_bwd.s",
        "trap_decode.s",
        "trap_pc.s",
        "trap_zero_bwd.s",
        "trap_park_bwd.s",
    ] {
        let full = ok_text(&emu_program(prog, &["--stats", "--trace", "--json"]));
        let stats_only = ok_text(&emu_program(prog, &["--stats", "--json"]));
        assert_eq!(
            extract_json_field(&stats_only, "stats"),
            extract_json_field(&full, "stats"),
            "{prog}"
        );
        let dir = if extract_json_field(&full, "dir") == "\"fwd\"" {
            "F"
        } else {
            "B"
        };
        assert_stats_match_trace(&full, dir, extract_json_field(&full, "stats"));
    }

    let zero = ok_text(&emu_stdin(
        &[
            "--steps",
            "0",
            "--stats",
            "--trace",
            "--trace-limit",
            "1",
            "--json",
        ],
        ".park r1, 1\nADDI r2, 1\nHALT\n",
    ));
    assert_eq!(extract_json_field(&zero, "steps"), "0");
    assert_eq!(extract_json_field(&zero, "trace"), "[]");
    assert_eq!(extract_json_field(&zero, "trace_truncated"), "false");
    let zs = extract_json_field(&zero, "stats");
    assert_eq!(field_u64(zs, "peak_parked"), 1);
    assert_eq!(field_u64(zs, "final_parked"), 1);

    let lim = emu_program(
        "ex_loop.s",
        &[
            "--round-trip",
            "--steps",
            "5",
            "--stats",
            "--trace",
            "--trace-limit",
            "3",
        ],
    );
    assert_eq!(lim.status.code(), Some(1));
    let lim_text = String::from_utf8(lim.stdout).unwrap();
    assert!(
        lim_text.contains("... (trace truncated at 3 of 5 events)\n"),
        "{lim_text}"
    );
    assert!(lim_text.contains("backward run not run"), "{lim_text}");
    assert!(!lim_text.contains("stats (backward):"), "{lim_text}");
}

#[test]
fn trace_limit_shared_across_round_trip_turn_boundaries() {
    let full_json = ok_text(&emu_program(
        "ex_loop.s",
        &["--round-trip", "--stats", "--trace", "--json"],
    ));
    let stats_only_json = ok_text(&emu_program(
        "ex_loop.s",
        &["--round-trip", "--stats", "--json"],
    ));
    assert_eq!(
        extract_json_field(&stats_only_json, "stats"),
        extract_json_field(&full_json, "stats")
    );
    let all_events = trace_events(extract_json_field(&full_json, "trace"));
    assert_eq!(all_events.len(), 43);

    for limit in [1usize, 10, 21, 22, 23, 42, 43, 50] {
        let lim_str = limit.to_string();
        let j = ok_text(&emu_program(
            "ex_loop.s",
            &[
                "--round-trip",
                "--stats",
                "--trace",
                "--trace-limit",
                &lim_str,
                "--json",
            ],
        ));
        let kept = trace_events(extract_json_field(&j, "trace"));
        let expected_kept = limit.min(43);
        assert_eq!(kept.len(), expected_kept, "limit={limit}");
        assert_eq!(kept, &all_events[..expected_kept], "limit={limit}");
        let truncated = limit < 43;
        assert_eq!(
            extract_json_field(&j, "trace_truncated"),
            if truncated { "true" } else { "false" },
            "limit={limit}"
        );
        assert_eq!(
            extract_json_field(&j, "stats"),
            extract_json_field(&full_json, "stats"),
            "limit={limit}"
        );

        let text = ok_text(&emu_program(
            "ex_loop.s",
            &["--round-trip", "--trace", "--trace-limit", &lim_str],
        ));
        if truncated {
            let notice = format!("... (trace truncated at {limit} of 43 events)\n");
            assert!(text.contains(&notice), "limit={limit}\n{text}");
        } else {
            assert!(!text.contains("trace truncated"), "limit={limit}\n{text}");
        }
    }
}

#[test]
fn checked_in_programs_stats_match_full_trace() {
    for prog in [
        "ex_call.s",
        "ex_loop.s",
        "ex_nest.s",
        "op_exch.s",
        "op_mxor.s",
        "op_park.s",
        "op_parkz.s",
        "op_wake.s",
        "op_wakez.s",
        "op_in_exch.s",
        "op_out_commit.s",
        "op_burn.s",
        "op_swapbr.s",
        "op_cswap.s",
        "op_rotl.s",
        "op_rotr.s",
        "op_sltux.s",
        "op_mac.s",
    ] {
        let full = ok_text(&emu_program(prog, &["--stats", "--trace", "--json"]));
        let stats_only = ok_text(&emu_program(prog, &["--stats", "--json"]));
        let capped = ok_text(&emu_program(
            prog,
            &["--stats", "--trace", "--trace-limit", "2", "--json"],
        ));
        let s = extract_json_field(&full, "stats");
        assert_eq!(extract_json_field(&stats_only, "stats"), s, "{prog}");
        assert_eq!(extract_json_field(&capped, "stats"), s, "{prog}");
        let dir = if extract_json_field(&full, "dir") == "\"fwd\"" {
            "F"
        } else {
            "B"
        };
        assert_stats_match_trace(&full, dir, s);

        let rt_full = emu_program(prog, &["--round-trip", "--stats", "--trace", "--json"]);
        let rt_only = emu_program(prog, &["--round-trip", "--stats", "--json"]);
        assert_eq!(rt_full.status.code(), rt_only.status.code(), "{prog}");
        let rt_full_s = String::from_utf8(rt_full.stdout).unwrap();
        let rt_only_s = String::from_utf8(rt_only.stdout).unwrap();
        assert_eq!(
            extract_json_field(&rt_only_s, "stats"),
            extract_json_field(&rt_full_s, "stats"),
            "rt {prog}"
        );
        let rt_stats = extract_json_field(&rt_full_s, "stats");
        let fwd_dir = extract_json_field(extract_json_field(&rt_full_s, "forward"), "dir");
        let fwd_letter = fwd_dir.trim_matches('"');
        assert_stats_match_trace(
            &rt_full_s,
            fwd_letter,
            extract_json_field(rt_stats, "forward"),
        );
        let bwd_obj = extract_json_field(&rt_full_s, "backward");
        if bwd_obj != "null" {
            let bwd_letter = extract_json_field(bwd_obj, "dir").trim_matches('"');
            assert_stats_match_trace(
                &rt_full_s,
                bwd_letter,
                extract_json_field(rt_stats, "backward"),
            );
        }
    }
}
