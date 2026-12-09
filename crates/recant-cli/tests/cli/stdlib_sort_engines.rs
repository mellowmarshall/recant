use crate::bindgen_native::{NativeBatch, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

pub(super) type Case = (Vec<u32>, Option<Vec<u32>>);

pub(super) fn suite(
    batch: &mut NativeBatch,
    fields: &[(&str, &str, usize)],
    body: &str,
    cases: &[Case],
) {
    let mut source =
        String::from("edition \"2027\"\nimport \"std/sort.rc\" as sort\ninverse: u32\n");
    let mut paths = vec![("inverse".to_owned(), "u32")];
    let mut scalars = 1;
    for &(name, ty, len) in fields {
        if len == 0 {
            source += &format!("{name}: {ty}\n");
            paths.push((name.to_owned(), ty));
            scalars += 1;
        } else {
            source += &format!("{name}: [{ty}; {len}]\n");
            paths.extend((0..len).map(|i| (format!("{name}[{i}]"), ty)));
        }
    }
    source += &format!(
        "#[budget(erased_bits <= 0)]\nfn step() {{ {body} }}\n#[budget(erased_bits <= 0)]\nfn main() {{ if inverse == 0 {{ cant step() }} else {{ recant step() }} fi inverse == 0 }}\n"
    );
    let mut directed = Vec::new();
    for (before, after) in cases {
        for inverse in [0, 1] {
            let (a, b) = if inverse == 0 {
                (before, after.as_ref())
            } else {
                (
                    after.as_ref().unwrap_or(before),
                    after.as_ref().map(|_| before),
                )
            };
            let prefix = |v: &Vec<u32>| [vec![inverse], v.clone()].concat();
            directed.push((prefix(a), b.map(prefix)));
        }
    }
    let file = Temp::with("stdlib-sort.rc", &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
        .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0) as usize;
    let state = |v: &[u32]| {
        assert_eq!(v.len(), paths.len());
        let mut all = v[..scalars].to_vec();
        all.resize(parsed.program.vars.len(), 0);
        all.extend_from_slice(&v[scalars..]);
        all.resize(parsed.program.vars.len() + words, 0);
        all
    };
    for (before, after) in &directed {
        source += &format!(
            "// run: {:?} -> {} with fuel 1000000 with budget 1000000\n",
            state(before),
            after
                .as_ref()
                .map_or_else(|| "stop SAssert".into(), |v| format!("{:?}", state(v)))
        );
    }
    std::fs::write(file.path(), &source).unwrap();
    let path = file.path().to_str().unwrap();
    for args in [vec!["check", path], vec!["test", path, "--engine", "mir"]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
    }
    let module = recant_mir::lower::lower_contracted(&parsed).unwrap().0;
    let checked = recant_mir::wf::check(&module).unwrap();
    let pisa = recant_backend::compile_mem(&checked, words as u32).unwrap();
    for (before, after) in &directed {
        use recant_backend::exec::Outcome;
        use recant_emu::machine::Dir;
        let before = state(before);
        if let Some(after) = after {
            let after = state(after);
            for (start, end, dir) in [
                (&before, &after, Dir::Forward),
                (&after, &before, Dir::Backward),
            ] {
                assert_eq!(
                    pisa.run(pisa.load(start, dir), 1_000_000),
                    Outcome::Done(end.clone())
                );
            }
        } else {
            for dir in [Dir::Forward, Dir::Backward] {
                let Outcome::Assert(machine) = pisa.run(pisa.load(&before, dir), 1_000_000) else {
                    panic!("expected SAssert")
                };
                assert_eq!(pisa.store(&machine), before);
            }
        }
    }
    let id = batch.next_id();
    let c_prefix = format!("k{id}");
    let c_state = format!("K{id}State");
    let mut c_bind = String::new();
    let mut rs_bind = String::new();
    for lang in ["c", "rust", "python"] {
        let name = if lang == "c" {
            c_prefix.as_str()
        } else {
            "kernel"
        };
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", name]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        assert!(
            binding.out.len() < 800_000,
            "{lang}: {} bytes",
            binding.out.len()
        );
        if lang == "c" {
            c_bind = binding.out;
        } else if lang == "rust" {
            rs_bind = binding.out;
        } else {
            let py_body = host_body("python", &paths, &directed, "kernel", "KernelState");
            let file = Temp::with("sort.py", &format!("{}\n{py_body}", binding.out));
            native(
                Command::new("python3")
                    .args(["-I", "-S", "-B"])
                    .arg(file.path()),
            );
        }
    }
    let c_body = host_body("c", &paths, &directed, &c_prefix, &c_state);
    let rs_body = host_body("rust", &paths, &directed, "kernel", "KernelState");
    batch.push(&c_prefix, &c_bind, &c_body, &rs_bind, &rs_body);
}

fn host_body(
    lang: &str,
    paths: &[(String, &str)],
    cases: &[Case],
    prefix: &str,
    state_ty: &str,
) -> String {
    let rust = lang == "rust";
    let python = lang == "python";
    let rows = cases
        .iter()
        .map(|(before, after)| {
            let mut row = before.clone();
            row.extend(after.as_ref().unwrap_or(before));
            row.push(u32::from(after.is_none()));
            let (open, close) = if rust || python {
                ('[', ']')
            } else {
                ('{', '}')
            };
            format!(
                "{open}{}{close}",
                row.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
            )
        })
        .collect::<Vec<_>>()
        .join(",\n");
    let mut body = if python {
        format!("from copy import deepcopy\nfor row in [{rows}]:\n    s = KernelState()\n")
    } else if rust {
        format!("for row in [{rows}] {{ let mut s=KernelState::default();")
    } else {
        format!(
            "{{ const uint32_t rows[{}][{}]={{{rows}}}; for (unsigned i=0;i<{};i++) {{ const uint32_t *row=rows[i]; {state_ty} s={{0}};",
            cases.len(),
            paths.len() * 2 + 1,
            cases.len()
        )
    };
    for (i, (path, ty)) in paths.iter().enumerate() {
        body += &if python {
            let value = match *ty {
                "i32" => format!("(row[{i}] if row[{i}] < 2147483648 else row[{i}] - 4294967296)"),
                "bool" => format!("bool(row[{i}])"),
                _ => format!("row[{i}]"),
            };
            format!("    s.{path} = {value}\n")
        } else {
            format!("s.{path}=row[{i}];")
        };
    }
    let flag = paths.len() * 2;
    body += &if python {
        format!(
            "    before = deepcopy(s)\n    if row[{flag}] == 0:\n        assert kernel_forward(s) is None\n"
        )
    } else if rust {
        format!(
            "let before=s.clone(); if row[{flag}]==0 {{ assert_eq!(kernel_forward(&mut s),Ok(()));"
        )
    } else {
        format!("{state_ty} before=s; if(row[{flag}]==0) {{ assert({prefix}_forward(&s)==0);")
    };
    for (i, (path, _)) in paths.iter().enumerate() {
        let j = i + paths.len();
        body += &if python {
            format!("        assert (int(s.{path}) & 4294967295) == row[{j}]\n")
        } else if rust {
            format!("assert_eq!(s.{path} as u32,row[{j}]);")
        } else {
            format!("assert((uint32_t)s.{path}==row[{j}]);")
        };
    }
    body += &if python {
        "        assert kernel_backward(s) is None\n        assert s == before\n    else:\n        for fn in (kernel_forward, kernel_backward):\n            try:\n                fn(s)\n                assert False\n            except RecantError as e:\n                assert e.stop == RecantStop.SAssert\n            assert s == before\n".to_owned()
    } else if rust {
        "assert_eq!(kernel_backward(&mut s),Ok(()));assert_eq!(s,before); } else { assert_eq!(kernel_forward(&mut s),Err(RecantStop::SAssert));assert_eq!(s,before);assert_eq!(kernel_backward(&mut s),Err(RecantStop::SAssert));assert_eq!(s,before); }}".to_owned()
    } else {
        format!(
            "assert({prefix}_backward(&s)==0);assert(memcmp(&s,&before,sizeof(s))==0); }} else {{ assert({prefix}_forward(&s)==1);assert(memcmp(&s,&before,sizeof(s))==0);assert({prefix}_backward(&s)==1);assert(memcmp(&s,&before,sizeof(s))==0); }}}} }}\n"
        )
    };
    body
}
