use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

#[test]
fn self_and_slices_showcase_all_engines() {
    let path = examples_dir().join("../ed2027/self_and_slices.rc");
    let file = path.to_str().unwrap();
    for args in [vec!["check", file], vec!["test", file, "--engine", "both"]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
}

#[test]
fn self_and_slices_imported_alias_calls() {
    let dir = Temp::new("self-alias-imports");
    std::fs::create_dir_all(dir.path()).unwrap();
    std::fs::write(dir.path().join("types.rc"), "edition \"2027\"\nstruct Point { x: u32 }\nstruct Ring<const N: u32> { x: u32 }\ntype PointAlias = Point\ntype Ring4 = Ring<4>\nimpl Point { fn add<const K: u32>(&mut self) { self.x += K } fn twice(&mut self) { cant Self::add::<2>(&mut self) } }\nimpl<const N: u32> Ring<N> { fn add<const K: u32>(&mut self) { self.x += K + N } fn twice(&mut self) { cant Self::add::<2>(&mut self) } }\n").unwrap();
    let source = "edition \"2027\"\nimport \"types.rc\" as lib\np: lib::PointAlias\nr: lib::Ring4\nfn main() { cant lib::PointAlias::twice(&mut p); cant lib::Ring4::twice(&mut r); cant lib::PointAlias::add::<3>(&mut p); cant lib::Ring4::add::<3>(&mut r); assert p.x == 5; assert r.x == 13; recant lib::Ring4::add::<3>(&mut r); recant lib::PointAlias::add::<3>(&mut p); recant lib::Ring4::twice(&mut r); recant lib::PointAlias::twice(&mut p) }\n// run: [0,0] -> [0,0]\n";
    let path = dir.path().join("main.rc");
    std::fs::write(&path, source).unwrap();
    let result = recant(&["test", path.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}
