use super::*;

#[test]
fn toggles_seconds_saturates_on_reversed_timestamps() {
    let mut t = Toggles {
        time: (200, 100),
        timescale_s: 1e-9,
        ..Default::default()
    };
    assert_eq!(t.seconds(), 0.0);
    t.time = (100, 250);
    assert!((t.seconds() - 150e-9).abs() < 1e-18);
}

#[test]
fn streaming_body_counts_1char_2char_3char_ids_and_reports_errors() {
    let sample = concat!(
        "$timescale 1ps $end $scope module tb $end $var wire 1 ! clk $end\n",
        "$scope module dut $end $var wire 1 ! clk $end $var wire 2 !\" bus $end\n",
        "$var reg 1 abc flag $end $var wire 1 ~ VDD $end\n",
        "$scope module sub $end $var wire 1 ! clk_alias $end $upscope $end\n",
        "$upscope $end $upscope $end $enddefinitions $end #10\n",
        "$dumpvars 0! b00 !\" 0abc 1~ $end\n",
        "$comment\nmulti line comment\n$end\n",
        "#20 1! b1\n!\" 1abc 0~ r1.5 !\n#30 0! bx !\" xabc\n",
        "#40 1! b10 !\" 1abc\n#50 b01 !\" 0abc\n",
    );
    let t = count(sample.as_bytes(), &["tb", "dut"], &|n| n == "clk").expect("vcd count");
    assert_eq!(t.timescale_s, 1e-12);
    assert_eq!(t.time, (10, 50));
    assert_eq!((t.clock_nets, t.clock_toggles), (1, 3));
    assert_eq!(t.clock_by_net.get("clk"), Some(&3));
    assert_eq!((t.data_nets, t.data_toggles), (3, 5));

    let bad_id = "$enddefinitions $end\n#0\n0?\n";
    let err = count(bad_id.as_bytes(), &[], &|_| false).expect_err("unknown id");
    assert!(err.contains("unknown VCD id"), "{err}");

    let bad_vec = "$var wire 2 ! a $end\n$enddefinitions $end\n#0\nb10\n";
    let err = count(bad_vec.as_bytes(), &[], &|_| false).expect_err("eof in vector");
    assert!(err.contains("a vector change"), "{err}");

    let bad_comment = "$enddefinitions $end\n$comment open\n";
    let err = count(bad_comment.as_bytes(), &[], &|_| false).expect_err("eof in comment");
    assert!(err.contains("$comment"), "{err}");
}

#[test]
fn streaming_body_handles_crlf_tail_splits_4char_ids_and_edge_errors() {
    let sample = concat!(
        "$timescale 1ns $end\r\n",
        "$scope module dut $end\r\n",
        "$var wire 2 !\" bus $end\r\n",
        "$var wire 1 xyz one $end\r\n",
        "$var wire 1 abcd wide_id $end\r\n",
        "$upscope $end\r\n",
        "$enddefinitions $end #0 b01\r\n",
        "!\" 0xyz 0abcd\r\n",
        "#10\r\n",
        "b10\r\n",
        "!\" 1xyz 1abcd r2.5\r\n",
        "!\"\r\n",
        "#20 b00 !\" b10 xyz 0abcd\r\n",
    );
    let t = count(sample.as_bytes(), &["dut"], &|_| false).expect("crlf vcd");
    assert_eq!(t.timescale_s, 1e-9);
    assert_eq!(t.time, (0, 20));
    assert_eq!(t.data_nets, 4);
    assert_eq!(t.data_toggles, 7);

    let bad_real = "$enddefinitions $end\r\n#0\r\nr1.5\r\n";
    let err = count(bad_real.as_bytes(), &[], &|_| false).expect_err("eof in real");
    assert!(err.contains("a real or string change"), "{err}");

    let bad_tail_str = "$enddefinitions $end sfoo\r\n";
    let err = count(bad_tail_str.as_bytes(), &[], &|_| false).expect_err("eof in tail string");
    assert!(err.contains("a real or string change"), "{err}");

    let empty_id = "$enddefinitions $end\r\n#0\r\n0\r\n";
    let err = count(empty_id.as_bytes(), &[], &|_| false).expect_err("empty scalar id");
    assert!(err.contains("unknown VCD id \"\""), "{err}");
}
