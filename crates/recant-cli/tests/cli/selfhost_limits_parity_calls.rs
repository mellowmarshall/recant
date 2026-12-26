const CALLS: &[Case] = &[
    (
        "cfn uncalled",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ skip }}\n",
                plus(n)
            )
        },
        995,
        1001,
    ),
    (
        "cfn untyped C=f()",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ {} }}\nconst C = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        995,
        1001,
    ),
    (
        "cfn typed C:u32=f()",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ {} }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        995,
        1001,
    ),
    (
        "cfn untyped f<-g",
        |n| {
            format!(
                "{E}const fn g() -> u32 {{ {} }}\nconst fn f() -> u32 {{ g() }}\nconst C = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1000,
    ),
    (
        "cfn typed f<-g",
        |n| {
            format!(
                "{E}const fn g() -> u32 {{ {} }}\nconst fn f() -> u32 {{ g() }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1000,
    ),
    (
        "cfn typed f<-g<-h",
        |n| {
            format!(
                "{E}const fn h() -> u32 {{ {} }}\nconst fn g() -> u32 {{ h() }}\nconst fn f() -> u32 {{ g() }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        992,
        999,
    ),
    (
        "cfn runtime x+=f()",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ x += f() }}\n",
                plus(n)
            )
        },
        995,
        1001,
    ),
    (
        "cfn runtime x+=f<-g",
        |n| {
            format!(
                "{E}const fn g() -> u32 {{ {} }}\nconst fn f() -> u32 {{ g() }}\nx: u32\nfn main() {{ x += f() }}\n",
                plus(n)
            )
        },
        994,
        1000,
    ),
    (
        "cfn const assert f()",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ {} }}\nconst assert f() == {}\nx: u32\nfn main() {{ x += 1 }}\n",
                plus(n),
                n + 1
            )
        },
        994,
        1000,
    ),
    (
        "cfn let a=e",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let a: u32 = {}\n a }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1000,
    ),
    (
        "cfn tail if(true)",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ if b {{ {} }} else {{ 0 }} }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1000,
    ),
    (
        "cfn tail if(false)",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ if b {{ {} }} else {{ 0 }} }}\nconst C: u32 = f(false)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn tail if-elif-else",
        |n| {
            format!(
                "{E}const fn f(a: u32) -> u32 {{ if a == 1 {{ 0 }} else if a == 2 {{ {} }} else {{ 1 }} }}\nconst C: u32 = f(2)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        993,
        999,
    ),
    (
        "cfn tail if inside if",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ if b {{ if b {{ {} }} else {{ 0 }} }} else {{ 0 }} }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        993,
        999,
    ),
    (
        "cfn multi-let in tail if",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ if b {{ let a: u32 = 1\n let c: u32 = 2\n a + c + {} }} else {{ 0 }} }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        992,
        999,
    ),
    (
        "cfn if ret/ret",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ if b {{ return {} }} else {{ return 0 }} }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1000,
    ),
    (
        "cfn if; 0",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ if b {{ {} }} else {{ 0 }}\n 0 }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1000,
    ),
    (
        "cfn let=if(false)",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ let a: u32 = if b {{ {} }} else {{ 0 }}\n a }}\nconst C: u32 = f(false)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1001,
    ),
    (
        "cfn rec f(3)",
        |n| {
            format!(
                "{E}const fn f(n: u32) -> u32 {{ if n == 0 {{ {} }} else {{ f(n - 1) }} }}\nconst C: u32 = f(3)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        988,
        995,
    ),
    (
        "cfn f(arg=e)",
        |n| {
            format!(
                "{E}const fn f(a: u32) -> u32 {{ a }}\nconst C: u32 = f({})\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        994,
        1000,
    ),
    (
        "cfn f(1)+e",
        |n| {
            format!(
                "{E}const fn f(a: u32) -> u32 {{ a }}\nconst C: u32 = f(1) + {}\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        993,
        999,
    ),
    (
        "cfn g(e) in f",
        |n| {
            format!(
                "{E}const fn g(a: u32) -> u32 {{ a }}\nconst fn f() -> u32 {{ g({}) }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        993,
        1000,
    ),
    (
        "cfn stmt if(false)",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ if b {{ return {} }}\n return 0 }}\nconst C: u32 = f(false)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        995,
        1001,
    ),
    (
        "cfn while { tail if }",
        |n| {
            format!(
                "{E}const fn f(b: bool) -> u32 {{ while b {{ if b {{ {} }} else {{ 0 }} }}\n 0 }}\nconst C: u32 = f(true)\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        993,
        1000,
    ),
    (
        "cfn for { tail if }",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ for i in 0..1 {{ if true {{ {} }} else {{ 0 }} }}\n 0 }}\nconst C: u32 = f()\nx: u32\nfn main() {{ x += C }}\n",
                plus(n)
            )
        },
        993,
        1000,
    ),
];
