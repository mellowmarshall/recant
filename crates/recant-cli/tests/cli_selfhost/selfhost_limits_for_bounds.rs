#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_ed2026_untyped_for_bound_rules() {
    for src in [
        "x\nprocedure main\n  for i = 0 | (-1 ^ 255 + 65536 < 3)..4 do x += i rof\n",
        "x\nprocedure main\n  for i = 0 | (1 <$ 200 >>$ 200)..4 do x += i rof\n",
        "x\nprocedure main\n  for i = 0 to 1 << (2 < 3) do x += i rof\n",
        "x\nprocedure main\n  for i = -1 to 4 do x += i rof\n",
    ] {
        let f = Temp::with("ed26_bad_bound.rc", src);
        let r = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(r.code, Exit::Diagnostics, "{src}: {r:?}");
        assert!(emitted(f.path()).is_none(), "wrongly accepted: {src}");
    }
    for src in [
        "x\nprocedure main\n  for i = 0 | (-1 ^ 255 + 65536 < 3) to 4 do x += i rof\n",
        "x\nprocedure main\n  for i = 0 | (1 <$ 200 >>$ 200) to 4 do x += i rof\n",
        "x\nprocedure main\n  for i = 0 to 4 / (2 < 3) do x += i rof\n",
    ] {
        let f = Temp::with("ed26_ok_bound.rc", src);
        let r = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(r.code, Exit::Ok, "{src}: {r:?}");
        let part = emitted(f.path()).expect("stage 1 must accept");
        let n = crate::selfhost_emit::native(&part);
        let path = f.path().to_str().expect("path");
        let got = crate::selfhost_emit::exec(n.bin.path(), &["--store", "0,0"]);
        assert_eq!(
            got,
            (
                Some(0),
                crate::selfhost_consts::rust_run(path, "0,0", false)
            ),
            "{src}"
        );
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = crate::selfhost_emit::exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back,
            (Some(0), crate::selfhost_consts::rust_run(path, &end, true)),
            "{src} back {end}"
        );
    }
}
