#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_check_on_strided_loop_errors() {
    let cases = [
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(0) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(-1) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(true) { acc += i }\n}\n",
        "edition \"2027\"\ns: u32\nacc: u32\nfn main() {\n  for i in (0..10).step_by(s) { acc += i }\n}\n",
        "edition \"2027\"\nconst fn f(s: u32) -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(s) { a += i }\n  a\n}\nconst X: u32 = f(2)\nacc: u32\nfn main() {\n  acc += X\n}\n",
        "edition \"2027\"\nconst S: u32 = 2\nconst fn f(S: u32) -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(S) { a += i }\n  a\n}\nconst X: u32 = f(3)\nacc: u32\nfn main() {\n  acc += X\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(0x1_0000_0000) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..8194).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..4000).step_by(1) { acc += 1 }\n  for i in (0..4000).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (5..5).rev() { acc += 1 }\n}\n",
        "edition \"2027\"\nn: u32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { n += 1 }\n}\n",
        "edition \"2027\"\nn: u32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { i += 1 }\n}\n",
        "edition \"2027\"\nsecret n: u32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nn: i32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nn: u64\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nn: u8\nm: u16\nacc: u32\nfn main() {\n  for i in (n..m).step_by(2) { acc += 1 }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in 0..10.rev() { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).rev().rev() { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by(2).step_by(3) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).rev(1) { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).step_by() { acc += i }\n}\n",
        "edition \"2027\"\nacc: u32\nfn main() {\n  for i in (0..10).foo() { acc += i }\n}\n",
        "acc\nprocedure main\n  for i = (0..10).step_by(2) do acc += i rof\n",
        "edition \"2027\"\nconst A: [u32; 3] = [i for i in (0..11).step_by(3).rev()]\nacc: u32\nfn main() {\n  acc += A[0]\n}\n",
        "edition \"2027\"\nconst T: [u32; 4] = [1, 2, 3, 4]\nacc: u32\nfn main() {\n  for i in (0..6).step_by(2) { acc ^= T[i] }\n}\n",
        "edition \"2027\"\nconst T: [u32; 7] = [1, 2, 3, 4, 5, 6, 7]\nacc: u32\nfn main() {\n  for i in (1..8).step_by(2).rev() { acc ^= T[i] }\n}\n",
        "edition \"2027\"\nconst T: [u32; 7] = [1, 2, 3, 4, 5, 6, 7]\nacc: u32\nfn main() {\n  for i in (1..8).rev().step_by(2) { acc ^= T[i] }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (0..6).step_by(2) { with { let t = i + 1 } do { x += t } }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (0..2).step_by(2) { with { let t = i + 1 } do { x += t } }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (5..5).step_by(2) { with { let t = i + 1 } do { x += t } }\n}\n",
        "edition \"2027\"\nx: u32\nfn f(p: &u32) { x += p }\nfn main() {\n  for i in (0..6).step_by(2) { cant f(&i) }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  for i in (30..40).step_by(2) { x rotl= i }\n}\n",
        "edition \"2027\"\nconst LO: u32 = 30\nconst HI: u32 = 40\nx: u32\nfn main() {\n  for i in (LO..HI).step_by(2) { x rotl= i }\n}\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(0) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(-1) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(true) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(NOPE) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(1 / 0) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nstruct P { a: u32 }\nconst S: P = P { a: 2 }\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (0..10).step_by(S) { a += i }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f(c: bool) -> u32 {\n  let mut a: u32 = 0\n  if c { for i in (0..10).step_by(0) { a += i } }\n  a\n}\nconst X: u32 = f(false)\nx: u32\nfn main() { x += X }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (false..true).step_by(1) { a += 1 }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (false..true).step_by(1) { a += 1 }\n  a\n}\nconst X: u32 = f()\nx: u32\nfn main() { x += X }\n",
        "edition \"2027\"\nconst fn f() -> u32 {\n  let mut a: u32 = 0\n  for i in (false..0).step_by(1) { a += 1 }\n  a\n}\nx: u32\nfn main() { x += 1 }\n",
    ];
    for src in cases {
        check_refuse_both(src, None);
    }
    check_refuse_both(
        "edition \"2027\"\nsecret n: u32\nacc: u32\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n",
        Some("R-SEC-001"),
    );
    check_refuse_both(
        "edition \"2027\"\nn: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in (0..n).step_by(2) { burn acc }\n}\n",
        None,
    );
    let nested_budget_cases = [
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    for j in 0..q { acc += j }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 8)]\nfn main() {\n  for i in (0..n).step_by(2) {\n    for j in (0..=q).rev() { acc += 1 }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nr: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    for j in 0..q {\n      for k in 0..r { acc += 1 }\n    }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\nfn inner() {\n  for j in 0..q { acc += j }\n}\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n { cant inner() }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\nfn inner() {\n  for j in (0..q).rev() { acc += j }\n}\nfn mid() {\n  cant inner()\n}\n#[budget(erased_bits <= 8)]\nfn main() {\n  for i in (0..n).step_by(2) { cant mid() }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nf: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    if f != 0 { for j in 0..q { acc += j } } fi f != 0\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    for k in 0..2 { for j in 0..q { acc += j } }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    local t: u32 = 0 { for j in 0..q { acc += j } } delocal t = 0\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nf: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    with { f += 1 } do { for j in 0..q { acc += j } }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nf: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n {\n    with { for j in 0..q { acc += j } } do { f += 1 }\n  }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\nfn inner() {\n  for j in 0..q { acc += j }\n}\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n { recant inner() }\n}\n",
        "edition \"2027\"\nn: u32\nq: u32\nacc: u32\n#[budget(erased_bits <= 0)]\nfn main() {\n  for i in 0..n { cant inner() }\n}\nfn inner() {\n  for j in 0..q { acc += j }\n}\n",
        "edition \"2027\"\nq: u32\nacc: u32\nfn inner() {\n  for j in 0..q {\n    for t in 0..4000000 { acc += 1 }\n  }\n}\n#[budget(erased_bits <= 0)]\nfn main() {\n  for k in 0..4000000 { cant inner() }\n}\n",
    ];
    for src in nested_budget_cases {
        check_refuse_both(src, Some("R-NRG-002"));
    }
    let heavy_inner = "edition \"2027\"\nq: u32\nacc: u32\nfn inner() {\n  for j in 0..q {\n    for t in 0..4000000 { acc += 1 }\n  }\n}\n";
    let calls_1024 = "  cant inner()\n".repeat(1024);
    let seq1024 =
        format!("{heavy_inner}#[budget(erased_bits <= 0)]\nfn main() {{\n{calls_1024}}}\n");
    let calls_32_in = "  cant inner()\n".repeat(32);
    let calls_32_mid = "  cant mid()\n".repeat(32);
    let chain32x32 = format!(
        "{heavy_inner}fn mid() {{\n{calls_32_in}}}\n#[budget(erased_bits <= 0)]\nfn main() {{\n{calls_32_mid}}}\n"
    );
    for src in [&seq1024, &chain32x32] {
        check_refuse_both(src, Some("R-NRG-002"));
    }
    let data_bud = "edition \"2027\"\nn: u32\nacc: u32\n#[budget(erased_bits <= 0, data <= 10)]\nfn main() {\n  for i in (0..n).step_by(2) { acc += 1 }\n}\n";
    let f = Temp::with("stride_data_bud.rc", data_bud);
    let o = run(stage1(Main::Emit), f.path());
    assert_ne!(o.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&o.stdout).starts_with("refused "));
}
