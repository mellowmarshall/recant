struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn pick(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }
}

fn gen_program(rng: &mut Rng, ed27: bool) -> String {
    let qs = if rng.pick(2) == 0 { "secret " } else { "" };
    let qt = if rng.pick(2) == 0 { "secret " } else { "" };
    let qk = if rng.pick(2) == 0 { "secret " } else { "" };
    let qp = if rng.pick(2) == 0 { "secret " } else { "" };
    let wid = if rng.pick(4) == 0 { "u64" } else { "u32" };
    let s_rhs = |r: &mut Rng, v: &str| match r.pick(4) {
        0 => v.to_owned(),
        1 => format!("declassify({v})"),
        2 => format!("({v} ^ 3)"),
        _ => format!("declassify({v} ^ 1)"),
    };
    let mut body = String::new();
    for _ in 0..3 {
        let lhs = if rng.pick(2) == 0 { "s" } else { "t" };
        let rhs = if lhs == "s" { "t" } else { "s" };
        let rv = s_rhs(rng, rhs);
        let stmt = match rng.pick(12) {
            0 => format!("{lhs} += {rv}"),
            1 => format!("{lhs} ^= {rv}"),
            2 => format!("{lhs} <=> {rhs}"),
            3 => format!("{lhs} ^= k[0]"),
            4 => format!("{lhs} <=> k[1]"),
            5 => {
                if ed27 {
                    format!("if ({rv} & 1) == 0 {{ {lhs} += 1 }}")
                } else {
                    format!("if ({rv} & 1) == 0 then {lhs} += 1 fi ({rv} & 1) == 0")
                }
            }
            6 => format!("assert ({rv} & 0) == 0"),
            7 => {
                if wid == "u32" {
                    format!("{lhs} ^= 1 << ({rv} & 3)")
                } else {
                    format!("{lhs} ^= {rv} & 7")
                }
            }
            8 => {
                if wid == "u32" {
                    format!("{lhs} rotl= {rv} & 7")
                } else {
                    format!("{lhs} += 1")
                }
            }
            9 => {
                if wid == "u32" {
                    format!("{lhs} += {rv} / 3")
                } else {
                    format!("{lhs} ^= m[0]")
                }
            }
            10 => {
                if wid == "u32" {
                    format!("{lhs} ^= a[{rv} & 3]")
                } else {
                    format!("{lhs} ^= {rv}")
                }
            }
            _ => {
                if ed27 {
                    format!("cant f(&mut {lhs})")
                } else {
                    format!("call f({lhs})")
                }
            }
        };
        body.push_str("  ");
        body.push_str(&stmt);
        body.push_str(if ed27 { "\n" } else { ";\n" });
    }
    if ed27 {
        format!(
            "edition \"2027\"\n{qs}s: {wid}\n{qt}t: {wid}\n{qk}k: [{wid}; 4]\na: [{wid}; 4]\nfn f({qp}x: &mut {wid}) {{ x += 1 }}\nfn main() {{\n{body}}}\n"
        )
    } else {
        let b = body.trim_end_matches(";\n");
        format!(
            "{qs}{wid} s\n{qt}{wid} t\n{qk}array {wid} k[4]\narray {wid} a[4]\nprocedure f({qp}{wid} x)\n  x += 1\nprocedure main\n{b}\n"
        )
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_differential_fuzz_secret_ed26_and_ed27() {
    let mut rng = Rng(0x2262_cafe_babe_0001);
    let mut accepted = 0usize;
    let mut refused = 0usize;
    for i in 0..300 {
        let src = gen_program(&mut rng, i % 2 == 1);
        let f = Temp::with("sec_fuzz.rc", &src);
        let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
        let got = emitted(f.path());
        if chk.code == Exit::Ok {
            let part = got.unwrap_or_else(|| panic!("false refusal #{i}:\n{src}"));
            let n = native(&part);
            let w = width(&part);
            let mut s = vec![0u32; w];
            s[0] = 5;
            if w > 1 {
                s[1] = 3;
            }
            let c = csv(&s);
            let r = recant(&[
                "run",
                f.path().to_str().expect("path"),
                "--fuel",
                "1024",
                "--budget",
                "1024",
                "--store",
                c.as_str(),
            ]);
            let want_line = r.out.trim_end().to_owned();
            let (code, got_line) = exec(n.bin.path(), &["--store", &c]);
            if r.code == Exit::Ok && want_line.starts_with('[') {
                let parsed: Vec<u32> = want_line
                    .trim_matches(|ch| ch == '[' || ch == ']')
                    .split(',')
                    .filter(|x| !x.trim().is_empty())
                    .map(|x| x.trim().parse().expect("u32"))
                    .collect();
                let want = padded(&Outcome::Ok(parsed.clone()), w).to_string();
                assert_eq!((code, got_line), (Some(0), want), "fuzz #{i}:\n{src}");
                let back_csv = csv(&parsed);
                let want_back = padded(&Outcome::Ok(s), w).to_string();
                assert_eq!(
                    exec(n.bin.path(), &["--backward", "--store", &back_csv]),
                    (Some(0), want_back),
                    "fuzz back #{i}:\n{src}"
                );
            } else {
                assert_eq!(
                    (code, got_line),
                    (Some(3), want_line),
                    "fuzz stop #{i}:\n{src}"
                );
            }
            accepted += 1;
        } else {
            assert_eq!(chk.code, Exit::Diagnostics, "fuzz #{i}:\n{src}");
            assert_eq!(got, None, "wrong acceptance #{i}:\n{src}\n{}", chk.err);
            refused += 1;
        }
    }
    assert!(
        accepted > 40 && refused > 40,
        "accepted={accepted} refused={refused}"
    );
}
