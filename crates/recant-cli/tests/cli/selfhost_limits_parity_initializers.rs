const INITIALIZERS: &[Case] = &[
    (
        "ed27 const A: [u32; E2]",
        |n| {
            format!(
                "{E}const A: [u32; {}] = [0]\nx: u32\nfn main() {{ skip }}\n",
                u(2 * (n / 2))
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const A: [[u32; 1]; E2]",
        |n| {
            format!(
                "{E}const A: [[u32; 1]; {}] = [[0]]\nx: u32\nfn main() {{ skip }}\n",
                u(2 * (n / 2))
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const A: [u32; 2] = [E, 1]",
        |n| {
            format!(
                "{E}const A: [u32; 2] = [{}, 1]\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const A: [u32; 2] = [E; 2]",
        |n| {
            format!(
                "{E}const A: [u32; 2] = [{}; 2]\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const A: [[u32; 1]; 2] = [[E], [1]]",
        |n| {
            format!(
                "{E}const A: [[u32; 1]; 2] = [[{}], [1]]\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const A: [u32; 1] = [(E)]",
        |n| {
            format!(
                "{E}const A: [u32; 1] = [({})]\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const P = S { f: E }",
        |n| {
            format!(
                "{E}struct S {{ f: u32 }}\nconst P: S = S {{ f: {} }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const P = T { f: S { f: E } }",
        |n| {
            format!(
                "{E}struct S {{ f: u32 }}\nstruct T {{ f: S }}\nconst P: T = T {{ f: S {{ f: {} }} }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const assert !true",
        |n| format!("{E}const assert {}\nx: u32\nfn main() {{ skip }}\n", bf(n)),
        450,
        505,
    ),
    (
        "ed27 const assert !false",
        |n| format!("{E}const assert {}\nx: u32\nfn main() {{ skip }}\n", bg(n)),
        450,
        505,
    ),
    (
        "ed27 const assert (true)",
        |n| {
            format!(
                "{E}const assert ({})\nx: u32\nfn main() {{ skip }}\n",
                bf(n)
            )
        },
        450,
        505,
    ),
    (
        "ed27 cfn let = if cond E",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if {} == 0 {{ 1 }} else {{ 0 }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn let = if then E",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if false {{ {} }} else {{ 0 }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn let = if else E",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if false {{ 1 }} else {{ {} }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn let = if else if E",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if false {{ 1 }} else if {} == 0 {{ 1 }} else {{ 0 }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn let = if else if*10 else E",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; let b = if false {{ 1 }}{} else {{ {} }}; a += b; a }}\nx: u32\nfn main() {{ skip }}\n",
                " else if false { 1 }".repeat(10),
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn for lo E..2",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; for i in {}..2 {{ a += 1 }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn for hi 0..E",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; for i in 0..{} {{ a += 1 }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn for lo (E)&1..=2",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; for i in ({}) & 1..=2 {{ a += 1 }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn for body E",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ let mut a: u32 = 0; for i in 0..2 {{ a += {} }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn assert E",
        |n| {
            format!(
                "{E}const fn f() -> u32 {{ assert {} != 7; 1 }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn match stmt scrut",
        |n| {
            format!(
                "{E}const fn f(x: u32) -> u32 {{ let mut a: u32 = 0; match x + {} {{ 0 => {{ a += 1 }}, _ => {{ a += 2 }} }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn match stmt arm",
        |n| {
            format!(
                "{E}const fn f(x: u32) -> u32 {{ let mut a: u32 = 0; match x {{ 0 => {{ a += {} }}, _ => {{ a += 2 }} }}; a }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed26 x += BK",
        |n| format!("x\nk\nprocedure main\n  x += {}\n", bk(n)),
        900,
        1000,
    ),
    (
        "ed26 x ^= a[BK]",
        |n| format!("x\nk\narray a[4]\nprocedure main\n  x ^= a[{}]\n", bk(n)),
        900,
        1000,
    ),
    (
        "ed26 a[BK] += 1",
        |n| format!("x\nk\narray a[4]\nprocedure main\n  a[{}] += 1\n", bk(n)),
        900,
        1000,
    ),
    (
        "ed26 if BK fi 1",
        |n| format!("x\nk\nprocedure main\n  if {} == 0 then skip fi 1\n", bk(n)),
        900,
        1000,
    ),
    (
        "ed26 if 1 fi BK",
        |n| format!("x\nk\nprocedure main\n  if 1 then skip fi {}\n", bk(n)),
        900,
        1000,
    ),
    (
        "ed26 local BK",
        |n| {
            format!(
                "x\nk\nprocedure main\n  local t = {} do skip delocal t = 0\n",
                bk(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed26 delocal BK",
        |n| {
            format!(
                "x\nk\nprocedure main\n  local t = 0 do skip delocal t = {}\n",
                bk(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed26 from BK until 1",
        |n| format!("x\nk\nprocedure main\n  from {} do skip until 1\n", bk(n)),
        900,
        1000,
    ),
    (
        "ed26 from 1 until BK",
        |n| format!("x\nk\nprocedure main\n  from 1 do skip until {}\n", bk(n)),
        900,
        1000,
    ),
    (
        "ed26 inv BK",
        |n| {
            format!(
                "x\nk\nprocedure main\n  from x == 0 invariant {} == 0 do x += 1 until x == 1\n",
                bk(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const S 2nd field",
        |n| {
            format!(
                "{E}struct S {{ f: u32, g: u32 }}\nconst P: S = S {{ f: 1, g: {} }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 const S 3rd field",
        |n| {
            format!(
                "{E}struct S {{ f: u32, g: u32, h: u32 }}\nconst P: S = S {{ f: 1, g: 2, h: {} }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn let S 2nd field",
        |n| {
            format!(
                "{E}struct S {{ f: u32, g: u32 }}\nconst fn c() -> u32 {{ let r = S {{ f: 1, g: {} }}; 1 }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn let S 3rd field",
        |n| {
            format!(
                "{E}struct S {{ f: u32, g: u32, h: u32 }}\nconst fn c() -> u32 {{ let r = S {{ f: 1, g: 2, h: {} }}; 1 }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn ret S 2nd field",
        |n| {
            format!(
                "{E}struct S {{ f: u32, g: u32 }}\nconst fn c() -> S {{ S {{ f: 1, g: {} }} }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 cfn nested T 2nd S 2nd",
        |n| {
            format!(
                "{E}struct S {{ f: u32, g: u32 }}\nstruct T {{ a: u32, b: S }}\nconst fn c() -> u32 {{ let r = T {{ a: 1, b: S {{ f: 1, g: {} }} }}; 1 }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
];
