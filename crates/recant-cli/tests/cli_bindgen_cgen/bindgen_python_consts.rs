use super::PyBatch;
use crate::bindgen_fixtures::{
    OPT_CONSTS_VECTORS, PRNG_ECC_TR_KERNEL, PRNG_ECC_TR_PRIVATE, comp_consts_src, host_assignments,
    opt_consts_pair, prng_ecc_tr_states,
};
use crate::bindgen_vectors::{COMMITTED, Dir, Lane, bindgen_ok, mir_layout, mir_run, scalar_type};
use crate::support::{Temp, examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use recant_syntax::host_layout::Layout;

fn assign_py(paths: &[Option<Lane>], words: &[u32], layout: &Layout) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = "s = KernelState()\n".to_string();
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane else { continue };
        if lane.low {
            continue;
        }
        let value = if lane.high.is_some() {
            words[i - 1] as u64 | ((words[i] as u64) << 32)
        } else {
            words[i] as u64
        };
        let value = match scalar_type(&lane.path, layout) {
            "bool" => {
                if value != 0 {
                    "True".to_string()
                } else {
                    "False".to_string()
                }
            }
            "i8" => (value as i8).to_string(),
            "u8" => (value as u8).to_string(),
            "i16" => (value as i16).to_string(),
            "u16" => (value as u16).to_string(),
            "i32" => (value as i32).to_string(),
            "i64" => (value as i64).to_string(),
            _ => value.to_string(),
        };
        body += &format!("s.{} = {value}\n", lane.path);
    }
    body
}

fn compare_py(paths: &[Option<Lane>], words: &[u32]) -> String {
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let value = if lane.high.is_some() {
            format!("(s.{} >> 32)", lane.path)
        } else {
            format!("int(s.{})", lane.path)
        };
        body += &format!(
            "assert ({value} & 0xFFFFFFFF) == {want}, ({:?}, {value}, {want})\n",
            lane.path
        );
    }
    body
}

pub(super) fn push_vectors_and_consts(batch: &mut PyBatch) {
    let out_rc = Temp::with("python-output.rc", "x\nprocedure main\nx += 1");
    let full = bindgen_ok(out_rc.path(), "python", "kernel", &[]);
    assert_eq!(full, bindgen_ok(out_rc.path(), "py", "kernel", &[]));
    let alias_out = batch.dir.path().join("alias_out.py");
    let r = recant(&[
        "bindgen",
        out_rc.path().to_str().unwrap(),
        "--lang",
        "py",
        "--name",
        "kernel",
        "--out",
        alias_out.to_str().unwrap(),
    ]);
    assert_eq!((r.code, r.out.as_str()), (Exit::Ok, ""), "{r:?}");
    assert_eq!(std::fs::read_to_string(&alias_out).unwrap(), full);
    batch.raw(
        "import importlib.util, sys\nmodules = []\nfor name in ('first', 'second'):\n\
         \x20   spec = importlib.util.spec_from_file_location(name, ROOT / 'alias_out.py')\n\
         \x20   mod = importlib.util.module_from_spec(spec); sys.modules[name] = mod\n\
         \x20   spec.loader.exec_module(mod); modules.append(mod)\n\
         first, second = modules\na, b = first.KernelState(), second.KernelState()\n\
         first.kernel_forward(a); assert a.x == 1 and b.x == 0\n\
         second.kernel_forward(b); assert b.x == 1\n\
         first.kernel_backward(a); second.kernel_backward(b); assert a.x == b.x == 0\n",
    );

    let lib_src = "edition \"2027\"\nimport \"std/codec.rc\" as c\n\
        import \"std/galois.rc\" as g\nx: u32\ny: u32\na: u8\nb: u8\nproduct: u8\n\
        fn main() { cant c::zigzag_encode_u32(&x, &mut y); \
        cant g::gf256_mul_acc(&mut product, &a, &b) }";
    let lib_file = Temp::with("python-libraries.rc", lib_src);
    let (lib_mod, _, _) = mir_layout(lib_file.path());
    let lib_checked = recant_mir::wf::check(&lib_mod).unwrap();
    let mut start = vec![4_294_967_289, 0, 0x57, 0x83, 0];
    start.resize(lib_mod.vars.len(), 0);
    let mut end = start.clone();
    end[1] = 13;
    end[4] = 0xc1;
    let fwd = mir_run(&lib_checked, &start, false, 10_000, 10_000);
    assert_eq!(fwd, Outcome::Ok(end.clone()));
    let bwd = mir_run(&lib_checked, &end, true, 10_000, 10_000);
    assert_eq!(bwd, Outcome::Ok(start));
    batch.source(
        lib_src,
        "s = KernelState(x=4294967289, a=0x57, b=0x83); before = deepcopy(s)\n\
         kernel_forward(s); assert s.y == 13 and s.product == 0xc1\n\
         kernel_backward(s); assert s == before\n",
    );

    let mut checked_leaks = 0;
    for relative in COMMITTED.into_iter().chain([
        "../ed2027/const_fn_tables.rc",
        "../ed2027/strided_loops.rc",
        "scoped/tagged_state.rc",
    ]) {
        let file = examples_dir().join(relative);
        let src = std::fs::read_to_string(&file).unwrap();
        let (module, layout, paths) = mir_layout(&file);
        let checked = recant_mir::wf::check(&module).unwrap();
        let mut body = String::new();
        for run in runs(&src).unwrap() {
            let expected = mir_run(&checked, &run.start, false, run.fuel, run.budget);
            assert_eq!(expected, run.want, "{relative}");
            body += &assign_py(&paths, &run.start, &layout);
            body += "before = deepcopy(s)\n";
            match expected {
                Outcome::Ok(end) => {
                    body += "kernel_forward(s)\n";
                    body += &compare_py(&paths, &end);
                    match mir_run(&checked, &end, true, run.fuel, run.budget) {
                        Outcome::Ok(start) => {
                            assert_eq!(start, run.start);
                            body += "kernel_backward(s)\n";
                            body += &compare_py(&paths, &start);
                            body += "assert s == before\n";
                        }
                        Outcome::Stop(stop) => {
                            body += &format!(
                                "before = deepcopy(s)\ntry:\n    kernel_backward(s)\n\
                                 \x20   assert False\nexcept RecantError as e:\n\
                                 \x20   assert e.stop == RecantStop.{stop}\nassert s == before\n"
                            );
                        }
                    }
                }
                Outcome::Stop(stop) => {
                    body += &format!(
                        "try:\n    kernel_forward(s)\n    assert False\n\
                         except RecantError as e:\n    assert e.stop == RecantStop.{stop}\n\
                         assert s == before\n"
                    );
                }
            }
        }
        let generated = bindgen_ok(&file, "python", "kernel", &[]);
        let forbidden: &[&str] = match relative {
            "../ed2027/const_fn_tables.rc" => &["CRC", "POP", "crc32_entry", "popcount", "fib"],
            "../ed2027/const_records.rc" => &["ORIGIN", "LINE", "PTS", "PAIR", "offset"],
            "../ed2027/strided_loops.rc" => &["TABLE", "REVERSE", "stride", "sum"],
            _ => &[],
        };
        if !forbidden.is_empty() {
            checked_leaks += 1;
            for item in forbidden {
                assert!(!generated.contains(item), "leaked {item}");
            }
        }
        batch.add(&generated, &body);
    }
    assert_eq!(checked_leaks, 3);

    let cdir = Dir::new("py-consts");
    let (plain, opt) = opt_consts_pair(&cdir, "python", "plain", "kernel", false);
    assert!(opt.contains("ONE: tuple[int, ...] = (7,)\n") && opt.contains("ON: bool = True\n"));
    batch.dir.write("opt_plain.py", &plain);
    batch.dir.write("opt_kernel.py", &opt);
    let mut vecs = String::new();
    for v in OPT_CONSTS_VECTORS {
        vecs += &format!(
            "p = plain.PlainState(); o = kernel.KernelState()\n\
             p.x = o.x = {0}; p.y = o.y = {1}; p.a = o.a = {2}\n\
             plain.plain_forward(p); kernel.kernel_forward(o)\n\
             assert (p.x, p.y, p.a) == (o.x, o.y, o.a) and (o.x, o.y) == ({3}, {4})\n\
             plain.plain_backward(p); kernel.kernel_backward(o)\n\
             assert (p.x, p.y, o.x, o.y) == ({0}, {1}, {0}, {1})\n",
            v[0], v[1], v[2], v[3], v[4]
        );
    }
    batch.raw(&format!(
        "plain = load('opt_plain'); kernel = load('opt_kernel')\n\
         assert kernel.ROUNDS == 16 and kernel.MASK == 255 and kernel.LOW == -128\n\
         assert kernel.NEG == -2**31 and kernel.WIDE == 2**64 - 1 and kernel.MOST == -2**63\n\
         assert kernel.ON is True and kernel.OFF is False and kernel.ONE == (7,)\n\
         assert kernel.SBOX == (1, 2, 5, 10) and bytes(kernel.TAG) == b'OK'\n\
         assert kernel.forward == 5\n{vecs}"
    ));

    let comp_rc = cdir.write("comp.rc", &comp_consts_src(true));
    let comp_py = bindgen_ok(&comp_rc, "python", "kernel", &["--consts"]);
    for line in [
        "G2: tuple[tuple[int, ...], ...] = ((1, -2, 3), (-4, 5, -6))\n",
        "ONE: tuple[tuple[int, ...], ...] = ((42,),)\n",
        "T: tuple[int, int, bool] = (7, -9, True)\n",
        "from typing import NamedTuple as _recant_NamedTuple\nclass Tagged(_recant_NamedTuple):\n",
        "class Point(_recant_NamedTuple):\n    x: int\n    y: bool\n\
         ORIGIN: Point = Point(x=-3, y=True)\n",
        "C: int = 1\n",
    ] {
        assert!(comp_py.contains(line), "{line}\n{comp_py}");
    }
    assert_eq!(comp_py.matches("import NamedTuple").count(), 1, "{comp_py}");
    batch.dir.write("comp_kernel.py", &comp_py);
    batch.raw(
        "k = load('comp_kernel')\nhints = typing.get_type_hints(k)\n\
         assert hints['G2'] == tuple[tuple[int, ...], ...] and hints['ORIGIN'] is k.Point \
         and hints['PTS'] == tuple[k.Point, ...]\n\
         assert k.G2 == ((1, -2, 3), (-4, 5, -6))\n\
         assert k.G3 == (((1, 2), (3, 4)), ((5, 6), (7, 8)))\n\
         assert k.ORIGIN.x == -3 and k.ORIGIN.y is True and k.ORIGIN == (-3, True)\n\
         b = k.BIG\nassert (b.a, b.on, b.w, b.arr) == (2**32 - 1, True, -2**63, (9, 8))\n\
         assert b.p == k.Point(x=-2**15, y=False) and b.t == (255, True)\n\
         assert k.PTS == (k.Point(1, True), k.Point(-2, False)) and k.PTS[1].y is False\n\
         assert k.T == (7, -9, True) and k.PAIRS == ((1, -1), (2, -2))\n\
         assert k.ONE == ((42,),) and k.forward == ((2**64 - 1,), (0,))\n\
         assert k.C == 1 and k.CS == (0, 2, 1) and k.TAGGED == (k.Tagged(c=2, n=9),)\n\
         try:\n    k.ORIGIN.x = 1\n    raise SystemExit('mutable')\n\
         except AttributeError:\n    pass\n",
    );

    let prng_rc = Temp::with("std-prng-ecc-tr.rc", PRNG_ECC_TR_KERNEL);
    let prng_path = prng_rc.path().to_str().unwrap();
    let scoped = examples_dir().join("scoped");
    let mut prng_py = String::new();
    for lang in ["c", "cpp", "rust", "python", "go", "ts", "js"] {
        let out = bindgen_ok(prng_rc.path(), lang, "kernel", &[]);
        for leak in PRNG_ECC_TR_PRIVATE
            .iter()
            .copied()
            .chain([prng_path, scoped.to_str().unwrap()])
        {
            assert!(!out.contains(leak), "{lang} leaks {leak}");
        }
        let entry = match lang {
            "cpp" => "Stop forward(State& state)",
            "go" => "func Forward(s *State) Stop",
            _ => "kernel_forward",
        };
        assert!(out.contains(entry), "{lang}");
        if lang == "python" {
            prng_py = out;
        }
    }
    let mut prng_body = String::new();
    for (before, after) in prng_ecc_tr_states() {
        prng_body += &format!(
            "s = KernelState()\n{}start = deepcopy(s)\nwant = KernelState()\n{}\
             assert kernel_forward(s) is None\nassert s == want, (s, want)\n\
             assert kernel_backward(s) is None\nassert s == start\n",
            host_assignments(&before, "s", "", "\n"),
            host_assignments(&after, "want", "", "\n")
        );
    }
    batch.add(&prng_py, &prng_body);
}
