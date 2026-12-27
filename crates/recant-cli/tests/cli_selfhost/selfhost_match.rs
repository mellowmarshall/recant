use crate::selfhost_cgen::refuse_all;
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\nconst K: u8 = 3\nconst N = 7\nx: u8\ny: u32\nz: u32\nk: bool\nw: u64\ns: i32\nh: i64\n";

const WORDS: [u32; 12] = [
    0, 1, 2, 3, 7, 16, 200, 255, 2147483648, 4294967286, 4294967295, 64,
];

fn m(body: &str) -> String {
    format!("{E}fn main() {{\n{body}\n}}\n")
}

fn rust(path: &str, store: &str, backward: bool) -> (bool, String) {
    let mut args = vec![
        "run", path, "--store", store, "--fuel", "100000", "--budget", "100000",
    ];
    if backward {
        args.push("--backward");
    }
    let r = recant(&args);
    (r.code == Exit::Ok, r.out.trim_end().to_owned())
}

fn runs_match(src: &str) {
    let f = Temp::with("matched.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refuses {src}"));
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1;
    for seed in 0..12 {
        let word = |i: usize| WORDS[(i * 5 + seed) % WORDS.len()] * u32::from(i < 9);
        let words = (0..width).map(|i| word(i).to_string());
        let store = words.collect::<Vec<_>>().join(",");
        let (code, out) = exec(n.bin.path(), &["--store", &store]);
        let want = rust(path, &store, false);
        assert_eq!((code == Some(0), out.clone()), want, "{src}\n{store}");
        if code == Some(0) && out.starts_with('[') {
            let end = out.replace(['[', ']', ' '], "").replace('m', ",");
            let (code, back) = exec(n.bin.path(), &["--backward", "--store", &end]);
            let want = rust(path, &end, true);
            assert_eq!((code == Some(0), back), want, "{src}\n{end}");
        }
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_scalar_match_errors_where_check_does() {
    refuse_all(&[
        m("  match x {\n    1 => {},\n    @300 => {},\n    _ => {},\n  }"),
        m("  match x {\n    0..=100 => {},\n    @50 => {},\n    _ => {},\n  }"),
        m("  @match x {\n    0..=100 => {},\n    101..=254 => {},\n  }"),
        m("  match x {\n    @5..=3 => {},\n    _ => {},\n  }"),
        m("  match x {\n    @3..3 => {},\n    _ => {},\n  }"),
        m("  match y {\n    1 | @_ => {},\n  }"),
        m("  match y {\n    _ => {},\n    @2 => {},\n  }"),
        m("  @match y {\n    1 => {\n      y += 1\n    },\n    _ => {},\n  }"),
        m("  @match y {\n    1 if z > 2 => {\n      z += 1\n    },\n    _ => {},\n  }"),
        m("  @match y {\n    _ => {\n      y += 1\n    },\n  }"),
        m("  match y {\n    @K => {},\n    _ => {},\n  }"),
        m("  match y {\n    @-1 => {},\n    _ => {},\n  }"),
        m("  match y {\n    -@K => {},\n    _ => {},\n  }"),
        m("  match y {\n    1 => {}\n    @_ => {}\n  }"),
        m("  match y {\n    1 => @z += 1,\n    _ => {},\n  }"),
        m("  match s {\n    @-2147483649 => {},\n    _ => {},\n  }"),
        m("  match x {\n    @256 => {},\n    _ => {},\n  }"),
        m("  match w {\n    @18446744073709551616 => {},\n    _ => {},\n  }"),
        m("  @match k {\n    0 => {},\n  }"),
        m(
            "  match k {\n    1 => {\n      match k {\n        1 => {},\n        @1 => {},\n        _ => {},\n      }\n    },\n  }",
        ),
        m("  match y {\n    @Color::Red => {},\n    _ => {},\n  }"),
        m("  match y {\n    1 if z / 2 == 1 => {},\n    @300..=2 => {},\n    _ => {},\n  }"),
        m(
            "  match y {\n    1 => {},\n    _ => {},\n  }\n  match y {\n    @9..=N => {},\n    _ => {},\n  }",
        ),
        m("  @match y {\n  }"),
        m("  match @K {\n    3 => {},\n    _ => {},\n  }"),
        m("  match @K {\n    300 => {},\n  }"),
        m(
            "  @match y {\n    1 if z > 4 => {\n      match y {\n        2 if z > 2 => {},\n        3 => {\n          z += 1\n        },\n        _ => {},\n      }\n    },\n    _ => {},\n  }",
        ),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_scalar_match_and_matches_its_runs_forward_and_backward() {
    let arms = "  match x {\n    1 => {\n      z += 1\n    },\n    2 | N => {\n      z += 2\n    },\n    0x10..=0x1F => {\n      z += 4\n    },\n    32..64 | K => {\n      z += 8\n    },\n    _ => {},\n  }";
    let signed = "  match s {\n    -2147483648..=-11 => {\n      z += 16\n    },\n    -10..=-1 if y > 2 => {\n      z += 32\n    },\n    -10..0 => {\n      z += 8\n    },\n    0 => {\n      z += 64\n    },\n    1..=2147483647 => {\n      z += 128\n    },\n  }";
    let wide = "  match w {\n    0x1_0000_0000..=0x1_0000_000F => {\n      z += 256\n    },\n    18446744073709551615 => {\n      z += 512\n    },\n    _ => {},\n  }\n  match h {\n    -9223372036854775808..=-11 => {\n      z += 1024\n    },\n    _ if y == 3 => {\n      z += 2048\n    },\n    _ => {},\n  }";
    let total = "  match k {\n    0 => {\n      y += 1\n    },\n    1 => {\n      match x {\n        0..=99 => {\n          z ^= 1\n        },\n        100..=255 => {\n          z ^= 2\n        },\n      }\n    },\n  }";
    runs_match(&m(arms));
    runs_match(&m(signed));
    runs_match(&m(wide));
    runs_match(&m(total));
    let looped = format!(
        "{E}fn f(p: &mut u8) {{\n  match p {{\n    0..=9 => {{\n      z += 1\n    }},\n    _ => {{\n      y += 1\n    }},\n  }}\n}}\nfn main() {{\n  for i in 0..3 {{\n    match y {{\n      0 | 2 => {{\n        z += 3\n      }},\n      _ => {{}},\n    }}\n    y += 1\n  }}\n  cant f(&mut x)\n  recant f(&mut x)\n  local t: u8 = 1 {{\n    match t {{\n      1 => {{\n        z += 5\n      }},\n      _ => {{}},\n    }}\n  }} delocal t = 1\n}}\n"
    );
    runs_match(&looped);
}
