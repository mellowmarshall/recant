use crate::selfhost_cgen::refuse_all;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::refused_at;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const DEPTH: [u32; 9] = [0, 1, 2, 3, 4, 5, 63, 64, 65];
const SMALL: [u32; 6] = [0, 1, 2, 3, 5, 7];
const REC: &str = "procedure r\n  if n == 0 then\n    skip\n  else\n";
const FI: &str = "  fi n == 0\n";

fn rust(path: &str, args: &[&str]) -> Option<(bool, String)> {
    let mut all = vec!["run", path];
    all.extend(args);
    all.extend(["--fuel", "1000000", "--budget", "1000000"]);
    let r = recant(&all);
    let out = r.out.trim_end().to_owned();
    (!out.contains("SFuel")).then_some((r.code == Exit::Ok, out))
}

fn runs_match(src: &str, globals: usize) -> (usize, usize) {
    let depths = if src.contains("branch") {
        &DEPTH[..6]
    } else {
        &DEPTH[..]
    };
    let f = Temp::with("recursion.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refuses {src}"));
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1;
    let (mut forward, mut backward) = (0, 0);
    for seed in 0..18 {
        let word = |i: usize| match i {
            0 => depths[seed % depths.len()],
            i if i < globals => SMALL[(i * 5 + seed * 3) % SMALL.len()],
            _ => 0,
        };
        let store: Vec<String> = (0..width).map(|i| word(i).to_string()).collect();
        let store = store.join(",");
        let args = ["--store", store.as_str()];
        let Some(want) = rust(path, &args) else {
            continue;
        };
        let (code, out) = exec(n.bin.path(), &args);
        assert_eq!((code == Some(0), out.clone()), want, "{src}\n{args:?}");
        forward += 1;
        if code == Some(0) {
            let end = out.replace(['[', ']', ' '], "");
            let back = ["--backward", "--store", end.as_str()];
            let want = rust(path, &back).expect("a backward run within fuel");
            let (code, got) = exec(n.bin.path(), &back);
            assert_eq!((code == Some(0), got), want, "{src}\n{end}");
            backward += 1;
        }
    }
    (forward, backward)
}

fn local(call: &str) -> String {
    format!(
        "n a\n{REC}    local k = n do\n      n -= 1;\n      {call};\n      n += 1;\n      a += k\n    delocal k = n\n{FI}"
    )
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_runs_recursive_calls_with_frames_like_recant_run() {
    let index = format!(
        "n branch\n{REC}    n -= 1;\n    for i = 1 to 2 do\n      branch += i;\n      uncall r\n    rof;\n    n += 1\n{FI}procedure main\n  call r\n"
    );
    let cycle = format!(
        "{}procedure q\n  call r\nprocedure main\n  call r\n",
        local("call q")
    );
    let arrays = "n a b\narray g[3]\narray branch[2]\nprocedure r\n  if n == 0 then\n    skip\n  else\n    local k = n do\n      n -= 1;\n      b <=> g[k & 1];\n      for i = 0 to 1 do\n        call r;\n        branch[i] += k\n      rof;\n      n += 1;\n      a += k\n    delocal k = n\n  fi n == 0\nprocedure main\n  call r;\n  uncall r\n";
    let nested = format!(
        "n a branch\n{REC}    local k = n do\n      local j = k * 2 do\n        n -= 1;\n        call r;\n        uncall r;\n        call r;\n        n += 1;\n        branch += j\n      delocal j = k * 2;\n      a += k\n    delocal k = n\n{FI}procedure main\n  call r\n"
    );
    let outside = format!(
        "n a\n{REC}    n -= 1;\n    call r;\n    n += 1;\n    a += 1\n{FI}procedure main\n  call r\n"
    );
    let leaf = "n a\nprocedure q\n  a += n\nprocedure p\n  local k = n do\n    call q\n  delocal k = n\nprocedure main\n  call p\n";
    let local = format!("{}procedure main\n  call r;\n  uncall r\n", local("call r"));
    for (src, globals) in [
        (local.as_str(), 2),
        (index.as_str(), 2),
        (cycle.as_str(), 2),
        (arrays, 3),
        (nested.as_str(), 3),
        (outside.as_str(), 2),
        (leaf, 2),
    ] {
        let (forward, backward) = runs_match(src, globals);
        assert!(forward >= 6 && backward >= 3, "{src}: {forward} {backward}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_runs_recursion_through_parameter_homes_like_recant_run() {
    let tri = "n acc z\nprocedure tri(k, a)\n  if k == 0 then\n    skip\n  else\n    local j = k - 1 do\n      call tri(j, a);\n      a += k\n    delocal j = k - 1\n  fi k == 0\nprocedure main\n  call tri(n, acc);\n  z ^= acc;\n  uncall tri(n, acc)\n";
    let flip = "n x y\nprocedure flip(c, u, v)\n  if c == 0 then\n    skip\n  else\n    u += c;\n    c -= 1;\n    call flip(c, v, u);\n    c += 1\n  fi c == 0\nprocedure main\n  call flip(n, x, y)\n";
    let pair = "n w\nstruct Pair { a, b }\nstruct Pair g\nprocedure walk(k, struct Pair s)\n  if k == 0 then\n    skip\n  else\n    s.a += k;\n    s.b += s.a;\n    k -= 1;\n    call walk(k, s);\n    k += 1\n  fi k == 0\nprocedure main\n  call walk(n, g);\n  w += g.b\n";
    let pingpong = "n e o\nprocedure ping(p, ev, od)\n  if p == 0 then\n    skip\n  else\n    p -= 1;\n    call pong(p, od, ev);\n    p += 1;\n    ev += p\n  fi p == 0\nprocedure pong(r, od, ev)\n  if r == 0 then\n    skip\n  else\n    r -= 1;\n    call ping(r, ev, od);\n    r += 1;\n    od += 2 * r\n  fi r == 0\nprocedure outer(t, u, v)\n  uncall ping(t, u, v)\nprocedure main\n  call ping(n, e, o);\n  call outer(n, o, e)\n";
    let down = "n a\nprocedure down(k)\n  if k == 0 then\n    skip\n  else\n    k -= 1;\n    call down(k);\n    k += 1;\n    a += 1\n  fi k == 0\nprocedure main\n  call down(n)\n";
    let mutual = "n a\nprocedure q(k)\n  if k == 0 then\n    skip\n  else\n    k -= 1;\n    a += 1;\n    call s(k);\n    k += 1\n  fi k == 0\nprocedure s(d)\n  call q(d)\nprocedure main\n  call q(n)\n";
    let unreached = "n a b\nstruct Pair { u, w }\nstruct Pair g\nprocedure p0(struct Pair s)\n  if n == 0 then\n    skip\n  else\n    n -= 1;\n    local k = n do\n      call p0(s)\n    delocal k = n;\n    n += 1\n  fi n == 0\nprocedure p1(x)\n  x += n\nprocedure main\n  call p1(a);\n  b += a\n";
    for (src, globals) in [
        (tri, 3),
        (flip, 3),
        (pair, 4),
        (pingpong, 3),
        (down, 2),
        (mutual, 2),
        (unreached, 5),
    ] {
        let (forward, backward) = runs_match(src, globals);
        assert!(forward >= 6 && backward >= 3, "{src}: {forward} {backward}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_recursion_errors_where_check_does() {
    refuse_all(&[
        format!(
            "{}procedure main\n  x <=> m[a];\n  call r\n",
            local("@call r").replace("n a\n", "n a x\n")
        ),
        format!(
            "{}procedure q\n  call r\nprocedure main\n  call r;\n  x ^= m[1]\n",
            local("@call q").replace("n a\n", "n a x\n")
        ),
        "n a\narray g[2]\nprocedure r(array h[2])\n  if n == 0 then\n    skip\n  else\n    n -= 1;\n    call @r(h);\n    n += 1\n  fi n == 0\nprocedure main\n  call r(g)\n".to_string(),
        "n a b\nprocedure r(x)\n  if n == 0 then\n    skip\n  else\n    n -= 1;\n    a += x;\n    call r(@a);\n    n += 1\n  fi n == 0\nprocedure main\n  call r(b)\n".to_string(),
        "n a b\nprocedure r(x, y)\n  if n == 0 then\n    skip\n  else\n    n -= 1;\n    call r(x, @x);\n    n += 1\n  fi n == 0\nprocedure main\n  call r(a, b)\n".to_string(),
        "n a\nprocedure r\n  call @main\nprocedure main\n  call r\n".to_string(),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_a_framed_recursive_call_inside_a_with_block() {
    let src = format!(
        "n a b\n{REC}    local k = n do\n      n -= 1;\n      with let t = a do\n        call r\n      end;\n      n += 1;\n      b += k\n    delocal k = n\n{FI}procedure main\n  call r\n"
    );
    let f = Temp::with("with-frame.rc", &src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    assert_eq!(refused_at(&src), src.find("call r\n"));
}
