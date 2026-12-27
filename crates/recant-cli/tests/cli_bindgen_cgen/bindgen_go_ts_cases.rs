use super::GoSuite;
use crate::bindgen_fixtures::{
    OPT_CONSTS_SRC, OPT_CONSTS_VECTORS, comp_consts_src, opt_consts_pair,
};
use crate::bindgen_native::native;
use crate::bindgen_vectors::{Dir, bindgen_ok, bindgen_ok_no_tools};
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::process::Command;

pub(super) fn add_types_stops_and_packages(suite: &mut GoSuite) {
    let types = [
        "bool", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "word",
    ];
    let mut src = "edition \"2027\"\n".to_string();
    let mut body = "var s State\n".to_string();
    for (ty, val) in types.iter().zip([
        "true",
        "255",
        "-128",
        "65535",
        "-32768",
        "4294967295",
        "-2147483648",
        "18446744073709551615",
        "-9223372036854775808",
        "4294967295",
    ]) {
        src += &format!("src_{ty}: {ty}\ndst_{ty}: {ty}\na_{ty}: [{ty}; 2]\n");
        body += &format!("s.Src_{ty} = {val}\n");
    }
    src += "fn main() {\n";
    for ty in types {
        src += &format!("dst_{ty} ^= src_{ty}\na_{ty}[1] ^= src_{ty}\n");
    }
    src += "}\n";
    body += "before := s\ncheck(Forward(&s).Ok())\n";
    for ty in types {
        body += &format!("check(s.Dst_{ty} == s.Src_{ty} && s.A_{ty}[1] == s.Src_{ty})\n");
    }
    body += "check(Backward(&s).Ok() && s == before)\n";
    suite.source(&src, &body);
    suite.source(
        "edition \"2027\"\nstruct Tuple287533322C69363429 { x: u32 }\n\
         user: Tuple287533322C69363429\npair: (u32, i64)\nenum Mode { Idle, Add(u32) }\n\
         mode: Mode\nout: u32\ngrid: [[i64; 2]; 2]\n\
         fn main() { user.x += 3; pair.0 += 7; pair.1 -= 1; grid[1][1] -= 1; \
         match mode { Mode::Idle => {}, Mode::Add(x) => { out += x } } }",
        "var s State\ns.Mode.Tag = 1; s.Mode.P0 = 11; s.Grid[0][0] = -9223372036854775808\n\
         before := s\ncheck(Forward(&s).Ok())\n\
         check(s.User.X == 3 && s.Pair.F0 == 7 && s.Pair.F1 == -1 && s.Out == 11)\n\
         check(s.Grid[0][0] == -9223372036854775808 && s.Grid[1][1] == -1)\n\
         check(Backward(&s).Ok() && s == before)",
    );
    suite.source(
        "edition \"2027\"\nstruct Zebra { x: i32 }\nstruct Alpha { item: Zebra }\n\
         struct Beta { Alpha: Alpha }\nitem: Beta\nfn main() { item.Alpha.item.x -= 1 }",
        "var s State\nbefore := s\n\
         check(Forward(&s).Ok() && s.Item.Alpha.Item.X == -1)\n\
         check(Backward(&s).Ok() && s == before)",
    );
    for (s, init) in [
        (
            "edition \"2027\"\nstruct Box { data: [u32; 2] }\nrecord: Box\nx: u32\ngate: u32\n\
             fn main() { x += 1; record.data[0] += 3; assert gate == 0; \
             record.data[1] += 4; x += 2 }",
            "s.X = 9; s.Gate = 1; s.Record.Data = [2]uint32{7, 8}",
        ),
        (
            "array data[2]\nx address\nprocedure main\nx += 1; x <=> data[address]; x += 2",
            "s.X = 9; s.Address = 2; s.Data = [2]uint32{7, 8}",
        ),
    ] {
        suite.source(
            s,
            &format!(
                "for _, run := range []func(*State) Stop{{Forward, Backward}} {{ \
                 var s State; {init}; before := s; \
                 check(run(&s) == StopSAssert); check(s == before) }}"
            ),
        );
    }
    for s in ["x\nprocedure main\nx += 1", "procedure main\nskip"] {
        suite.source(
            s,
            "for _, run := range []func(*State) Stop{Forward, Backward} {\n\
             check(run(nil) == StopSCheck)\n\
             for _, flag := range []uint32{3, 0xffffffff} {\n\
             var s State; s.RecantFlags[len(s.RecantFlags)-1] = flag; before := s\n\
             check(run(&s) == StopSCheck && s == before)\n}\n}\n\
             for i, label := range []string{\"Ok\", \"SAssert\", \"SMem\", \"SHorizon\", \
             \"SParked\", \"SNull\", \"SCheck\"} {\n\
             var err error = Stop(i)\n\
             check(err.Error() == label && Stop(i).Ok() == (i == 0))\n}\n\
             check(Stop(-1).Error() == \"SCheck\" && Stop(99).Error() == \"SCheck\")\n\
             var s State\n\
             check(testing.AllocsPerRun(100, func() { Forward(&s); Backward(&s) }) == 0)\n",
        );
    }
    let lib = Temp::with(
        "go-t2-lib.rc",
        "edition \"2027\"\nstruct Packet { value: i64 }\n\
         fn bump(p: &mut Packet) { p.value += 1 }",
    );
    suite.source(
        &format!(
            "edition \"2027\"\nimport \"{}\" as lib\np: lib::Packet\n\
             fn main() {{ cant lib::bump(&mut p) }}",
            lib.path().file_name().unwrap().to_str().unwrap()
        ),
        "var s State\ns.P.Value = 9223372036854775807\nbefore := s\n\
         check(Forward(&s).Ok() && s.P.Value == -9223372036854775808)\n\
         check(Backward(&s).Ok() && s == before)",
    );
    let out_rc = Temp::with("go-t2-out.rc", "x\nprocedure main\nx += 1");
    for pkg in ["alpha", "beta"] {
        let out_path = suite.root.path().join(pkg).join("kernel.go");
        std::fs::create_dir_all(out_path.parent().unwrap()).unwrap();
        let r = recant(&[
            "bindgen",
            out_rc.path().to_str().unwrap(),
            "--lang",
            "go",
            "--name",
            pkg,
            "--out",
            out_path.to_str().unwrap(),
        ]);
        assert_eq!((r.code, r.out.as_str()), (Exit::Ok, ""), "{r:?}");
        assert!(
            std::fs::read_to_string(&out_path)
                .unwrap()
                .starts_with(&format!("package {pkg}\n"))
        );
    }
    suite.root.write(
        "packages_test.go",
        "package host_test\nimport (\"testing\"; \"host.test/alpha\"; \"host.test/beta\")\n\
         func TestPackages(t *testing.T) {\nvar a alpha.State; var b beta.State\n\
         if !alpha.Forward(&a).Ok() || a.X != 1 || b.X != 0 { t.Fatal(\"alpha\") }\n\
         if !beta.Forward(&b).Ok() || b.X != 1 { t.Fatal(\"beta\") }\n\
         if !alpha.Backward(&a).Ok() || a != (alpha.State{}) { t.Fatal(\"alpha rev\") }\n\
         if !beta.Backward(&b).Ok() || b != (beta.State{}) { t.Fatal(\"beta rev\") }\n}\n",
    );
}

pub(super) fn add_consts_and_tsc(suite: &mut GoSuite) {
    let dir = Dir::new("go-ts-t2-consts");
    let (plain, opt) = opt_consts_pair(&dir, "go", "plain", "kernel", true);
    suite.root.write("plain/plain.go", &plain);
    suite.root.write("kernel/kernel.go", &opt);
    let mut vecs = String::new();
    for v in OPT_CONSTS_VECTORS {
        vecs += &format!(
            "{{ p := plain.State{{X: {}, Y: {}, A: {}}}; \
             o := kernel.State{{X: {}, Y: {}, A: {}}};\n\
             check(plain.Forward(&p).Ok() && kernel.Forward(&o).Ok());\n\
             check(p.X == o.X && p.Y == o.Y && p.A == o.A && o.X == {} && o.Y == {});\n\
             check(plain.Backward(&p).Ok() && kernel.Backward(&o).Ok());\n\
             check(p.X == {} && p.Y == {} && o.X == {} && o.Y == {}) }}\n",
            v[0], v[1], v[2], v[0], v[1], v[2], v[3], v[4], v[0], v[1], v[0], v[1]
        );
    }
    suite.root.write(
        "optconsts_test.go",
        &format!(
            "package host_test\nimport (\"math\"; \"testing\"; \"host.test/kernel\"; \
             \"host.test/plain\")\nfunc TestOptConsts(t *testing.T) {{\n\
             check := func(ok bool) {{ t.Helper(); if !ok {{ t.Fatal(\"opt consts\") }} }}\n\
             check(kernel.KernelRounds == 16 && kernel.KernelLow == math.MinInt8 && \
             kernel.KernelNeg == math.MinInt32)\n\
             check(kernel.KernelWide == math.MaxUint64 && kernel.KernelMost == math.MinInt64 && \
             kernel.KernelOn && !kernel.KernelOff)\n\
             check(kernel.KernelOne == [1]uint32{{7}} && \
             kernel.KernelSbox == [4]uint8{{1, 2, 5, 10}})\n\
             check(string(kernel.KernelTag[:]) == \"OK\" && kernel.KernelForward == 5)\n\
             {vecs}}}\n"
        ),
    );
    let comp_rc = dir.write("comp.rc", &comp_consts_src(true));
    let comp_go = bindgen_ok(&comp_rc, "go", "comp", &["--consts"]);
    suite.root.write("comp/comp.go", &comp_go);
    suite.root.write(
        "comp_test.go",
        "package host_test\nimport (\"math\"; \"testing\"; k \"host.test/comp\")\n\
         func TestCompositeConsts(t *testing.T) {\n\
         check := func(ok bool, n int) { t.Helper(); if !ok { t.Fatalf(\"line %d\", n) } }\n\
         check(k.CompG2 == [2][3]int16{{1, -2, 3}, {-4, 5, -6}}, 1)\n\
         check(k.CompG3 == [2][2][2]uint8{{{1, 2}, {3, 4}}, {{5, 6}, {7, 8}}}, 2)\n\
         check(k.CompOrigin.X == -3 && k.CompOrigin.Y, 3)\n\
         b := k.CompBig\n\
         check(b.A == math.MaxUint32 && b.On && b.W == math.MinInt64 && \
         b.Arr == [2]uint8{9, 8}, 4)\n\
         check(b.P.X == math.MinInt16 && !b.P.Y && b.T.F0 == 255 && b.T.F1, 5)\n\
         check(len(k.CompPts) == 2 && k.CompPts[0].X == 1 && k.CompPts[0].Y && \
         k.CompPts[1].X == -2 && !k.CompPts[1].Y, 6)\n\
         check(k.CompT.F0 == 7 && k.CompT.F1 == -9 && k.CompT.F2, 7)\n\
         check(k.CompPairs[0].F0 == 1 && k.CompPairs[0].F1 == -1 && \
         k.CompPairs[1].F0 == 2 && k.CompPairs[1].F1 == -2, 8)\n\
         check(k.CompOne == [1][1]uint32{{42}}, 9)\n\
         check(k.CompForward == [2][1]uint64{{math.MaxUint64}, {0}}, 10)\n\
         check(k.CompC == 1 && k.CompCs == [3]uint32{0, 2, 1}, 11)\n\
         check(len(k.CompTagged) == 1 && k.CompTagged[0].C == 2 && k.CompTagged[0].N == 9, 12)\n\
         var s k.State\n\
         check(k.Forward(&s).Ok() && s.X == 1 && k.Backward(&s).Ok() && s.X == 0, 13)\n}\n",
    );
    let ts_dir = Dir::new("ts-t2-tsc");
    ts_dir.write("package.json", "{\"type\":\"module\"}");
    let comp_ts = ts_dir.write(
        "comp.ts",
        &bindgen_ok(&comp_rc, "ts", "comp", &["--consts"]),
    );
    let opt_rc = dir.write("opt.rc", OPT_CONSTS_SRC);
    let opt_ts = ts_dir.write(
        "opt.ts",
        &bindgen_ok_no_tools(&opt_rc, "ts", "optk", &["--opt", "--consts"]),
    );
    let retag_ts = ts_dir.write(
        "retag.ts",
        &bindgen_ok(
            &examples_dir().join("../ed2027/retag_fsm.rc"),
            "ts",
            "retag",
            &[],
        ),
    );
    if Command::new("tsc")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        native(
            Command::new("tsc")
                .args([
                    "--noEmit", "--strict", "--target", "es2022", "--module", "nodenext",
                ])
                .args([&comp_ts, &opt_ts, &retag_ts]),
        );
    }
}
