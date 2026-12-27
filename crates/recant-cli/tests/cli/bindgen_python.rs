use crate::bindgen_native::native;
use crate::bindgen_vectors::{Dir, bindgen_ok, mir_module, mir_run};
use crate::support::{Temp, examples_dir, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;

#[path = "bindgen_python_cases.rs"]
mod cases;
#[path = "bindgen_python_consts.rs"]
mod consts;

pub(super) struct PyBatch {
    pub(super) dir: Dir,
    next: usize,
    driver: String,
}

const DRIVER: &str = r#"import importlib.util, pathlib, sys, typing
from copy import deepcopy
ROOT = pathlib.Path(__file__).parent
def load(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / (name + '.py'))
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    spec.loader.exec_module(mod)
    return mod
def run_case(mod_name, body_file):
    m = load(mod_name)
    ns = dict(vars(m))
    ns['deepcopy'] = deepcopy
    ns['typing'] = typing
    ns['load'] = load
    ns['ROOT'] = ROOT
    exec(compile((ROOT / body_file).read_text(), body_file, 'exec'), ns)
def run_raw(body_file):
    ns = {'deepcopy': deepcopy, 'typing': typing, 'load': load, 'ROOT': ROOT}
    exec(compile((ROOT / body_file).read_text(), body_file, 'exec'), ns)
"#;

impl PyBatch {
    fn new() -> Self {
        Self {
            dir: Dir::new("bindgen-py-batch"),
            next: 0,
            driver: String::from(DRIVER),
        }
    }

    pub(super) fn add(&mut self, generated: &str, body: &str) {
        let id = self.next;
        self.next += 1;
        let mod_name = format!("m{id}");
        let body_name = format!("case_{id}.py");
        self.dir.write(&format!("{mod_name}.py"), generated);
        self.dir.write(&body_name, body);
        self.driver += &format!("run_case({mod_name:?}, {body_name:?})\n");
    }

    pub(super) fn source(&mut self, src: &str, body: &str) {
        let file = Temp::with("python.rc", src);
        self.add(&bindgen_ok(file.path(), "python", "kernel", &[]), body);
    }

    pub(super) fn raw(&mut self, body: &str) {
        let id = self.next;
        self.next += 1;
        let body_name = format!("raw_{id}.py");
        self.dir.write(&body_name, body);
        self.driver += &format!("run_raw({body_name:?})\n");
    }

    fn finish(self) {
        let main = self.dir.write("run_all.py", &self.driver);
        native(Command::new("python3").args(["-I", "-S", "-B"]).arg(&main));
    }
}

fn push_core(batch: &mut PyBatch) {
    let types = [
        "bool", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "word",
    ];
    let mut src = "edition \"2027\"\n".to_string();
    for ty in types {
        src += &format!("src_{ty}: {ty}\ndst_{ty}: {ty}\na_{ty}: [{ty}; 2]\n");
    }
    src += "fn main() {\n";
    for ty in types {
        src += &format!("dst_{ty} ^= src_{ty}\na_{ty}[1] ^= src_{ty}\n");
    }
    src += "}\n";
    batch.source(
        &src,
        "values = dict(bool=True, u8=255, i8=-128, u16=65535, i16=-32768,\n\
         u32=4294967295, i32=-2147483648, u64=18446744073709551615,\n\
         i64=-9223372036854775808, word=4294967295)\ns = KernelState()\n\
         for ty, value in values.items(): setattr(s, 'src_' + ty, value)\n\
         before = deepcopy(s)\nassert kernel_forward(s) is None\n\
         for ty, value in values.items():\n\
         \x20   assert getattr(s, 'dst_' + ty) == value, ty\n\
         \x20   assert getattr(s, 'a_' + ty)[1] == value, ty\n\
         \x20   assert type(getattr(s, 'dst_' + ty)) is type(value), ty\n\
         kernel_backward(s)\nassert s == before\n",
    );

    let arith = "a b count quotient remainder left right signed_right wrapping complement compare\n\
        procedure main\nquotient += a /$ b; remainder += a %$ b; left ^= a << count; \
        right ^= a >> count; signed_right ^= a >>$ count; wrapping += (a * b) + (0 - b); \
        complement ^= ~a; compare += (a <$ b) + (a <=$ b) + (a >$ b) + (a >=$ b)\n";
    let file = Temp::with("python-arithmetic.rc", arith);
    let (module, _) = mir_module(file.path());
    let checked = recant_mir::wf::check(&module).unwrap();
    let fields = [
        "a",
        "b",
        "count",
        "quotient",
        "remainder",
        "left",
        "right",
        "signed_right",
        "wrapping",
        "complement",
        "compare",
    ];
    let mut body = String::new();
    for (a, b, count) in [
        ((-7i32) as u32, 2, 0),
        (7, (-2i32) as u32, 1),
        (0x8000_0000, 1, 31),
        (0x8000_0000, 2, 32),
        (u32::MAX, 2, 33),
        (u32::MAX, 2, u32::MAX),
        (7, 0, 0),
        (0x8000_0000, u32::MAX, 0),
    ] {
        let mut start = vec![a, b, count];
        start.resize(fields.len(), 0);
        let want = mir_run(&checked, &start, false, 1000, 1000);
        body += "s = KernelState()\n";
        for (field, value) in fields.iter().zip(&start) {
            body += &format!("s.{field} = {value}\n");
        }
        body += "before = deepcopy(s)\n";
        match want {
            Outcome::Ok(words) => {
                body += "kernel_forward(s)\n";
                for (field, value) in fields.iter().zip(&words) {
                    body += &format!("assert s.{field} == {value}\n");
                }
                body += "kernel_backward(s)\nassert s == before\n";
            }
            Outcome::Stop(stop) => {
                assert_eq!(stop, "SAssert");
                body += "for fn in (kernel_forward, kernel_backward):\n\
                    \x20   try:\n        fn(s)\n        assert False\n\
                    \x20   except RecantError as e:\n        assert e.stop == RecantStop.SAssert\n\
                    \x20   assert s == before\n";
            }
        }
    }
    batch.add(&bindgen_ok(file.path(), "python", "kernel", &[]), &body);
    for op in ["/", "%", "/$", "%$"] {
        batch.source(
            &format!("a b out\nprocedure main\nout += 1; out += a {op} b\n"),
            "s = KernelState(a=7, b=0, out=9)\nfor fn in (kernel_forward, kernel_backward):\n\
             \x20   before = deepcopy(s)\n    try:\n        fn(s)\n        assert False\n\
             \x20   except RecantError as e:\n        assert e.stop == RecantStop.SAssert\n\
             \x20   assert s == before\n",
        );
    }

    let rec_arr = examples_dir().join("../ed2027/record_arrays.rc");
    batch.add(
        &bindgen_ok(&rec_arr, "python", "kernel", &[]),
        "s = KernelState(); t = KernelState()\n\
         s.pts[0].x = 5; s.segs[0].a.y = 8; s.scene.pts[0].wide = 99\n\
         s.recant_slots[0] = 13; s.recant_flags[0] = 1\n\
         assert t == KernelState() and s.pts[1].x == 0 and s.segs[1].a.y == 0\n\
         for index, expected in ((0, 44), (1, 38)):\n\
         \x20   s = KernelState(index=index, out=6, wide=4294967295)\n\
         \x20   s.pt.x = 99; s.pt.wide = 18446744073709551615; s.modes[index].p0 = 7\n\
         \x20   before = deepcopy(s); kernel_forward(s)\n\
         \x20   assert s.out == expected and s.wide == 8589934592\n\
         \x20   assert s.pts[index].wide == 4294967297 and s.segs[index].a.y == 9\n\
         \x20   assert s.scene.pts[index].x == 11 and s.modes[index].tag == 1\n\
         \x20   assert s.modes[index].p0 == 7\n\
         \x20   kernel_backward(s); assert s == before\n\
         for mutate in (lambda s: s.pts.pop(), lambda s: s.scene.pts.append(s.pt),\n\
         \x20              lambda s: s.recant_slots.clear(), lambda s: s.recant_flags.append(0)):\n\
         \x20   s = KernelState(); mutate(s); before = deepcopy(s)\n\
         \x20   for fn in (kernel_forward, kernel_backward):\n\
         \x20       try:\n            fn(s)\n            assert False\n\
         \x20       except RecantError as e:\n            assert e.stop == RecantStop.SMem\n\
         \x20       assert s == before\n",
    );
    batch.source(
        "edition \"2027\"\ngrid: [[i64; 2]; 2]\nfn main() { grid[1][1] -= 1 }",
        "s = KernelState(); t = KernelState(); s.grid[0][0] = -9223372036854775808\n\
         before = deepcopy(s); kernel_forward(s)\n\
         assert s.grid == [[-9223372036854775808, 0], [0, -1]] and t.grid == [[0, 0], [0, 0]]\n\
         kernel_backward(s); assert s == before\ns.grid[1].append(0); before = deepcopy(s)\n\
         try:\n    kernel_forward(s)\n    assert False\n\
         except RecantError as e:\n    assert e.stop == RecantStop.SMem\nassert s == before\n",
    );
    batch.source(
        "edition \"2027\"\nstruct Tuple287533322C69363429 { x: u32 }\n\
         user: Tuple287533322C69363429\npair: (u32, i64)\nenum Mode { Idle, Add(u32) }\n\
         mode: Mode\nout: u32\n\
         fn main() { user.x += 3; pair.0 += 7; pair.1 -= 1; \
         match mode { Mode::Idle => {}, Mode::Add(x) => { out += x } } }",
        "s = KernelState(); s.mode.tag = 1; s.mode.p0 = 11; before = deepcopy(s)\n\
         kernel_forward(s)\n\
         assert s.user.x == 3 and s.pair.f0 == 7 and s.pair.f1 == -1 and s.out == 11\n\
         assert type(s.user) is not type(s.pair)\nkernel_backward(s); assert s == before\n",
    );
    let kw_rc = Temp::with("python-keywords.rc", "x\nprocedure main\nx += 1");
    for kw in [
        "from", "def", "class", "in", "is", "pass", "lambda", "None", "True", "False", "match",
        "case",
    ] {
        let mut ty = kw.to_owned();
        ty[..1].make_ascii_uppercase();
        batch.add(
            &bindgen_ok(kw_rc.path(), "python", kw, &[]),
            &format!(
                "s = {ty}State()\n{kw}_forward(s)\nassert s.x == 1\n\
                 {kw}_backward(s)\nassert s.x == 0\n"
            ),
        );
    }
    batch.source(
        "struct class { in, def, is, pass, lambda, None, True, False, case, field }\n\
         struct class data\nprocedure main\n\
         data.in += 1; data.def += 2; data.is += 3; data.pass += 4; data.lambda += 5; \
         data.None += 6; data.True += 7; data.False += 8; data.case += 9; data.field += 10\n",
        "s = KernelState(); before = deepcopy(s); kernel_forward(s)\n\
         assert [getattr(s.data, '_recant_' + f) for f in ('in', 'def', 'is', 'pass', 'lambda', \
         'None', 'True', 'False', 'case')] == list(range(1, 10))\n\
         assert s.data.field == 10\nkernel_backward(s); assert s == before\n",
    );
    batch.source(
        "edition \"2027\"\nstruct Box { data: [u32; 2] }\nrecord: Box\nx: u32\ngate: u32\n\
         fn main() { x += 1; record.data[0] += 3; assert gate == 0; \
         record.data[1] += 4; x += 2 }",
        "assert [int(s) for s in RecantStop] == [1, 2, 3, 4, 5, 6]\n\
         for fn in (kernel_forward, kernel_backward):\n\
         \x20   s = KernelState(x=9, gate=1); s.record.data = [7, 8]; before = deepcopy(s)\n\
         \x20   try:\n        fn(s)\n        assert False\n\
         \x20   except RecantError as e:\n        assert e.stop == RecantStop.SAssert\n\
         \x20   assert s == before and s.record.data == [7, 8]\n\
         s = KernelState(); s.recant_flags[0] = 3; before = deepcopy(s)\n\
         try:\n    kernel_forward(s)\n    assert False\n\
         except RecantError as e:\n    assert e.stop == RecantStop.SCheck\nassert s == before\n",
    );
    batch.source(
        "edition \"2027\"\na: i32\nb: i32\nq: i32\nr: i32\nfn main() { q += a /$ b; r += a %$ b }",
        "for a, b, q, r in [(-7, 2, -3, -1), (7, -2, -3, 1), (-2147483648, 1, -2147483648, 0)]:\n\
         \x20   s = KernelState(a=a, b=b); before = deepcopy(s); kernel_forward(s)\n\
         \x20   assert (s.q, s.r) == (q, r)\n    kernel_backward(s); assert s == before\n",
    );
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_python_batch() {
    let mut batch = PyBatch::new();
    push_core(&mut batch);
    consts::push_vectors_and_consts(&mut batch);
    cases::push_validation_and_tagged(&mut batch);
    batch.finish();
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_python_rejects_reserved_names() {
    for keyword in ["from", "match"] {
        let invalid = Temp::with("reserved.rc", &format!("{keyword}\nprocedure main\nskip"));
        let result = recant(&[
            "bindgen",
            invalid.path().to_str().unwrap(),
            "--lang",
            "python",
        ]);
        assert_eq!(result.code, Exit::Diagnostics);
        assert!(result.out.is_empty());
    }
}

fn bindgen_tagged(file: &Path, lang: &str, extra: &[&str]) -> crate::support::Ran {
    let mut args = vec![
        "bindgen",
        file.to_str().unwrap(),
        "--lang",
        lang,
        "--name",
        "kernel",
    ];
    args.extend(extra);
    recant(&args)
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_tagged_python_zero_burn_check_and_json() {
    let dir = Dir::new("bindgen-tagged-python-flags");
    let file = cases::tagged_fixture(&dir, cases::TAGGED_MAIN);
    let r = bindgen_tagged(&file, "py", &["--zero-burn", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("\"status\":\"generated\""), "{r:?}");
    assert!(r.out.contains("\"burn_sites\":0"), "{r:?}");
    let burning = cases::TAGGED_MAIN.replace("  retag states[i]", "  burn i\n  retag states[0]");
    let burn_dir = Dir::new("bindgen-tagged-python-burn");
    let burn = cases::tagged_fixture(&burn_dir, &burning);
    let r = bindgen_tagged(&burn, "python", &["--zero-burn"]);
    assert_ne!(r.code, Exit::Ok, "{r:?}");
    assert!(r.err.contains("--zero-burn failed"), "{r:?}");
    assert!(r.out.is_empty(), "{r:?}");
    let out = dir.write("bindings.py", &bindgen_ok(&file, "python", "kernel", &[]));
    let out_s = out.to_str().unwrap();
    let r = bindgen_tagged(&file, "py", &["--out", out_s, "--check", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("\"status\":\"up-to-date\""), "{r:?}");
    let r = bindgen_tagged(
        &file,
        "py",
        &["--out", out_s, "--check", "--diff", "--consts"],
    );
    assert_ne!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("+LIMIT: int = 7") || r.err.contains("+LIMIT: int = 7"));
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_tagged_python_rejects_mangled_class_collisions() {
    for local in [
        "struct other_Mode { z: u32 }",
        "enum other_Mode { A, B(u32) }",
        "struct other_Point { z: u32 }",
    ] {
        let ty = local.split_whitespace().nth(1).unwrap();
        let src =
            cases::TAGGED_MAIN.replacen("h: Holder", &format!("{local}\nloc: {ty}\nh: Holder"), 1);
        let dir = Dir::new("bindgen-tagged-python-collide");
        let file = cases::tagged_fixture(&dir, &src);
        for lang in ["python", "py"] {
            let r = bindgen_tagged(&file, lang, &[]);
            assert_ne!(r.code, Exit::Ok, "{local} {lang}: {r:?}");
            assert!(
                r.err.contains(&format!("duplicate host record name {ty}")),
                "{local} {lang}: {r:?}"
            );
            assert!(r.out.is_empty(), "{local} {lang}: {r:?}");
        }
    }
}
