use crate::selfhost_cgen::refuse_all;
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;

const H: &str = "a b c d\n";

const WORDS: [u32; 10] = [0, 1, 2, 3, 5, 7, 255, 2147483648, 4294967295, 9];

fn m(body: &str) -> String {
    format!("{H}procedure main\n  {body}\n")
}

fn rust(path: &str, args: &[&str]) -> (bool, String) {
    let mut all = vec!["run", path];
    all.extend(args);
    all.extend(["--fuel", "100000", "--budget", "100000"]);
    let r = recant(&all);
    (r.code == Exit::Ok, r.out.trim_end().to_owned())
}

fn runs_match(src: &str) -> usize {
    let f = Temp::with("mempark.rc", src);
    file_runs_match(f.path(), src)
}

pub(crate) fn file_runs_match(f: &Path, src: &str) -> usize {
    let checked = recant(&["check".as_ref(), f.as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f).unwrap_or_else(|| panic!("stage 1 refuses {src}"));
    let n = native(&part);
    let path = f.to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1;
    let mut compared = 0;
    for seed in 0..16 {
        let memory = [0, 2, 4, 6][seed % 4];
        let word = |i: usize| WORDS[(i * 7 + seed) % WORDS.len()];
        let store: Vec<String> = (0..width + memory).map(|i| word(i).to_string()).collect();
        let store = store.join(",");
        let input = ["", "4", "7,0,9", "1,2,3,4,5"][seed % 4];
        let mut args = vec!["--store", store.as_str()];
        if !input.is_empty() {
            args.extend(["--input", input]);
        }
        let (code, out) = exec(n.bin.path(), &args);
        assert_eq!(
            (code == Some(0), out.clone()),
            rust(path, &args),
            "{src}\n{args:?}"
        );
        compared += 1;
        if code == Some(0) && !out.contains(" out ") {
            let end = out.replace(['[', ']', ' '], "");
            let back = ["--backward", "--store", end.as_str()];
            let (code, got) = exec(n.bin.path(), &back);
            assert_eq!((code == Some(0), got), rust(path, &back), "{src}\n{end}");
            compared += 1;
        }
    }
    compared
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_memory_park_and_in_end_errors_where_check_does() {
    refuse_all(&[
        m("a <=> m[@a]"),
        m("a ^= m[b + @a]"),
        m("a += @m[0]"),
        m("a rotl= @m[1]"),
        format!("{H}array arr[2]\nprocedure main\n  a <=> @m[0]\n"),
        format!("{H}array arr[2]\nprocedure main\n  ensures @m[0] == 0\n  skip\n"),
        format!("u32 w\n{H}procedure main\n  @w <=> m[0]\n"),
        format!("bool w\n{H}procedure main\n  @w ^= m[0]\n"),
        m("a ^= m[@4294967296]"),
        m("for i = 0 to 3 do @i <=> m[0] rof"),
        m("for i = 0 to 3 do in_end @i rof"),
        m("for i = 0 to 3 do park @i rof"),
        format!("u64 w\n{H}procedure main\n  in_end @w\n"),
        m("a <=> m[0@"),
        m("park @3"),
        m("parkz b;\n  @wake b"),
        format!("{H}procedure @main\n  parkz b;\n  a += b\n"),
        m("@wake a"),
        m("park a;\n  @parkz a;\n  wakez a"),
        m("park a;\n  @a <=> m[b];\n  wake a"),
        m("park b;\n  @a <=> m[b];\n  wake b"),
        m("park b;\n  @a ^= m[b + 1];\n  wake b"),
        m("park b;\n  @in_end b;\n  wake b"),
        m("park b;\n  @out_commit b;\n  wake b"),
        m("park b;\n  if @b == 0 then skip else skip fi a == 0;\n  wake b"),
        m("park b;\n  if a == 0 then skip else skip fi @b == 0;\n  wake b"),
        m("if c == 1 then park a else skip fi @c == 1;\n  wake a"),
        m("if c == 1 then parkz a else park a fi @c == 1;\n  wake a"),
        m("from @c == 0 do c += 1 loop park a until c == 3"),
        m("park a;\n  from c == 0 do c += 1 loop skip until @a == 3;\n  wake a"),
        format!("{H}procedure p\n  b += a\nprocedure main\n  park a;\n  @call p;\n  wake a\n"),
        format!("{H}procedure p\n  park a\nprocedure main\n  b += 1;\n  @uncall p\n"),
        format!("{H}procedure p\n  park a;\n  b += 1;\n  @wakez a\nprocedure main\n  call p\n"),
        format!("{H}procedure q\n  wake a\nprocedure p\n  call q\nprocedure main\n  @call p\n"),
        format!(
            "{H}procedure p(x)\n  park x\nprocedure main\n  call p(a);\n  @b += a;\n  uncall p(a)\n"
        ),
        format!("{H}procedure p(x)\n  park x\nprocedure @main\n  call p(a);\n  uncall p(b)\n"),
        "struct S { f, g }\nstruct S s\nb\nprocedure main\n  park s.f;\n  @s.f += b;\n  wake s.f\n"
            .to_string(),
        format!("{H}procedure @main\n  local t = a do park t delocal t = a;\n  wake a\n"),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_memory_park_and_in_end_and_matches_runs_forward_and_backward() {
    let programs = [
        m("a <=> m[b];\n  c ^= m[b + 1];\n  d += a * c;\n  c ^= m[b + 1];\n  a <=> m[b]"),
        m(
            "from c == 0 do\n    a <=> m[c];\n    a += 1;\n    a <=> m[c];\n    c += 1\n  loop\n    skip\n  until c == 3",
        ),
        m(
            "for i = 0 to 2 do\n    local t = 0 do\n      t <=> m[i];\n      a += t * (i + 1);\n      t <=> m[i]\n    delocal t = 0\n  rof",
        ),
        format!(
            "{H}procedure p\n  a <=> m[b]\nprocedure main\n  call p;\n  c ^= m[b];\n  uncall p\n"
        ),
        m(
            "from a == 0 do\n    in_end c\n  loop\n    in_exch d;\n    out_commit d;\n    d <=> m[a];\n    a += 1\n  until c == 1",
        ),
        m("parkz c;\n  park b;\n  a += 5;\n  wake b;\n  wakez c"),
        format!(
            "{H}procedure p\n  a += 1\nprocedure main\n  park b;\n  parkz c;\n  call p;\n  wakez c;\n  wake b\n"
        ),
        format!(
            "{H}procedure q\n  parkz d\nprocedure w\n  wakez d\nprocedure main\n  call q;\n  from c == 0 do\n    park a;\n    c += 1;\n    wake a\n  loop\n    skip\n  until c == 3;\n  if c == 3 then\n    park b;\n    a += 1;\n    wake b\n  else\n    park b;\n    wake b\n  fi a == 6;\n  call w\n"
        ),
        format!(
            "{H}procedure p(x, y)\n  park x;\n  y <=> m[1];\n  wake x\nprocedure main\n  call p(a, b);\n  uncall p(c, d);\n  call p(b, a)\n"
        ),
        format!("{H}procedure p\n  park a\nprocedure main\n  call p;\n  b ^= m[0];\n  uncall p\n"),
        "struct S { f, g }\nstruct S s\nb\nprocedure p(struct S r, y)\n  park r.f;\n  y += r.g;\n  wake r.f\nprocedure main\n  call p(s, b)\n"
            .to_string(),
        m("in_end a;\n  local t = 0 do\n    park t;\n    b += a;\n    wake t\n  delocal t = 0"),
    ];
    let compared: usize = programs.iter().map(|p| runs_match(p)).sum();
    assert!(compared >= 200, "only {compared} runs compared");
}
