const RECORD_CALLS: &[Case] = &[
    (
        "cfn typed R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("R.a", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn untyped R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("R.a", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn runtime R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ x += f() }}\n",
                plus_from("R.a", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn assert R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst assert f() == {}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("R.a", n),
                n + 1
            )
        },
        992,
        1000,
    ),
    (
        "cfn callee R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn g() -> u32 {{ {} }}\nconst fn f() -> u32 {{ g() }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("R.a", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn let p=R p.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("p.a", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn X+R.a",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_to("R.a", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn R.i.b+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("R.i.b", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn let p=R p.i.b+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("p.i.b", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn 3*R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("R.a + R.a + R.a", n)
            )
        },
        990,
        1000,
    ),
    (
        "cfn dead if R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ if false {{ return {} }}\n return 0 }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("R.a", n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn dead if p.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n if false {{ return {} }}\n return 0 }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("p.a", n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn uncalled R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("R.a", n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn uncalled R.i.b+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("R.i.b", n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn uncalled let p.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("p.a", n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn uncalled let p.i.b+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let p: P = R\n {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("p.i.b", n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn uncalled param p.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f(p: P) -> u32 {{ {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("p.a", n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn uncalled param p.i.b+X",
        |n| {
            format!(
                "{REC_HDR}const fn f(p: P) -> u32 {{ {} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("p.i.b", n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn called tail if R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let c: bool = true\n if c {{ {} }} else {{ 0 }} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("R.a", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn uncalled tail if R.a+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let c: bool = true\n if c {{ {} }} else {{ 0 }} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("R.a", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn called tail if R.i.b+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let c: bool = true\n if c {{ {} }} else {{ 0 }} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus_from("R.i.b", n)
            )
        },
        992,
        1000,
    ),
    (
        "cfn uncalled tail if R.i.b+X",
        |n| {
            format!(
                "{REC_HDR}const fn f() -> u32 {{ let c: bool = true\n if c {{ {} }} else {{ 0 }} }}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus_from("R.i.b", n)
            )
        },
        992,
        1000,
    ),
];
