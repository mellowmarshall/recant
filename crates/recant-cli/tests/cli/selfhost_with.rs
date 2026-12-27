use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const FEISTEL: &str = "const ROT = 5
const MUL = 0x9E3779B9

struct Block { u32 l, u32 r }

struct Block b
array u32 keys[4]

procedure add_to(u32 x, u32 acc)
  acc += x

procedure round(struct Block s, u32 k)
  with
    let t: u32 = s.r + k;
    t rotl= ROT;
    let odd: bool = (t & 1) == 1;
    let f: u32 = 0;
    with let p = t * MUL do f ^= p end;
    if odd then call add_to(k, f) fi;
    for j = 1 to 2 do f += t rof
  do
    s.l ^= f
  end;
  s.l <=> s.r

procedure main
  for i = 0 to 3 do
    with
      let kw: u32 = 0;
      kw <=> keys[i]
    do
      call round(b, kw)
    end
  rof
";

const TOKENS: &str = "x y z w v
array a[3]

procedure bump(q)
  q += 1

procedure main
  with
    if x == 0 then x += 1 fi;
    for i = 0 to 2 do
      for j = 1 to 3 do
        if y == i + j then call bump(y) fi
      rof
    rof;
    with
      if z == 0 then z += 1 else z -= 1 fi
    do
      if w == 2 then w += 1 fi
    end;
    from v == 0 do v += 1 until v == 4
  do
    a[1] += x + y + z + w + v
  end;
  with
    for k = 0 to 40 do
      if x == k then x += 1 fi
    rof
  do
    a[2] ^= x
  end
";

const CALLS: &str = "x y z w
u8 c
array g[2]
array h[2]

procedure mix(p, q)
  q += p;
  q rotl= 3

procedure tally
  z += x

procedure main
  with
    let t = x + 1;
    let u8 n = 7;
    call mix(t, y);
    y <=> g[0];
    uncall tally;
    local s = t do
      y ^= s
    delocal s = t
  do
    c += n;
    h[1] += t + y;
    w ^= g[0]
  end;
  with let e = y do with let f = e + z do x += f end end
";

fn vars(file: &std::path::Path) -> Vec<String> {
    let mir = recant(&["mir".as_ref(), file.as_os_str()]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let first = mir.out.lines().next().expect("a vars line");
    first
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

fn rust_run(file: &std::path::Path, args: &[&str]) -> crate::support::Ran {
    let mut all = vec!["run", file.to_str().expect("path")];
    all.extend(args);
    all.extend(["--fuel", "100000", "--budget", "100000"]);
    recant(&all)
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_with_blocks_forward_and_backward() {
    for (src, globals, memory) in [(FEISTEL, 2, 4usize), (TOKENS, 5, 3), (CALLS, 5, 4)] {
        let file = Temp::with("with.rc", src);
        let part = emitted(file.path()).expect("stage 1 accepts the program");
        let names = vars(file.path());
        assert!(
            part.contains(&format!("#define RC_NVARS ((size_t){})", names.len())),
            "{part}"
        );
        let n = native(&part);
        for seed in [3u32, 11, 29] {
            let words: Vec<String> = (0..names.len())
                .map(|i| match i < globals {
                    true => (seed.wrapping_mul(i as u32 + 1) % 5).to_string(),
                    false => "0".to_owned(),
                })
                .chain((0..memory).map(|i| (seed * 7 + i as u32).to_string()))
                .collect();
            let store = words.join(",");
            let want = rust_run(file.path(), &["--store", &store]);
            let got = exec(n.bin.path(), &["--store", &store]);
            assert_eq!(got.1, want.out.trim_end(), "{src}\n{store}");
            assert_eq!(got.0 == Some(0), want.code == Exit::Ok, "{store}: {want:?}");
            if want.code != Exit::Ok {
                continue;
            }
            let end = got.1.trim_matches(['[', ']']).replace(" m [", ",");
            let end = end.replace(']', "").replace(", ", ",");
            let back = exec(n.bin.path(), &["--backward", "--store", &end]);
            let rust = rust_run(file.path(), &["--backward", "--store", &end]);
            assert_eq!(back.1, rust.out.trim_end(), "{src}");
            assert_eq!(back.0, Some(0), "{src}");
        }
        let nonzero: Vec<String> = (0..names.len() + memory)
            .map(|i| if i == globals { "1" } else { "0" }.to_owned())
            .collect();
        let store = nonzero.join(",");
        let want = rust_run(file.path(), &["--store", &store]);
        assert_eq!(want.out.trim_end(), "stop SAssert", "{src}");
        assert_eq!(exec(n.bin.path(), &["--store", &store]).1, "stop SAssert");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_lays_out_let_slots_and_branch_tokens_as_the_rust_compiler_does() {
    for (src, names) in [
        (
            FEISTEL,
            &["b__l", "b__r", "t", "odd", "f", "p", "j", "i", "kw"][..],
        ),
        (
            TOKENS,
            &[
                "x", "y", "z", "w", "v", "i", "j", "_arr", "k", "_arr_1", "$branch5", "$branch6",
                "$branch7", "$branch8",
            ][..],
        ),
        (
            CALLS,
            &["x", "y", "z", "w", "c", "t", "n", "s", "_arr", "e", "f"][..],
        ),
    ] {
        let file = Temp::with("with.rc", src);
        assert_eq!(vars(file.path()), names);
        let part = emitted(file.path()).expect("stage 1 accepts the program");
        assert!(
            part.contains(&format!("#define RC_NVARS ((size_t){})", names.len())),
            "{part}"
        );
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_with_programs_where_the_rust_compiler_does() {
    let g = "x y z\nu8 c\narray a[2]\n";
    let m = format!("{g}procedure main\n");
    let p = format!(
        "{g}procedure inc(p)\n  p += 1\nprocedure rd(p, q)\n  q += p\nprocedure bw\n  z += 1\nprocedure br\n  burn z\nprocedure deep\n  call br\nprocedure main\n"
    );
    let skips = vec!["skip"; 4096].join("; ");
    let lets: Vec<String> = (0..820).map(|i| format!("let t{i} = 0")).collect();
    let nested = format!(
        "{m}  with @{}with skip do skip end{} do skip end\n",
        "with ".repeat(12),
        " do skip end".repeat(12)
    );
    let cases = [
        format!("{m}  @let t = 1\n"),
        format!("{m}  with if x == 0 then @let t = 1 fi do skip end\n"),
        format!("{m}  with skip do @let t = 1 end\n"),
        format!("{m}  with local u = 0 do @let t = 1 delocal u = 0 do skip end\n"),
        format!("{m}  with let @x = 1 do skip end\n"),
        format!("{m}  with let t = 1; let @t = 2 do skip end\n"),
        format!("{m}  local t = 0 do with let @t = 1 do skip end delocal t = 0\n"),
        format!("{m}  for i = 0 to 1 do with let @i = 1 do skip end rof\n"),
        format!("{m}  with let t = 1 do with let @t = 2 do skip end end\n"),
        format!("{m}  with let t = @t + 1 do skip end\n"),
        format!("{m}  with let t = @u; let u = 1 do skip end\n"),
        format!("{m}  with let t = 1 do skip end;\n  y += @t\n"),
        format!("{m}  with let t: u8 = @x do skip end\n"),
        format!("{m}  with let t: u8 = @300 do skip end\n"),
        format!("{m}  with let u8 t = @256 do skip end\n"),
        format!("{m}  with let t: bool = @2 do skip end\n"),
        format!("{m}  with let t: u8 = 1 do @y += t end\n"),
        format!("{m}  with let t = 1 do @c += t end\n"),
        format!("{m}  with let t: @= 1 do skip end\n"),
        format!("{m}  with let t @1 do skip end\n"),
        format!("{m}  with @do skip end\n"),
        format!("{m}  with skip do skip@\n"),
        format!("{m}  with skip @skip do skip end\n"),
        format!("{m}  with skip do skip @rof\n"),
        format!("{m}  with let t = x do @t += 1 end\n"),
        format!("{m}  with y += x do @y += 1 end\n"),
        format!("{m}  with y += x do @x += 1 end\n"),
        format!("{m}  with y += x do z += 1; if z == 1 then @x += 1 fi z == 2 end\n"),
        format!("{m}  with y += x do for i = 0 to 1 do z += i; @y -= 1 rof end\n"),
        format!("{m}  with y += x do local t = 0 do @x <=> t delocal t = x end\n"),
        format!("{m}  with y ^= a[1] do @a[0] += 1 end\n"),
        format!("{m}  with y <=> a[1] do z ^= a[0]; @x <=> a[0] end\n"),
        format!("{m}  with y += x do with let t = 1 do @x += t end end\n"),
        format!("{m}  with with y += 1 do @y += 1 end do skip end\n"),
        format!("{m}  with y += 1; @burn x do skip end\n"),
        format!("{m}  with if x == 0 then @burn z fi x == 0 do skip end\n"),
        format!("{m}  with y += 1; @in_exch x do skip end\n"),
        format!("{m}  with y += 1; @out_commit x do skip end\n"),
        format!("{p}  with y += 1; @call br do skip end\n"),
        format!("{p}  with y += 1; @uncall deep do skip end\n"),
        format!("{p}  with call bw do @z += 1 end\n"),
        format!("{p}  with y += z do @call bw end\n"),
        format!("{p}  with y += z do skip; @uncall bw end\n"),
        format!("{p}  with call inc(y) do @call inc(y) end\n"),
        format!("{p}  with call rd(x, y) do @call rd(y, x) end\n"),
        format!("{p}  with call rd(x, y) do call rd(y, z); @call inc(x) end\n"),
        format!("{p}  with let t = 0; call rd(x, t) do @call inc(t) end\n"),
        format!("{m}  with y += 1; @burn x do skip end;\n  if x == 0 then x += 1 fi\n"),
        format!("{m}  @with {skips} do skip end\n"),
        nested,
        format!("{m}  @with {} do skip end\n", lets.join("; ")),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "{src}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_the_with_neighbours_the_rust_compiler_accepts() {
    let g = "x y z\nu8 c\narray a[2]\n";
    let m = format!("{g}procedure main\n");
    let p = format!(
        "{g}procedure inc(p)\n  p += 1\nprocedure rd(p, q)\n  q += p\nprocedure bw\n  z += 1\nprocedure main\n"
    );
    let skips = vec!["skip"; 4095].join("; ");
    let nested = format!(
        "{p}  with {}with skip do skip end{} do skip end\n",
        "with ".repeat(10),
        " do skip end".repeat(10)
    );
    for src in [
        format!("{m}  with let t = x + 1 do y += t; z ^= x end\n"),
        format!("{m}  with let t: u8 = c; let u8 v = 3; let w = 2 do y += w end\n"),
        format!("{m}  with let t: bool = x == 0 do if t then y += 1 fi end\n"),
        format!("{m}  with y += x do z += y end\n"),
        format!("{m}  with y ^= a[1] do z ^= a[0] end\n"),
        format!("{m}  with let t = 1 do with let u = t do y += u end end\n"),
        format!("{m}  with with let t = x do y += t end; let u = y do z += u end\n"),
        format!("{m}  with if x == 0 then x += 1 fi do y += x end\n"),
        format!("{m}  with for i = 0 to 3 do if x == i then x += 1 fi rof do y += x end\n"),
        format!("{m}  with local t = 1 do y += t delocal t = 1; let u = y do z += u end\n"),
        format!("{p}  with call inc(y); let t = y do call inc(z); call rd(t, x) end\n"),
        format!("{p}  with uncall rd(x, y) do call bw end\n"),
        format!("{p}  with {skips} do skip end\n"),
        nested,
        "x y\nprocedure p\n  with let t = x do y += t end\nprocedure main\n  call p;\n  with let t = 2 do uncall p end\n".into(),
        "x y\nprocedure p(q)\n  with let t = q do y += t end\nprocedure main\n  call p(x)\n".into(),
    ] {
        let f = Temp::with("accepted.rc", &src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_prints_with_blocks_that_read_back_to_the_same_rmir() {
    for src in [FEISTEL, TOKENS, CALLS] {
        let file = Temp::with("with.rc", src);
        let o = run(stage1(Main::Print), file.path());
        assert_eq!(o.status.code(), Some(0), "{o:?}");
        let text = String::from_utf8(o.stdout).expect("utf-8");
        assert!(text.contains("\n  with\n    "), "{text}");
        let out = Temp::with("printed.rc", &text);
        let again = run(stage1(Main::Print), out.path());
        assert_eq!(String::from_utf8_lossy(&again.stdout), text);
        let (a, b) = (
            recant(&["mir".as_ref(), file.path().as_os_str()]),
            recant(&["mir".as_ref(), out.path().as_os_str()]),
        );
        assert_eq!((a.code, &a.out), (Exit::Ok, &b.out), "{a:?} {b:?}");
    }
}
