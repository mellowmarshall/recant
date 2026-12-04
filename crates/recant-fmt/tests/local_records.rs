#![doc = "Scoped record and indexed call integration tests."]

use recant_fmt::format_str;

#[test]
fn local_records_and_indexed_calls_format_idempotently() {
    let source = "edition \"2027\"\nstruct Point{x:u32}\nfn main(){local tmp:Point{cant tmp.step()}delocal tmp;with{let tmp:Point}do{cant tmp.step()};cant pts[i].step::<2 * 2>();recant mesh.pts[i].step();cant f(&mut pts[i])}\n";
    let once = format_str(source).unwrap();
    assert_eq!(format_str(&once).unwrap(), once);
    for fragment in [
        "local tmp: Point {",
        "} delocal tmp",
        "let tmp: Point",
        "cant pts[i].step::<2 * 2>()",
        "recant mesh.pts[i].step()",
        "cant f(&mut pts[i])",
    ] {
        assert!(once.contains(fragment), "{fragment}: {once}");
    }
}
