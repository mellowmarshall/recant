#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_check_on_enum_and_match_errors() {
    let cases: &[(&str, &str)] = &[
        (&format!("{E}enum E {{}}\nfn main() {{}}\n"), "R-WF-029"),
        (
            &format!("{E}enum E {{ A, A }}\nfn main() {{}}\n"),
            "R-WF-001",
        ),
        (
            &format!("{E}enum E {{ A {{ x: u32, x: u32 }} }}\nfn main() {{}}\n"),
            "R-WF-001",
        ),
        (
            &format!("{E}enum E {{ A }}\nenum E {{ B }}\nfn main() {{}}\n"),
            "R-WF-001",
        ),
        (
            &format!("{E}type E = u32;\nenum E {{ A }}\nfn main() {{}}\n"),
            "R-WF-001",
        ),
        (
            &format!("{E}enum E {{ A }}\ne: E\nfn main() {{ match e {{}} }}\n"),
            "R-WF-030",
        ),
        (
            &format!("{E}enum E {{ A, B }}\ne: E\nfn main() {{ match e {{ E::A => {{}} }} }}\n"),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A, B }}\ne: E\nfn main() {{ match e {{ E::A => {{}}, E::A => {{}}, E::B => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A, B }}\ne: E\nfn main() {{ match e {{ _ => {{}}, E::A => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A }}\nenum F {{ A }}\ne: E\nfn main() {{ match e {{ F::A => {{}} }} }}\n"
            ),
            "R-WF-019",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\ne: E\nfn main() {{ match e {{ E::A => {{}} }} }}\n"),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32) }}\ne: E\nfn main() {{ match e {{ E::A(x, y) => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A {{ x: u32, y: u32 }} }}\ne: E\nfn main() {{ match e {{ E::A {{ x, x }} => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A {{ x: u32 }} }}\ne: E\nfn main() {{ match e {{ E::A {{ z }} => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32) }}\ne: E\nx: u32\nfn main() {{ match e {{ E::A(x) => {{}} }} }}\n"
            ),
            "R-WF-007",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32) }}\ne: E\nout: u32\nfn main() {{ match e {{ E::A(v) => {{ with {{ let v: u32 = 0 }} {{ out += 1 }} }} }} }}\n"
            ),
            "R-WF-007",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32) }}\ne: E\nfn f(v: &E) {{ match v {{ E::A(x) => {{ x += 1 }} }} }}\nfn main() {{ cant f(&e) }}\n"
            ),
            "R-CHG-009",
        ),
        (
            &format!(
                "{E}enum E {{ A, B }}\nsecret e: E\nout: u32\nfn main() {{ match e {{ E::A => {{ out += 1 }}, E::B => {{}} }} }}\n"
            ),
            "R-SEC-001",
        ),
        (
            &format!(
                "{E}enum E {{ A, B }}\nsecret e: E\nout: u32\nfn main() {{ match e {{ _ => {{ out += 1 }} }} }}\n"
            ),
            "R-SEC-001",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B(secret u32) }}\ne: E\nout: u32\nfn main() {{ match e {{ E::A(x) => {{ out += x }}, E::B(y) => {{}} }} }}\n"
            ),
            "R-SYN-001",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B {{ y: secret u32 }} }}\ne: E\nout: u32\nfn main() {{ match e {{ E::A(x) => {{ out += x }}, E::B {{ y }} => {{}} }} }}\n"
            ),
            "R-SEC-004",
        ),
        (
            &format!(
                "{E}enum E {{ A(u64), B {{ a: u32, b: secret u32 }} }}\ne: E\nout: u64\nfn main() {{ match e {{ E::A(x) => {{ out += x }}, E::B {{ a, b }} => {{}} }} }}\n"
            ),
            "R-SEC-004",
        ),
        (
            &format!("{E}enum E {{ A {{ secret x: u32 }} }}\nfn main() {{}}\n"),
            "R-SYN-001",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\ne: E\nout: u32\nfn main() {{ out += e.p0 }}\n"),
            "R-WF-019",
        ),
        (
            &format!(
                "{E}enum E {{ A }}\ne: E\nfn main() {{ match e {{ _ => {{ e.tag += 1 }} }} }}\n"
            ),
            "R-WF-026",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\ne: E\nfn main() {{ match e {{ 0 => {{}} }} }}\n"),
            "R-WF-030",
        ),
        (
            &format!("{E}enum E {{ A }}\nfn main() {{ for E in 0..1 {{}} }}\n"),
            "R-WF-007",
        ),
        (
            "enum E { A(u32, u32) }\nenum E e\nprocedure main\n  match e { E::A(_, _) => { skip } }\n",
            "R-WF-007",
        ),
        (
            &format!(
                "{E}enum E {{ {} }}\nfn main() {{}}\n",
                (0..257)
                    .map(|i| format!("V{i}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "R-WF-029",
        ),
        (
            &format!(
                "{E}enum E {{ A({}) }}\ne: E\nfn main() {{}}\n",
                vec!["u32"; 1024].join(", ")
            ),
            "R-SYN-002",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\nstruct E s\nfn main() {{}}\n"),
            "R-WF-018",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\nx: struct E\nfn main() {{}}\n"),
            "R-WF-018",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\nfn f(v: struct E) {{}}\nfn main() {{}}\n"),
            "R-WF-018",
        ),
        (
            &format!(
                "{E}enum E {{ A, B(u32) }}\ns: E\n#[budget(control <= 1)]\nfn main() {{ match s {{ E::A => {{}}, E::B(v) => {{ v += 1 }} }} }}\n"
            ),
            "R-NRG-003",
        ),
        (
            &format!(
                "{E}enum E {{ A, B(u32) }}\ns: E\n#[budget(control <= 2)]\nfn main() {{ match s {{ E::A => {{}}, E::B(v) => {{ v += 1 }} }} }}\n"
            ),
            "R-NRG-003",
        ),
    ];
    for (src, code) in cases {
        if *code == "R-SYN-001" {
            let f = Temp::with("enums_syn.rc", src);
            let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
            assert_eq!(chk.code, Exit::Diagnostics, "{src}\n{}", chk.err);
            assert_refused_cleanly(f.path(), src);
        } else {
            check_refuse_both(src, code);
        }
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fails_closed_on_deferred_enum_forms() {
    let cases = [
        format!("{E}struct P {{ x: u32 }}\nenum E {{ A(P) }}\nfn main() {{}}\n"),
        format!("{E}enum E {{ A, B }}\nstruct S {{ e: E }}\nfn main() {{}}\n"),
        format!("{E}enum E {{ A, B }}\ne: E\nfn main() {{ match e {{ E::A | E::B => {{}} }} }}\n"),
        format!(
            "{E}enum E {{ A(u32), B }}\ne: E\nfn main() {{ match e {{ E::A(x) if x == 0 => {{}}, _ => {{}} }} }}\n"
        ),
        format!(
            "{E}enum E {{ A {{ x: u32, y: u32 }} }}\ne: E\nfn main() {{ match e {{ E::A {{ x, .. }} => {{}} }} }}\n"
        ),
        format!(
            "{E}enum E {{ A(u32) }}\ne: E\nout: u32\nfn main() {{ if let E::A(x) = e {{ out += x }} }}\n"
        ),
        format!("{E}enum E {{ A, B }}\no: u32\nfn main() {{ o += E::A }}\n"),
        format!(
            "{E}enum E {{ A, B(u32) }}\ns: E\n#[budget(control <= 10)]\nfn main() {{ match s {{ E::A => {{}}, E::B(v) => {{ v += 1 }} }} }}\n"
        ),
        format!(
            "{E}enum E {{ A, B(u32) }}\ns: E\nfn g() {{ match s {{ E::A => {{}}, E::B(v) => {{ v += 1 }} }} }}\n#[budget(control <= 20)]\nfn main() {{ call g() }}\n"
        ),
    ];
    for src in &cases {
        check_fail_closed(src);
    }
    let vars256 = format!(
        "{E}enum E {{ {} }}\ne: E\nfn main() {{ match e {{ _ => {{}} }} }}\n",
        (0..256)
            .map(|i| format!("V{i}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let f256 = Temp::with("enums_256.rc", &vars256);
    assert!(emitted(f256.path()).is_some());
    let w1023 = format!(
        "{E}enum E {{ A({}) }}\ne: E\nfn main() {{}}\n",
        vec!["u32"; 1023].join(", ")
    );
    let f1023 = Temp::with("enums_1023.rc", &w1023);
    assert!(emitted(f1023.path()).is_some());
}
