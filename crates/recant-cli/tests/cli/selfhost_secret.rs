use crate::selfhost_emit::emitted;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

pub(crate) fn check_refuse(src: &str, code: Option<&str>) {
    let f = Temp::with("sec_bad.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Diagnostics, "{src}\n{}", chk.err);
    if let Some(c) = code {
        assert!(
            chk.err.contains(c) || chk.out.contains(c),
            "expected {c} for:\n{src}\ngot:\n{}\n{}",
            chk.err,
            chk.out
        );
    }
    assert_eq!(emitted(f.path()), None, "stage 1 accepted:\n{src}");
}

#[test]
fn stage1_refuses_secret_flow_violations() {
    for (src, code) in [
        (
            "secret u32 s\nu32 p\nprocedure main\n  if s then p += 1 fi s\n",
            Some("R-SEC-001"),
        ),
        (
            "secret u32 s\narray u32 a[4]\nsecret u32 t\nprocedure main\n  t ^= a[s & 3]\n",
            Some("R-SEC-002"),
        ),
        (
            "secret u32 s\nprocedure main\n  burn s\n",
            Some("R-SEC-003"),
        ),
        (
            "secret u32 s\nu32 p\nprocedure main\n  p += s\n",
            Some("R-SEC-004"),
        ),
    ] {
        check_refuse(src, code);
    }
    let ok = Temp::with(
        "sec_declassify_ok.rc",
        "secret s\np\nprocedure main\n  s += 7;\n  p ^= declassify(s)\n",
    );
    assert_eq!(
        recant(&["check".as_ref(), ok.path().as_os_str()]).code,
        Exit::Ok
    );
    assert!(emitted(ok.path()).is_some());
}
