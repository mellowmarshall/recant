use crate::bindgen_fixtures::{OPT_CONSTS_SRC, comp_consts_src};
use crate::bindgen_vectors::bindgen_ok;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

#[test]
fn bindgen_go_rejects_names_collisions_and_input_replacement() {
    let file = Temp::with("go-names.rc", "x\nprocedure main\nx += 1");
    let out = Temp::with("go-untouched.go", "sentinel");
    let reserved = "break default func interface select case defer go map struct chan else goto \
        package switch const fallthrough if range type continue for import return var any append \
        bool byte cap clear close comparable complex complex64 complex128 copy delete error false \
        float32 float64 imag int int8 int16 int32 int64 iota len make max min new nil panic print \
        println real recover rune string true uint uint8 uint16 uint32 uint64 uintptr State Stop \
        StopOk StopSAssert StopSMem StopSHorizon StopSParked StopSNull StopSCheck Forward Backward \
        RecantSlots RecantFlags RecantEmpty init recant_slots _x _ 1x x-y x.y café";
    for name in reserved.split_whitespace().chain(["main", "Alpha", "aB"]) {
        let result = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            "go",
            "--name",
            name,
            "--out",
            out.path().to_str().unwrap(),
        ]);
        assert_eq!(result.code, Exit::Usage, "{name}: {result:?}");
        assert!(result.out.is_empty());
        assert_eq!(std::fs::read_to_string(out.path()).unwrap(), "sentinel");
    }
    for name in reserved.split_whitespace() {
        for src in [
            format!("{name}\nprocedure main\nskip"),
            format!("struct Record {{ {name} }}\nstruct Record item\nprocedure main\nskip"),
            format!("struct {name} {{ x }}\nstruct {name} item\nprocedure main\nskip"),
        ] {
            rejected(&src, &out, None);
        }
    }
    for src in [
        "x X\nprocedure main\nskip",
        "struct Record { a, A }\nstruct Record item\nprocedure main\nskip",
        "struct foo { a }\nstruct Foo { b }\nstruct foo one\nstruct Foo two\nprocedure main\nskip",
    ] {
        rejected(src, &out, Some("Go capitalization collision"));
    }
    for name in ["state", "stop", "forward", "backward"] {
        rejected(
            &format!("struct {name} {{ x }}\nstruct {name} item\nprocedure main\nskip"),
            &out,
            Some("Go exported identifier"),
        );
    }
    for name in ["recantSlots", "recantFlags"] {
        rejected(
            &format!("{name}\nprocedure main\nskip"),
            &out,
            Some("Go exported identifier"),
        );
    }
    let original = std::fs::read_to_string(file.path()).unwrap();
    let hardlink = Temp::new("go-link.rc");
    std::fs::hard_link(file.path(), hardlink.path()).unwrap();
    for target in [file.path(), hardlink.path()] {
        let result = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            "go",
            "--out",
            target.to_str().unwrap(),
        ]);
        assert_eq!(result.code, Exit::Usage, "{result:?}");
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), original);
    }
    let default = recant(&["bindgen", file.path().to_str().unwrap(), "--lang", "go"]);
    assert_eq!(default.code, Exit::Ok, "{default:?}");
    assert!(default.out.starts_with("package recant\n"));
    assert!(!default.out.lines().any(|l| l.starts_with("import ")));
    assert!(default.out.contains("func Forward(s *State) Stop"));
    assert!(default.out.contains("func Backward(s *State) Stop"));

    let opt_rc = Temp::with("go-opt-text.rc", OPT_CONSTS_SRC);
    let opt_go = bindgen_ok(opt_rc.path(), "go", "kernel", &["--opt", "--consts"]);
    assert!(!opt_go.lines().any(|l| l.starts_with("import ")));
    assert!(opt_go.contains("var KernelSbox = [4]uint8{1, 2, 5, 10}"));

    let comp_rc = Temp::with("go-comp-text.rc", &comp_consts_src(true));
    let comp_go = bindgen_ok(comp_rc.path(), "go", "kernel", &["--consts"]);
    for line in [
        "var KernelG2 = [2][3]int16{{1, -2, 3}, {-4, 5, -6}}\n",
        "var KernelPts = [2]struct { X int16; Y bool }{{X: 1, Y: true}, {X: -2, Y: false}}\n",
        "const KernelC uint32 = 1\n",
        "var KernelOne = [1][1]uint32{{42}}\n",
    ] {
        assert!(comp_go.contains(line), "{line}\n{comp_go}");
    }

    let order_rc = Temp::with(
        "go-order-text.rc",
        "edition \"2027\"\nstruct Zebra { x: i32 }\nstruct Alpha { item: Zebra }\n\
         struct Beta { Alpha: Alpha }\nitem: Beta\nfn main() { item.Alpha.item.x -= 1 }",
    );
    let order_go = bindgen_ok(order_rc.path(), "go", "recant", &[]);
    assert!(order_go.find("type Zebra").unwrap() < order_go.find("type Alpha").unwrap());
    assert!(order_go.find("type Alpha").unwrap() < order_go.find("type Beta").unwrap());
}

fn rejected(src: &str, out: &Temp, diagnostic: Option<&str>) {
    let bad = Temp::with("go-invalid.rc", src);
    let result = recant(&[
        "bindgen",
        bad.path().to_str().unwrap(),
        "--lang",
        "go",
        "--out",
        out.path().to_str().unwrap(),
    ]);
    assert_ne!(result.code, Exit::Ok, "{src}: {result:?}");
    assert!(result.out.is_empty());
    if let Some(want) = diagnostic {
        assert!(result.err.contains(want), "{result:?}");
    }
    assert_eq!(std::fs::read_to_string(out.path()).unwrap(), "sentinel");
}

#[test]
fn bindgen_go_refuses_raw_memory_wide_division_and_high_products() {
    let out = Temp::with("go-rejected.go", "sentinel");
    for (src, diagnostic) in [
        (
            "x address\nprocedure main\nx <=> m[address]",
            "raw data memory needs declared fixed arrays",
        ),
        (
            "array data[2]\nx address\nprocedure main\nx <=> m[address]",
            "raw-memory-mix",
        ),
    ] {
        rejected(src, &out, Some(diagnostic));
    }
    for (ty, ops) in [("u64", ["/", "%", "*^"]), ("i64", ["/$", "%$", "*^$"])] {
        for op in ops {
            let src = format!(
                "edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\nfn main() {{ out += a {op} b }}"
            );
            let file = Temp::with("go-wide-division.rc", &src);
            let result = recant(&["check", file.path().to_str().unwrap()]);
            assert_eq!(result.code, Exit::Ok, "{result:?}");
            rejected(
                &src,
                &out,
                Some("64-bit division and high products are not supported in host bindings"),
            );
        }
    }
}
