#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_64_bit_record_array_fields_with_mir_and_run_parity() {
    let ed26_mixed = "struct T { u32 tag, u64 a, array u64 d[4], array u32 e[2], array i64 s[3] }
struct O { u64 head, struct T t, array u64 tail[2] }
struct O o
u64 w
i64 q
x
procedure bump(struct T r, idx)
  r.a ^= r.d[idx];
  r.d[idx] ^= r.a;
  r.s[1] -= 5;
  r.e[0] += r.tag
procedure main
  call bump(o.t, x);
  w ^= o.t.d[2];
  w <=> o.t.d[x];
  o.tail[1] += w;
  q ^= o.t.s[2];
  o.t.d[0] += o.head
";
    let ed27_rec = "edition \"2027\"
struct T { a: u64, d: [u64; 4], s: [i64; 2], n: u32 }
v: T
w: u64
q: i64
i: u32
fn main() {
  v.d[0] += v.a
  v.d[i] ^= 0x1_0000_0005
  w ^= v.d[i]
  w <=> v.d[2]
  v.s[1] -= q
  q ^= v.s[0]
  v.n += 3
}
";
    let clash_ok = "struct T { u64 a, array u64 d[2] }
struct T v
v__d__lo
v__d__hi
procedure main
  v.a += 1;
  v.d[0] += 3;
  v.d[1] ^= 5;
  v__d__lo += 7;
  v__d__hi += 9
";
    for (src, expect_globals, msize, gvals, mvals) in [
        (
            ed26_mixed,
            &[
                "o__head__lo",
                "o__head__hi",
                "o__t__tag",
                "o__t__a__lo",
                "o__t__a__hi",
                "w__lo",
                "w__hi",
                "q__lo",
                "q__hi",
                "x",
            ][..],
            20,
            "1,2,3,4,5,6,7,8,9,1",
            "11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30",
        ),
        (
            ed27_rec,
            &[
                "v__a__lo", "v__a__hi", "v__n", "w__lo", "w__hi", "q__lo", "q__hi", "i",
            ][..],
            12,
            "1,2,3,4,5,6,7,1",
            "9,10,11,12,13,14,15,16,17,18,19,20",
        ),
        (
            clash_ok,
            &["v__a__lo", "v__a__hi", "v__d__lo", "v__d__hi"][..],
            4,
            "1,2,3,4",
            "5,6,7,8",
        ),
    ] {
        let f = Temp::with("wide_rec_arr.rc", src);
        let check = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(check.code, Exit::Ok, "{src}: {check:?}");
        let mir_vars = vars(f.path());
        assert_eq!(&mir_vars[..expect_globals.len()], expect_globals, "{src}");
        let nvars = mir_vars.len();
        let part = emitted(f.path()).expect("stage 1 accepts 64-bit record array field");
        assert!(
            part.contains(&format!("#define RC_NVARS ((size_t){nvars})")),
            "{part}"
        );
        assert!(
            part.contains(&format!("#define RC_MSIZE ((size_t){msize})")),
            "{part}"
        );
        let temps = vec!["0"; nvars - expect_globals.len()].join(",");
        let store = if temps.is_empty() {
            format!("{gvals},{mvals}")
        } else {
            format!("{gvals},{temps},{mvals}")
        };
        let n = native(&part);
        let want = rust_run(f.path(), &["--store", &store]);
        assert_eq!(want.code, Exit::Ok, "{src}: {want:?}");
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), want.out.trim_end().to_owned()), "{src}");
        let end = got.1.trim_matches(['[', ']']).replace(" m [", ",");
        let end = end.replace(']', "").replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        let rust = rust_run(f.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back,
            (Some(0), rust.out.trim_end().to_owned()),
            "{src} back"
        );
        let start = back.1.trim_matches(['[', ']']).replace(" m [", ",");
        assert_eq!(start.replace(']', "").replace(", ", ","), store, "{src} rt");
    }
    for (src, at_opt) in [
        (
            "struct T { array u64 d[@0] }\nstruct T v\nprocedure main\n  v.d[0] += 1\n",
            true,
        ),
        (
            "struct T { array u64 d[0x80000000] }\nstruct T @v\nprocedure main\n  v.d[0] += 1\n",
            true,
        ),
        (
            "struct T { array u64 d[0x7FFFFFFF] }\nstruct O { struct T a, struct T b }\nstruct O @v\nprocedure main\n  v.a.d[0] += 1\n",
            true,
        ),
        (
            "struct T { array u64 d[4] }\nstruct T v\nu64 x\nprocedure p(array u64 s[2])\n  s[0] += 1\nprocedure main\n  call p(@v.d[0..2]);\n  x += 1\n",
            false,
        ),
        (
            "edition \"2027\"\nstruct T { d: [u64; 2] }\nconst R: T = @T { d: [1, 2] }\nx: u32\nfn main() { x += 1 }\n",
            false,
        ),
        (
            "edition \"2027\"\nstruct T { d: [u64; 2] }\nconst fn f(r: T) -> u64 { @r.d[0] }\nx: u32\nfn main() { x += 1 }\n",
            false,
        ),
    ] {
        let (clean, at) = marked(src);
        let f = Temp::with("wide_rec_arr_bad.rc", &clean);
        let got = refused_at(&clean);
        if at_opt {
            assert_eq!(first_diagnostic(&clean), Some(at), "check: {clean}");
            assert_eq!(got, Some(at), "stage1: {clean}");
        } else {
            assert!(emitted(f.path()).is_none(), "expected refusal: {clean}");
            assert!(got.is_some(), "expected refused offset: {clean}");
        }
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_prints_64_bit_forms_that_read_back_to_the_same_rmir() {
    for src in [ARRAYS, RECORDS] {
        let file = Temp::with("wide.rc", src);
        let o = run(stage1(Main::Print), file.path());
        assert_eq!(o.status.code(), Some(0), "{o:?}");
        let text = String::from_utf8(o.stdout).expect("utf-8");
        let out = Temp::with("printed.rc", &text);
        let again = run(stage1(Main::Print), out.path());
        assert_eq!(String::from_utf8_lossy(&again.stdout), text);
        let (a, b) = (
            recant(&["mir".as_ref(), file.path().as_os_str()]),
            recant(&["mir".as_ref(), out.path().as_os_str()]),
        );
        assert_eq!((a.code, &a.out), (Exit::Ok, &b.out), "{a:?} {b:?}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_exact_wide_record_name_collisions() {
    let long_f = "f".repeat(120);
    for case in [
        "struct T { u64 a }\nstruct T @v\nx\nprocedure p(v__a__hi)\n  v__a__hi += 1\nprocedure main\n  call p(x)\n".into(),
        "struct T { u64 a }\nstruct T @v\nu64 e\nprocedure p(u64 v__a__lo)\n  v__a__lo += 1\nprocedure main\n  call p(e)\n".into(),
        "struct I { u64 a }\nstruct O { struct I s }\nstruct O @o\no__s__a__lo\nprocedure main\n  o.s.a += 1\n".into(),
        "struct I { u64 a }\nstruct O { struct I s }\nstruct O @o\no__s__a__hi\nprocedure main\n  o.s.a += 1\n".into(),
        "v__a__lo\nstruct T { u64 a }\nstruct T @v\nprocedure main\n  v.a += 1\n".into(),
        "struct T { u64 a }\nstruct T @v\narray v__a__lo[2]\nprocedure main\n  v.a += 1\n".into(),
        "struct U { u32 x }\nstruct T { u64 a }\nstruct T @v\nstruct U v__a__lo\nprocedure main\n  v.a += 1\n".into(),
        "struct I { u64 c }\nstruct O { struct I a__b }\nstruct O @v\nv__a__b__c__lo\nprocedure main\n  v.a__b.c += 1\n".into(),
        "struct I { u64 b__c }\nstruct O { struct I a }\nstruct O @v\nv__a__b__c__lo\nprocedure main\n  v.a.b__c += 1\n".into(),
        "struct A { u64 x }\nstruct B { struct A b }\nstruct C { struct B c }\nstruct D { struct C d }\nstruct D @v\nv__d__c__b__x__lo\nprocedure main\n  v.d.c.b.x += 1\n".into(),
        format!("struct T {{ u64 {long_f} }}\nstruct T @v\nv__{long_f}__lo\nprocedure main\n  v.{long_f} += 1\n"),
        "edition \"2027\"\nstruct T { a: u64 }\n@v: T\nv__a__lo: u32\nfn main() { v.a += 1 }\n".into(),
        "struct T { i64 a }\nstruct T @v\nv__a__hi\nprocedure main\n  v.a += 1\n".into(),
    ] {
        let (src, at) = marked(&case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage1: {src}");
    }
    for (src, store) in [
        (
            "struct T { u64 a }\nstruct T v\nfoo__lo\nfoo__hi\nprocedure main\n  v.a += 7;\n  foo__lo += 3;\n  foo__hi ^= 5\n",
            "1,2,10,20",
        ),
        (
            "struct T { u64 a }\nstruct T v\nv__b__lo\nprocedure main\n  v.a += 9;\n  v__b__lo += 4\n",
            "3,0,5",
        ),
        (
            "struct I { u64 a }\nstruct O { struct I s }\nstruct O o\no__a__lo\no__s__lo\nprocedure main\n  o.s.a += 11;\n  o__a__lo += 2;\n  o__s__lo += 6\n",
            "1,0,3,4",
        ),
        (
            "struct T { u32 a, u64 b }\nstruct T v\nv__a__lo\nprocedure main\n  v.a += 2;\n  v.b += 8;\n  v__a__lo += 9\n",
            "1,2,3,4",
        ),
        (
            "struct T { u64 a }\nstruct T v\nu64 v__a\nprocedure main\n  v.a += 5;\n  v__a += 13\n",
            "1,2,3,4",
        ),
        (
            "struct T { u64 a }\nstruct T v\nx\nprocedure p(foo__lo)\n  foo__lo += 17\nprocedure main\n  v.a += 1;\n  call p(x)\n",
            "2,0,3",
        ),
        (
            "struct T { u64 a }\nstruct T v\nx__a__lo\nprocedure p(struct T x)\n  x.a += 19\nprocedure main\n  call p(v);\n  x__a__lo += 23\n",
            "1,0,2",
        ),
        (
            "edition \"2027\"\nstruct T { a: u64 }\nv: T\nfoo__lo: u32\nfn main() {\n  v.a += 29\n  foo__lo += 31\n}\n",
            "4,0,5",
        ),
    ] {
        let f = Temp::with("wide_ok.rc", src);
        let r = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(r.code, Exit::Ok, "{src}: {r:?}");
        let part = emitted(f.path()).expect("stage 1 accepts unrelated __lo/__hi");
        let n = native(&part);
        let path = f.path().to_str().expect("path");
        let got = exec(n.bin.path(), &["--store", store]);
        assert_eq!(
            got,
            (
                Some(0),
                crate::selfhost_consts::rust_run(path, store, false)
            ),
            "{src}"
        );
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back,
            (Some(0), crate::selfhost_consts::rust_run(path, &end, true)),
            "{src} back {end}"
        );
    }
    for src in [
        "struct I { u64 c }\nstruct O { struct I a__b }\nstruct O v\nv__a__b__lo\nprocedure main\n  v.a__b.c += 1\n".into(),
        "struct A { u64 x }\nstruct B { struct A b }\nstruct C { struct B c }\nstruct D { struct C d }\nstruct D v\nv__d__c__b__y__lo\nprocedure main\n  v.d.c.b.x += 1\n".into(),
        format!("struct T {{ u64 {long_f} }}\nstruct T v\nv__{long_f}x__lo\nprocedure main\n  v.{long_f} += 1\n"),
        "struct T { u64 a }\nstruct T v\nv__a__xlo\nprocedure main\n  v.a += 1\n".into(),
    ] {
        let f = Temp::with("wide_edge_ok.rc", &src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}
