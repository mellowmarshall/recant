use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const MIXED: &str = "edition \"2026\"
const K = 3
u8 x
i8 y
bool f
u16 h
i32 s
u32 r
w
array u8 a[4]
array i16 b[2]

procedure mix(u8 p, i8 q)
  p += K * 2;
  q -= 5;
  if q <$ 0 then
    p ^= 1
  fi q <$ 0

procedure main
  call mix(x, y);
  f ^= x > 7 && y <$ 3;
  local u16 t = 300 do
    h += t * 2 + (t >> 3)
  delocal t = 300;
  local i32 d = -7 do
    s += d * 3 - (d >>$ 1);
    s ^= ~d
  delocal d = -7;
  r rotl= x;
  r rotr= 5;
  for i = 0 to 3 do
    a[i] += x;
    w += i
  rof;
  b[1] -= 300;
  local v = h do
    w ^= h == v
  delocal v = h;
  if f then
    y += 1
  fi f;
  x ^= a[2];
  uncall mix(x, y)
";

const SIGNED: &str = "u8 lo
u8 hi
i16 acc
bool done
n
array i16 buf[4]

procedure step(i16 v, bool g)
  if g then
    v += 1000
  else
    v -= 1000
  fi g

procedure main
  from n == 0 do
    acc += 7;
    n += 1
  loop
    skip
  until n == 3;
  local u8 m2 = lo & 15 do
    hi ^= m2 << 2
  delocal m2 = lo & 15;
  for i = 0 to 3 do
    buf[i] += -(acc /$ 16) + (acc %$ 5);
    call step(acc, done)
  rof;
  done ^= hi >= 4 || lo == 255;
  acc <=> buf[1];
  assert !done || hi >= 4 || lo == 255
";

const WRAP: &str = "u8 a
u8 b
u16 c
u16 d
i8 e
i8 f
i16 g
i16 h
u8 n
u8 q8
u16 q16
i8 s8
i16 s16
bool k
u32 r
array u8 t[4]

procedure main
  q8 ^= (a + b) / 2;
  q8 += (a - b) % 7;
  q8 ^= (a * b) >> 3;
  q8 -= ((a + b) & (a - b)) >> 1;
  q8 += ((a + b) | 1) / 2;
  q8 ^= (a + b) & (a - b);
  q16 ^= (c + d) / 2 + ((c << 4) % 1000);
  q16 += (c * d) >> 8;
  k ^= (a + b) < a;
  k ^= (c + d) < c;
  k ^= a < (1 << (n & 15));
  s8 ^= (e + f) /$ 3;
  s8 += (e * f) >>$ 2;
  s8 -= ((e + f) & -1) >>$ 1;
  s8 += (e - f) %$ 5;
  k ^= -e <$ 0;
  s16 ^= (g + h) >>$ 4;
  s16 += (g * 3) /$ 7;
  s16 -= ~(g + h) >>$ 1;
  s16 ^= -g >>$ 15;
  k ^= (g + h) <$ g;
  k ^= (g << 1) == g + g;
  t[n + 3] += 1;
  r rotl= a + b
";

const STORES: [(&str, &[&str]); 3] = [
    (
        MIXED,
        &[
            "",
            "1,2,0,3,4,5,6,0,0,0,0,0,0",
            "200,250,1,65535,4294967295,7,9,0,0,0,0,0,0,1,2,3,4,5,6",
            "0,127,0,0,0,0,0,0,0,0,0,0,0,9,9,9,9,65000,4294967295",
            "1,2,0,3,4,5,6,1,0,0,0,0,0",
        ],
    ),
    (
        SIGNED,
        &[
            "",
            "1,2,3,0,0,0,0,0",
            "255,4,65535,0,0,0,0,0,10,20,30,40",
            "16,0,4294967290,1,0,0,0,0",
            "1,0,0,0,1,0,0,0",
        ],
    ),
    (
        WRAP,
        &[
            "",
            "250,10,65000,1000,100,100,30000,10000,253,0,0,0,0,0,1,0,0,0,0",
            "3,200,1000,65000,4294967168,4294967295,4294934528,4294967295,0,0,0,0,0,0,1,0,0,0,0",
            "255,255,65535,65535,127,127,32767,32767,254,0,0,0,0,0,1,0,0,0,0",
        ],
    ),
];

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_typed_scalars() {
    for (src, stores) in STORES {
        let file = Temp::with("typed.rc", src);
        let part = emitted(file.path()).expect("stage 1 accepts the program");
        let n = native(&part);
        for store in stores {
            let mut args = vec!["--fuel", "100000", "--budget", "100000"];
            if !store.is_empty() {
                args.extend(["--store", store]);
            }
            let mut all = vec!["run", file.path().to_str().expect("path")];
            all.extend(&args);
            let want = recant(&all);
            let got = exec(n.bin.path(), &args[4..]);
            assert_eq!(got.1, want.out.trim_end(), "{src}\n{store}");
            assert_eq!(got.0 == Some(0), want.code == Exit::Ok, "{store}: {want:?}");
            if want.code != Exit::Ok || store.is_empty() {
                continue;
            }
            let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
            let back = exec(n.bin.path(), &["--backward", "--store", &end]);
            let mut start: Vec<&str> = store.split(',').collect();
            start.resize(end.split(',').count(), "0");
            assert_eq!(back, (Some(0), format!("[{}]", start.join(", "))));
        }
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_typed_programs_where_the_rust_compiler_does() {
    let g = "u8 x\ni8 y\nbool f\nu16 h\ni16 k\nu32 r\ni32 s\nw\narray u8 a[4]\narray i16 b[4]\n";
    let main = format!("{g}procedure main\n");
    let cases = [
        format!("{main}  @x += 256\n"),
        format!("{main}  @x += y\n"),
        format!("{main}  @y += -129\n"),
        format!("{main}  @k -= 32768\n"),
        format!("{main}  @w += x\n"),
        format!("{main}  @x += r\n"),
        format!("{main}  @h += x + 1\n"),
        format!("{main}  w += 1 + (@y + k)\n"),
        format!("{main}  @x rotl= 1\n"),
        format!("{main}  @k rotr= 1\n"),
        format!("{main}  @r rotl= y\n"),
        format!("{main}  @s rotl= 32\n"),
        format!("{main}  @r rotl= f\n"),
        format!("{main}  @f += 1\n"),
        format!("{main}  @f ^= 2\n"),
        format!("{main}  @f ^= x\n"),
        format!("{main}  @x ^= h == 1\n"),
        format!("{main}  w += @y < 1\n"),
        format!("{main}  w += @x <$ 1\n"),
        format!("{main}  w += @f < f\n"),
        format!("{main}  w += @x == 256\n"),
        format!("{main}  w += @x == y\n"),
        format!("{main}  if @x then skip fi x\n"),
        format!("{main}  if x == 0 then skip fi @k\n"),
        format!("{main}  from @(y) do skip until y == 0\n"),
        format!("{main}  assert @h\n"),
        format!("{main}  h += @-(h)\n"),
        format!("{main}  x += @~h\n"),
        format!("{main}  w += @-f\n"),
        format!("{main}  w += @!x\n"),
        format!("{main}  f ^= @x && f\n"),
        format!("{main}  f ^= @f + f\n"),
        format!("{main}  w += @f << 1\n"),
        format!("{main}  k += @k >> 1\n"),
        format!("{main}  x += @x >>$ 1\n"),
        format!("{main}  h += @h << 16\n"),
        format!("{main}  w += @w << f\n"),
        format!("{main}  x += @x /$ 2\n"),
        format!("{main}  k += @k % 2\n"),
        format!("{main}  w += @f / 2\n"),
        format!("{main}  a[@y] += 1\n"),
        format!("{main}  x ^= a[@f]\n"),
        format!("{main}  @a[0] += 256\n"),
        format!("{main}  @b[0] rotl= 1\n"),
        format!("{main}  @w ^= a[1]\n"),
        format!("{main}  @k <=> a[1]\n"),
        format!("{main}  @x <=> h\n"),
        format!("{main}  local u8 t = @300 do skip delocal t = 300\n"),
        format!("{main}  local t = x do skip delocal t = @h\n"),
        format!("{main}  local t = k do @t += x delocal t = k\n"),
        format!("{main}  in_exch @x\n"),
        format!("{main}  in_exch @f\n"),
        format!("{g}procedure p(u8 c)\n  c += 1\nprocedure main\n  call p(@h)\n"),
        format!("{g}procedure p(u8 c, i8 d)\n  c += 1\nprocedure main\n  call p(x, @k)\n"),
        format!("{g}procedure p(c)\n  c += 1\nprocedure main\n  call p(@x)\n"),
        format!("{g}procedure p(u8 c)\n  @w += c\nprocedure main\n  call p(x)\n"),
        format!("{main}  for i = 0 to 3 do @x += i rof\n"),
        format!("edition @\"2025\"\n{main}  skip\n"),
        format!("{main}  @x += y + y\n"),
        format!("{main}  x += @y + x\n"),
        "w\nv\nprocedure main\n  w += @(1 >>$ v) + (1 >> v)\n".into(),
        "w\nv\nprocedure main\n  w += @((1 >>$ v)) + (1 >> v)\n".into(),
        "u8 x\nu8 x1\nprocedure main\n  x += @(x1 * 2) + 300\n".into(),
        format!("{main}  f ^= @x || (h /$ 2)\n"),
        format!("{main}  f ^= @x && (h /$ 2)\n"),
        format!("{main}  f ^= @x || h /$ 2\n"),
        format!("{main}  x += (@x + f) << f\n"),
        format!("{main}  if @y < 1 then x += 300 fi y < 1\n"),
        format!("{main}  from @y < 1 do x += 300 until y < 1\n"),
        format!("{main}  if f then @x += 300 fi y < 1\n"),
        format!(
            "{g}procedure p(u8 c)\n  c += 1\nprocedure main\n  if @y < 1 then call p(y) fi y <$ 1\n"
        ),
        "x\nedition @\"2026\"\nprocedure main\n  skip\n".into(),
        "edition \"2026\"\nedition @\"2026\"\nx\nprocedure main\n  skip\n".into(),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "{src}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_the_typed_neighbours_the_rust_compiler_accepts() {
    let g = "u8 x\ni8 y\nbool f\nu16 h\ni16 k\nu32 r\ni32 s\nw\narray u8 a[4]\narray i16 b[4]\n";
    let main = format!("{g}procedure main\n");
    for body in [
        "x += 255;\n  y -= -128;\n  k += 32767;\n  h ^= 65535",
        "x += 1 >> 7;\n  w += 1 >> x;\n  w += 1 << y",
        "r rotl= x;\n  s rotr= h;\n  w rotl= 31;\n  r rotr= 31",
        "f ^= 1;\n  f ^= x == 1;\n  f ^= (x < 3) && !(y <$ 0);\n  f ^= (h == 1) | (k ==1)",
        "w += (x == 1) + 1;\n  w ^= f == (x == 1)",
        "k += -k1;\n  s -= ~s1",
        "x ^= a[x1];\n  k <=> b[h];\n  a[r] += x;\n  b[0] -= k",
        "local t = x do h += 1 delocal t = x;\n  local bool g = y <$ 0 do skip delocal g = y <$ 0",
        "local u8 t = 255 do x += t delocal t = 255;\n  local t2 = 70000 do w += t2 delocal t2 = 70000",
        "if f then x += 1 fi f;\n  if y <$ 0 then k += 1 fi y <$ 0;\n  from f do skip until f",
        "s += s1 /$ 3 + (s1 %$ 3);\n  x += x1 / 3 + (x1 % 3);\n  k += -(k1 >>$ 2) + (~k1)",
        "in_exch r;\n  in_exch s;\n  in_exch w;\n  out_commit x;\n  burn f",
        "x <=> x1;\n  f <=> f1",
    ] {
        let src = format!(
            "{}u8 x1\ni16 k1\ni32 s1\nbool f1\nprocedure main\n  {body}\n",
            g
        );
        let f = Temp::with("accepted.rc", &src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert!(emitted(f.path()).is_some(), "{src}");
    }
    for src in [
        format!("edition \"2026\"\n{main}  x += 1\n"),
        format!(
            "{g}procedure p(u8 c, i16 d, e)\n  c += 1;\n  d -= 2;\n  e += 1\nprocedure main\n  call p(x, k, w);\n  uncall p(x, k, w)\n"
        ),
        format!("{g}procedure p(bool c)\n  if c then skip fi c\nprocedure main\n  call p(f)\n"),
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
fn stage1_prints_typed_forms_that_read_back_to_the_same_rmir() {
    let src = "edition \"2026\"\nu8 x\nbool f\narray i16 b[2]\nprocedure p(u8 c, d)\n  local i16 t = 0 do\n    t <=> b[1]\n  delocal t = 0;\n  c += 1\nprocedure main\n  local g = 1 do\n    call p(x, g)\n  delocal g = 1\n";
    let file = Temp::with("typed.rc", src);
    let o = run(stage1(Main::Print), file.path());
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let text = String::from_utf8(o.stdout).expect("utf-8");
    assert!(
        text.starts_with(
            "u8 x\nbool f\narray i16 b[2]\n\nprocedure p(u8 c, d)\n  local i16 t = 0 do\n"
        ),
        "{text}"
    );
    let out = Temp::with("printed.rc", &text);
    let again = run(stage1(Main::Print), out.path());
    assert_eq!(String::from_utf8_lossy(&again.stdout), text);
    let (a, b) = (
        recant(&["mir".as_ref(), file.path().as_os_str()]),
        recant(&["mir".as_ref(), out.path().as_os_str()]),
    );
    assert_eq!((a.code, &a.out), (Exit::Ok, &b.out), "{a:?} {b:?}");
}
