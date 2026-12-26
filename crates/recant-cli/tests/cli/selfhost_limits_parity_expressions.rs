const EXPRESSIONS: &[Case] = &[
    (
        "ed26 a[E] += 1",
        |n| format!("x\narray a[4]\nprocedure main\n  a[{}] += 1\n", b(n)),
        900,
        1000,
    ),
    (
        "ed26 x ^= a[E]",
        |n| format!("x\narray a[4]\nprocedure main\n  x ^= a[{}]\n", b(n)),
        900,
        1000,
    ),
    (
        "ed26 array q[E]",
        |n| format!("array q[{}]\nx\nprocedure main\n  skip\n", u(n)),
        900,
        1000,
    ),
    (
        "ed26 array q[(E)]",
        |n| format!("array q[({})]\nx\nprocedure main\n  skip\n", u(n)),
        900,
        1000,
    ),
    (
        "ed26 struct array a[E]",
        |n| {
            format!(
                "struct S {{ array a[{}] }}\nx\nprocedure main\n  skip\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed26 struct array a[(E)]",
        |n| {
            format!(
                "struct S {{ array a[({})] }}\nx\nprocedure main\n  skip\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 a[E] += 1",
        |n| {
            format!(
                "{E}x: u32\na: [u32; 4]\nfn main() {{\n  a[{}] += 1\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 x ^= a[E]",
        |n| {
            format!(
                "{E}x: u32\na: [u32; 4]\nfn main() {{\n  x ^= a[{}]\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 x ^= (a[E])",
        |n| {
            format!(
                "{E}x: u32\na: [u32; 4]\nfn main() {{\n  x ^= (a[{}])\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 s.x ^= a[E]",
        |n| {
            format!(
                "{E}struct S {{ x: u32 }}\ns: S\na: [u32; 4]\nfn main() {{\n  s.x ^= a[{}]\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 requires E",
        |n| {
            format!(
                "{E}x: u32\nfn main()\n  requires {} == 0\n{{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 ensures E",
        |n| {
            format!(
                "{E}x: u32\nfn main()\n  ensures {} == 0\n{{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 requires a[E]",
        |n| {
            format!(
                "{E}a: [u32; 4]\nfn main()\n  requires a[{}] == 0\n{{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 ensures a[E]",
        |n| {
            format!(
                "{E}a: [u32; 4]\nfn main()\n  ensures a[{}] == 0\n{{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 fi E",
        |n| {
            format!(
                "{E}x: u32\nfn main() {{\n  if 1 {{ skip }} fi {}\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 else fi E",
        |n| {
            format!(
                "{E}x: u32\nfn main() {{\n  if 1 {{ skip }} else {{ skip }} fi {}\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 else if fi E",
        |n| {
            format!(
                "{E}x: u32\nfn main() {{\n  if 0 {{ skip }} else if 0 {{ skip }} fi {}\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 local init E",
        |n| {
            format!(
                "{E}x: u32\nfn main() {{\n  local t: u32 = {} {{ skip }} delocal t = 0\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 delocal E",
        |n| {
            format!(
                "{E}x: u32\nfn main() {{\n  local t: u32 = 0 {{ skip }} delocal t = {}\n}}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 array u32 q[E]",
        |n| format!("{E}array u32 q[{}]\nx: u32\nfn main() {{ skip }}\n", u(n)),
        900,
        1000,
    ),
    (
        "ed27 q: [u32; E]",
        |n| format!("{E}q: [u32; {}]\nx: u32\nfn main() {{ skip }}\n", u(n)),
        900,
        1000,
    ),
    (
        "ed27 q: [u32; (E)]",
        |n| format!("{E}q: [u32; ({})]\nx: u32\nfn main() {{ skip }}\n", u(n)),
        900,
        1000,
    ),
    (
        "ed27 q: [u32; ((E))]",
        |n| format!("{E}q: [u32; (({}))]\nx: u32\nfn main() {{ skip }}\n", u(n)),
        900,
        1000,
    ),
    (
        "ed27 struct array u32 a[E]",
        |n| {
            format!(
                "{E}struct S {{ array u32 a[{}] }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 struct f: [u32; E]",
        |n| {
            format!(
                "{E}struct S {{ f: [u32; {}] }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
    (
        "ed27 struct f: [u32; (E)]",
        |n| {
            format!(
                "{E}struct S {{ f: [u32; ({})] }}\nx: u32\nfn main() {{ skip }}\n",
                u(n)
            )
        },
        900,
        1000,
    ),
];
