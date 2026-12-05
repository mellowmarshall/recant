use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, recant};
use recant_ast::runs::{Outcome, outcome};
use recant_cli::exit::Exit;

#[derive(Clone, Copy, Debug)]
enum Op {
    Reverse,
    All,
    Rotate,
    Swap,
    Prefix,
    Xor,
}

impl Op {
    fn call(self) -> &'static str {
        match self {
            Self::Reverse => "slice::reverse(&mut a, &lo, &hi)",
            Self::All => "slice::reverse_all(&mut a)",
            Self::Rotate => "slice::rotate_left(&mut a, &lo)",
            Self::Swap => "slice::swap_ranges(&mut a, &lo, &hi, &count)",
            Self::Prefix => "slice::prefix_sum(&mut a, &hi)",
            Self::Xor => "slice::xor_range(&mut a, &src, &lo, &hi)",
        }
    }

    fn reference(
        self,
        a: &mut [u32],
        src: &[u32],
        lo: u32,
        hi: u32,
        count: u32,
        backward: bool,
    ) -> bool {
        let n = a.len() as u32;
        let valid = match self {
            Self::Reverse | Self::Xor => lo <= hi && hi <= n,
            Self::All => true,
            Self::Rotate => lo <= n,
            Self::Swap => {
                count <= n
                    && lo <= n - count
                    && hi <= n - count
                    && (lo + count <= hi || hi + count <= lo)
            }
            Self::Prefix => hi <= n,
        };
        if !valid {
            return false;
        }
        let (lo, hi, count) = (lo as usize, hi as usize, count as usize);
        match self {
            Self::Reverse => a[lo..hi].reverse(),
            Self::All => a.reverse(),
            Self::Rotate if backward => a.rotate_right(lo),
            Self::Rotate => a.rotate_left(lo),
            Self::Swap => {
                for i in 0..count {
                    a.swap(lo + i, hi + i);
                }
            }
            Self::Prefix if backward => {
                for i in (1..hi).rev() {
                    a[i] = a[i].wrapping_sub(a[i - 1]);
                }
            }
            Self::Prefix => {
                for i in 1..hi {
                    a[i] = a[i].wrapping_add(a[i - 1]);
                }
            }
            Self::Xor => {
                for i in lo..hi {
                    a[i] ^= src[i];
                }
            }
        }
        true
    }
}

#[test]
fn stdlib_slice_all_engines_boundaries_and_stops() {
    for n in [1usize, 4] {
        for op in [
            Op::Reverse,
            Op::All,
            Op::Rotate,
            Op::Swap,
            Op::Prefix,
            Op::Xor,
        ] {
            for backward in [false, true] {
                let direction = if backward { "recant" } else { "cant" };
                let source = format!(
                    "edition \"2027\"\nimport \"std/slice.rc\" as slice\nlo: u32\nhi: u32\ncount: u32\na: [u32; {n}]\nsrc: [u32; {n}]\n#[budget(erased_bits <= 0)]\nfn main() {{ {direction} {} }}\n",
                    op.call()
                );
                let file = Temp::with("stdlib-slice.rc", &source);
                let program = recant_syntax::parse_file_checked(file.path(), &source)
                    .unwrap_or_else(|d| panic!("{source}\n{d:?}"));
                let mut text = source.clone();
                let mut native = [String::new(), String::new()];
                let n32 = n as u32;
                for (lo, hi, count) in [
                    (0, 0, 0),
                    (0, 1, 1),
                    (0, n32, n32),
                    (n32, n32, 0),
                    (1, n32, 0),
                    (0, n32 / 2, n32 / 2),
                    (0, 0, 1),
                    (0, n32 + 1, 1),
                    (n32 + 1, 0, 0),
                    (u32::MAX, u32::MAX, 2),
                    (0, 0, u32::MAX),
                ] {
                    let a = [u32::MAX, 2, 7, 13][..n].to_vec();
                    let src = [3, 5, 11, 17][..n].to_vec();
                    let mut expected = a.clone();
                    let valid = op.reference(&mut expected, &src, lo, hi, count, backward);
                    let mut store = vec![lo, hi, count];
                    store.resize(program.vars.len(), 0);
                    let memory = [a.clone(), src.clone()].concat();
                    let end_memory = [expected.clone(), src.clone()].concat();
                    if valid {
                        text += &format!(
                            "// run: {store:?} m {memory:?} -> {store:?} m {end_memory:?} with fuel 4096 with budget 4096\n"
                        );
                    } else {
                        for engine in ["mir", "emu"] {
                            let result = recant(&[
                                "run",
                                file.path().to_str().unwrap(),
                                "--engine",
                                engine,
                                "--store",
                                &format!(
                                    "{} m {}",
                                    crate::support::csv(&store),
                                    crate::support::csv(&memory)
                                ),
                            ]);
                            assert_eq!(result.code, Exit::Stop, "{op:?}: {result:?}");
                            assert_eq!(
                                outcome(result.out.trim()),
                                Ok(Outcome::Stop("SAssert".into())),
                                "{result:?}"
                            );
                        }
                    }
                    for (index, lang) in ["c", "rust"].into_iter().enumerate() {
                        let rust = lang == "rust";
                        let body = &mut native[index];
                        *body += if rust {
                            "{ let mut s = KernelState::default();"
                        } else {
                            "{ KernelState s = {0};"
                        };
                        *body += &format!(
                            "s.lo={lo}{};s.hi={hi}{};s.count={count}{};",
                            if rust { "u32" } else { "u" },
                            if rust { "u32" } else { "u" },
                            if rust { "u32" } else { "u" }
                        );
                        for i in 0..n {
                            *body += &format!(
                                "s.a[{i}]={}{};s.src[{i}]={}{};",
                                a[i],
                                if rust { "u32" } else { "u" },
                                src[i],
                                if rust { "u32" } else { "u" }
                            );
                        }
                        if rust {
                            *body += "let before=s.clone();";
                        }
                        *body += if valid {
                            if rust {
                                "assert_eq!(kernel_forward(&mut s),Ok(()));"
                            } else {
                                "assert(kernel_forward(&s)==0);"
                            }
                        } else if rust {
                            "assert_eq!(kernel_forward(&mut s),Err(RecantStop::SAssert));assert_eq!(s,before);"
                        } else {
                            "assert(kernel_forward(&s)==1);"
                        };
                        if valid {
                            for i in 0..n {
                                *body += &if rust {
                                    format!(
                                        "assert_eq!(s.a[{i}],{}u32);assert_eq!(s.src[{i}],{}u32);",
                                        expected[i], src[i]
                                    )
                                } else {
                                    format!(
                                        "assert(s.a[{i}]=={}u && s.src[{i}]=={}u);",
                                        expected[i], src[i]
                                    )
                                };
                            }
                            *body += if rust {
                                "assert_eq!(kernel_backward(&mut s),Ok(()));assert_eq!(s,before);"
                            } else {
                                "assert(kernel_backward(&s)==0);"
                            };
                            if !rust {
                                for i in 0..n {
                                    *body += &format!(
                                        "assert(s.a[{i}]=={}u && s.src[{i}]=={}u);",
                                        a[i], src[i]
                                    );
                                }
                            }
                        }
                        *body += "}\n";
                    }
                }
                std::fs::write(file.path(), text).unwrap();
                let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
                assert_eq!(result.code, Exit::Ok, "{op:?} {backward}: {result:?}");
                for (index, lang) in ["c", "rust"].into_iter().enumerate() {
                    let binding = recant(&[
                        "bindgen",
                        file.path().to_str().unwrap(),
                        "--lang",
                        lang,
                        "--name",
                        "kernel",
                    ]);
                    assert_eq!(binding.code, Exit::Ok, "{binding:?}");
                    compile_with_c_flags(
                        lang,
                        &binding.out,
                        &native[index],
                        &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
                    );
                }
            }
        }
    }
}
