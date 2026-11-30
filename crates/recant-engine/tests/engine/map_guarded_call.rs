//! The automatic mapper (slice 8) on guarded `call`/`uncall` inside `if`
//! arms, Wave 2 parameterized-procedure examples
//! (`scoped/chacha_qr_proc.rc`, `scoped/param_swap_rot.rc`), 2D nested
//! counted `for` loops (standalone and inside guarded callees), and
//! fail-closed refusals (clobbering the `if` condition directly,
//! transitively or via swap; direct and mutual recursion in an arm;
//! unsound post-`if` and internal assertions; loop-index mutation; slot cap).

use crate::map::{QR, example};
use crate::map_loop::{check_one_and_two, parse_rc};
use recant_engine::map::{MapError, Unsupported, map, map_on};
use recant_mir::wf;
use recant_workloads::chacha20;
use recant_workloads::qgemm::Lcg;

fn rot_step_ref(u: &mut u32, v: &mut u32) {
    let t = (*v << 3) ^ (*v >> 5);
    *u = u.wrapping_add(!t);
    std::mem::swap(u, v);
}

fn pair_mix_ref(u: &mut u32, v: &mut u32) {
    for r in 0..=3u32 {
        rot_step_ref(u, v);
        *u = u.wrapping_add(r);
    }
}

#[test]
fn chacha_qr_proc_example_maps_on_one_pe_and_cluster() {
    let (_, module) = example("scoped/chacha_qr_proc");
    let c = wf::check(&module).expect("well formed");
    let recv = [0, 1, 2, 3, 4, 5, 6, 7];
    let mut g = Lcg(801);
    let rfc: Vec<u32> = QR.into_iter().chain(QR).collect();
    let v2: Vec<u32> = [1, 2, 3, 4].into_iter().chain(QR).collect();
    let lanes = vec![
        vec![rfc, v2, (0..8).map(|_| g.next_u32()).collect()],
        vec![
            vec![0; 8],
            vec![u32::MAX; 8],
            (0..8).map(|_| g.next_u32()).collect(),
        ],
    ];
    let golden = |s: &[u32]| {
        let (a0_out, _, _, _) = chacha20::quarter_round(s[0], s[1], s[2], s[3]);
        let (a1, b1, c1, d1) = chacha20::quarter_round(s[4], s[5], s[6], s[7]);
        Some(vec![s[0], s[1], s[2], s[3], a1, b1, c1, d1, s[8] ^ a0_out])
    };
    let rfc_start: Vec<u32> = QR.into_iter().chain(QR).chain([0]).collect();
    assert_eq!(
        golden(&rfc_start).expect("rfc"),
        vec![
            0x1111_1111,
            0x0102_0304,
            0x9b8d_6f43,
            0x0123_4567,
            0xea2a_92f4,
            0xcb1c_f8ce,
            0x4581_472e,
            0x5881_c4bb,
            0xea2a_92f4,
        ]
    );
    let ((m1, _), (m2, a2)) =
        check_one_and_two("scoped/chacha_qr_proc", &c, &recv, &lanes, &golden);
    assert_eq!(m1.regs, vec![(9, 0, 0)]);
    assert_eq!(m1.sent, vec![0, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(m1.iteration.len(), 54);
    assert_eq!(m1.plan.config.cycles(), 162);
    assert_eq!(m1.plan.config.segments.len(), 1);
    assert_eq!(m1.plan.config.repeat, 1);
    assert_eq!(m2.regs, vec![(5, 0, 1), (4, 0, 1)]);
    assert_eq!(m2.iteration.len(), 63);
    assert_eq!(m2.plan.config.cycles(), 189);
    assert_eq!(m2.plan.config.segments.len(), 1);
    assert_eq!(m2.plan.config.repeat, 1);
    assert_eq!(a2.link_words, 60);
}

#[test]
fn param_swap_rot_example_maps_on_one_pe_and_cluster() {
    let (_, module) = example("scoped/param_swap_rot");
    let c = wf::check(&module).expect("well formed");
    let recv = [0, 1, 2, 3, 4];
    let mut g = Lcg(802);
    let lanes = vec![
        vec![
            vec![1, 2, 3, 4, 0],
            vec![10, 20, 30, 40, 0],
            (0..5).map(|_| g.next_u32()).collect(),
        ],
        vec![
            vec![0, 0, 0, 0, 0],
            vec![u32::MAX, 1, 2, u32::MAX, 9],
            (0..5).map(|_| g.next_u32()).collect(),
        ],
    ];
    let golden = |s: &[u32]| {
        let (mut x0, mut x1, y0, y1, mut tag) = (s[0], s[1], s[2], s[3], s[4]);
        pair_mix_ref(&mut x0, &mut x1);
        let (mut ay0, mut w) = (y0, y0 ^ y1);
        rot_step_ref(&mut ay0, &mut w);
        tag ^= ay0;
        let (mut by0, mut by1) = (y0, y1);
        pair_mix_ref(&mut by0, &mut by1);
        tag ^= by1;
        Some(vec![x0, x1, y0, y1, tag, 0, 0, 0])
    };
    assert_eq!(
        golden(&[1, 2, 3, 4, 0, 0, 0, 0]).expect("run1"),
        vec![3_225_418_759, 122_819, 3, 4, 115_590, 0, 0, 0]
    );
    assert_eq!(
        golden(&[10, 20, 30, 40, 0, 0, 0, 0]).expect("run2"),
        vec![3_225_410_193, 53_437, 30, 40, 243_203, 0, 0, 0]
    );
    let ((m1, _), (m2, a2)) =
        check_one_and_two("scoped/param_swap_rot", &c, &recv, &lanes, &golden);
    assert_eq!(m1.regs, vec![(8, 3, 1)]);
    assert_eq!(m1.sent, vec![0, 1, 2, 3, 4], "local/for slots stay in PE");
    assert_eq!(m1.iteration.len(), 108);
    assert_eq!(m1.plan.config.cycles(), 540);
    assert_eq!(m1.plan.config.segments.len(), 7);
    assert_eq!(m1.plan.config.repeat, 3);
    assert_eq!(m2.regs, vec![(4, 1, 2), (4, 2, 2)]);
    assert_eq!(m2.iteration.len(), 230);
    assert_eq!(m2.plan.config.cycles(), 1170);
    assert_eq!(m2.plan.config.segments.len(), 7);
    assert_eq!(m2.plan.config.repeat, 3);
    assert_eq!(a2.link_words, 696);
    assert!(matches!(
        map(&c, &[0, 1, 2, 3, 4, 5], &[vec![vec![1, 2, 3, 4, 0, 7]]]),
        Err(MapError::Assert { .. })
    ));
}

fn mix_fwd(a: &mut u32, b: &mut u32, mode: u32) {
    if mode != 0 {
        std::mem::swap(a, b);
        *a = a.rotate_left(5);
    } else {
        *b ^= (*a << 3) ^ 0x5a5a;
    }
    for r in 0..=2u32 {
        rot_step_ref(a, b);
        *a = a.wrapping_add(r);
    }
}

fn mix_bwd(a: &mut u32, b: &mut u32, mode: u32) {
    for r in (0..=2u32).rev() {
        *a = a.wrapping_sub(r);
        std::mem::swap(a, b);
        let t = (*b << 3) ^ (*b >> 5);
        *a = a.wrapping_sub(!t);
    }
    if mode != 0 {
        *a = a.rotate_right(5);
        std::mem::swap(a, b);
    } else {
        *b ^= (*a << 3) ^ 0x5a5a;
    }
}

#[test]
fn guarded_call_and_uncall_with_nested_if_and_loop_map_on_one_pe_and_cluster() {
    let src = "\
c sel x y
procedure step(u, v)
  local t = (v << 3) ^ (v >> 5) do
    u += ~t
  delocal t = (v << 3) ^ (v >> 5);
  u <=> v

procedure mix(a, b, mode)
  if mode then
    a <=> b;
    a rotl= 5
  else
    b ^= (a << 3) ^ 23130
  fi mode;
  for r = 0 to 2 do
    call step(a, b);
    a += r
  rof

procedure main
  if c then
    call mix(x, y, sel)
  else
    uncall mix(x, y, sel)
  fi c";
    let module = parse_rc(src);
    let c = wf::check(&module).expect("well formed");
    // All 4 (c, sel) branch combinations in one batch.
    let lanes = vec![
        vec![
            vec![1, 1, 0x1234_5678, 0x9abc_def0],
            vec![1, 0, 0x1234_5678, 0x9abc_def0],
            vec![0, 1, 0x1234_5678, 0x9abc_def0],
            vec![0, 0, 0x1234_5678, 0x9abc_def0],
        ],
        vec![
            vec![7, 3, 0, 0],
            vec![0, 0, u32::MAX, 42],
            vec![2, 0, 11, 22],
            vec![0, 5, 11, 22],
        ],
    ];
    let golden = |s: &[u32]| {
        let (cond, mode, mut x, mut y) = (s[0], s[1], s[2], s[3]);
        if cond != 0 {
            mix_fwd(&mut x, &mut y, mode);
        } else {
            mix_bwd(&mut x, &mut y, mode);
        }
        Some(vec![cond, mode, x, y, 0, 0])
    };
    let ((m1, _), (m2, a2)) = check_one_and_two("guarded_mix", &c, &[0, 1, 2, 3], &lanes, &golden);
    assert_eq!(m1.regs, vec![(6, 4, 3)]);
    assert_eq!(m1.sent, vec![0, 1, 2, 3], "local/for slots stay in PE");
    assert_eq!(m1.iteration.len(), 184);
    assert_eq!(m1.plan.config.cycles(), 980);
    assert_eq!(m1.plan.config.segments.len(), 5);
    assert_eq!(m1.plan.config.repeat, 4);
    assert_eq!(m2.regs, vec![(3, 2, 3), (3, 3, 4)]);
    assert_eq!(m2.iteration.len(), 306);
    assert_eq!(m2.plan.config.cycles(), 1660);
    assert_eq!(m2.plan.config.segments.len(), 5);
    assert_eq!(m2.plan.config.repeat, 4);
    assert_eq!(a2.link_words, 704);

    // Compound outer guard temp + nested compound inner guard on another site
    // (K=2): `x, y, out` live on site 0 and `c, anc` on site 1. The first call
    // to `bump(anc, y)` runs at `depths = [0, 1]`; the nested one runs with the
    // exact same callee, guard `At` on site 1 and `known`, but `depths = [1, 1]`
    // because `(x & 1) == 1` holds `r31` on site 0 (where `bump` allocates its
    // inner guard on `y`). Also exercises mirrored guarded `call`/`uncall`
    // keeping `anc` clean in the PE.
    let comp_src = "\
x y out c anc
procedure bump(u, v)
  if (v & 1) == 1 then
    u += v + 3
  else
    u ^= v + 7
  fi (v & 1) == 1

procedure main
  if (c & 1) == 1 then
    call bump(anc, y)
  else
    skip
  fi (c & 1) == 1;
  out ^= anc ^ x;
  if (c & 1) == 1 then
    uncall bump(anc, y)
  else
    skip
  fi (c & 1) == 1;
  if 1 then skip else skip fi anc == 0;
  if (x & 1) == 1 then
    if (c & 1) == 1 then
      call bump(anc, y);
      out ^= anc;
      uncall bump(anc, y);
      if 1 then skip else skip fi anc == 0
    else
      skip
    fi (c & 1) == 1
  else
    skip
  fi (x & 1) == 1";
    let cm = parse_rc(comp_src);
    let cc = wf::check(&cm).expect("well formed");
    let clanes = vec![
        vec![vec![11, 5, 0, 1], vec![10, 4, 0, 1], vec![11, 5, 0, 0]],
        vec![vec![7, 6, 3, 2], vec![7, 9, 3, 3], vec![0, 0, 0, 0]],
    ];
    let cgolden = |s: &[u32]| {
        let step = |u: u32, v: u32| {
            if (v & 1) == 1 {
                u.wrapping_add(v.wrapping_add(3))
            } else {
                u ^ v.wrapping_add(7)
            }
        };
        let anc = if (s[3] & 1) == 1 {
            step(s[4], s[1])
        } else {
            s[4]
        };
        let mut out = s[2] ^ anc ^ s[0];
        if (s[0] & 1) == 1 && (s[3] & 1) == 1 {
            out ^= step(s[4], s[1]);
        }
        Some(vec![s[0], s[1], out, s[3], s[4]])
    };
    let ((cm1, _), _) = check_one_and_two(
        "guarded_compound_depths",
        &cc,
        &[0, 1, 2, 3],
        &clanes,
        &cgolden,
    );
    assert_eq!(
        cm1.sent,
        vec![0, 1, 2, 3],
        "mirrored guarded call/uncall keeps anc clean in PE"
    );
}

fn grid_fwd(a: &mut u32, b: &mut u32) {
    for i in 0..=2u32 {
        for j in 0..=2u32 {
            *a = a.wrapping_add((*b ^ i).wrapping_add(j * 3));
            *b ^= *a >> 2;
        }
    }
}

fn grid_bwd(a: &mut u32, b: &mut u32) {
    for i in (0..=2u32).rev() {
        for j in (0..=2u32).rev() {
            *b ^= *a >> 2;
            *a = a.wrapping_sub((*b ^ i).wrapping_add(j * 3));
        }
    }
}

#[test]
fn nested_counted_loops_standalone_and_in_guarded_callee_map_on_one_pe_and_cluster() {
    // 1. Standalone 2D nested counted `for` loop (4 x 3 = 12 inner trips).
    let standalone = "\
a b
procedure main
  for i = 0 to 3 do
    for j = 0 to 2 do
      a += (b ^ i) + j * 5;
      b ^= a >> 1
    rof
  rof";
    let sm = parse_rc(standalone);
    let sc = wf::check(&sm).expect("wf");
    let mut g = Lcg(803);
    let slanes = vec![
        vec![vec![0, 0], vec![1, 2], vec![g.next_u32(), g.next_u32()]],
        vec![
            vec![u32::MAX, 7],
            vec![0x1234, 0x5678],
            vec![g.next_u32(), g.next_u32()],
        ],
    ];
    let sgolden = |s: &[u32]| {
        let (mut a, mut b) = (s[0], s[1]);
        for i in 0..=3u32 {
            for j in 0..=2u32 {
                a = a.wrapping_add((b ^ i).wrapping_add(j * 5));
                b ^= a >> 1;
            }
        }
        Some(vec![a, b, 0, 0])
    };
    let ((sm1, _), (sm2, sa2)) =
        check_one_and_two("nested_for_2d", &sc, &[0, 1], &slanes, &sgolden);
    assert_eq!(sm1.regs, vec![(4, 4, 1)]);
    assert_eq!(sm1.sent, vec![0, 1], "both loop indices stay in PE");
    assert_eq!(sm1.iteration.len(), 88);
    assert_eq!(sm1.plan.config.cycles(), 384);
    assert_eq!(sm1.plan.config.segments.len(), 9);
    assert_eq!(sm1.plan.config.repeat, 3);
    assert_eq!(sm2.regs, vec![(2, 1, 3), (2, 3, 0)]);
    assert_eq!(sm2.iteration.len(), 126);
    assert_eq!(sm2.plan.config.cycles(), 558);
    assert_eq!(sm2.plan.config.segments.len(), 9);
    assert_eq!(sm2.plan.config.repeat, 3);
    assert_eq!(sa2.link_words, 288);

    // 2. 2D nested counted `for` loop inside a guarded callee (forward and uncall).
    let guarded = "\
c a b
procedure grid(u, v)
  for i = 0 to 2 do
    for j = 0 to 2 do
      u += (v ^ i) + j * 3;
      v ^= u >> 2
    rof
  rof

procedure main
  if c then
    call grid(a, b)
  else
    uncall grid(a, b)
  fi c";
    let gm = parse_rc(guarded);
    let gc = wf::check(&gm).expect("wf");
    let glanes = vec![
        vec![vec![1, 10, 20], vec![0, 10, 20], vec![5, 0, 0]],
        vec![
            vec![0, u32::MAX, 1],
            vec![1, g.next_u32(), g.next_u32()],
            vec![0, g.next_u32(), g.next_u32()],
        ],
    ];
    let ggolden = |s: &[u32]| {
        let (cond, mut a, mut b) = (s[0], s[1], s[2]);
        if cond != 0 {
            grid_fwd(&mut a, &mut b);
        } else {
            grid_bwd(&mut a, &mut b);
        }
        Some(vec![cond, a, b, 0, 0])
    };
    let ((gm1, _), (gm2, ga2)) =
        check_one_and_two("guarded_nested_for_2d", &gc, &[0, 1, 2], &glanes, &ggolden);
    assert_eq!(gm1.regs, vec![(5, 3, 2)]);
    assert_eq!(gm1.sent, vec![0, 1, 2], "both loop indices stay in PE");
    assert_eq!(gm1.iteration.len(), 360);
    assert_eq!(gm1.plan.config.cycles(), 1566);
    assert_eq!(gm1.plan.config.segments.len(), 13);
    assert_eq!(gm1.plan.config.repeat, 3);
    assert_eq!(gm2.regs, vec![(3, 1, 4), (2, 2, 3)]);
    assert_eq!(gm2.iteration.len(), 548);
    assert_eq!(gm2.plan.config.cycles(), 2328);
    assert_eq!(gm2.plan.config.segments.len(), 13);
    assert_eq!(gm2.plan.config.repeat, 3);
    assert_eq!(ga2.link_words, 816);
}

#[test]
fn guarded_call_refusals_fail_closed() {
    let err_on = |src: &str, recv: &[usize], k: usize| {
        let m = parse_rc(src);
        let c = wf::check(&m).expect("wf");
        map_on(&c, recv, &[vec![vec![0; recv.len()]]], k).unwrap_err()
    };
    let asrt = |proc: &str| MapError::Assert { proc: proc.into() };
    let clobber_direct = "\
c x
procedure clobber
  c += 1
procedure main
  if c then call clobber else skip fi c";
    assert_eq!(err_on(clobber_direct, &[0, 1], 1), asrt("main"));
    assert_eq!(err_on(clobber_direct, &[0, 1], 2), asrt("main"));

    let clobber_trans = "\
c x
procedure leaf
  c ^= 1
procedure mid
  x += 2; call leaf
procedure main
  if c then call mid else skip fi c";
    assert_eq!(err_on(clobber_trans, &[0, 1], 1), asrt("main"));
    assert_eq!(err_on(clobber_trans, &[0, 1], 2), asrt("main"));

    let clobber_swap = "\
c x
procedure swp
  c <=> x
procedure main
  if c then call swp else skip fi c";
    assert_eq!(err_on(clobber_swap, &[0, 1], 1), asrt("main"));
    assert_eq!(err_on(clobber_swap, &[0, 1], 2), asrt("main"));

    let rec_direct = "\
c x
procedure rec
  if c then x += 1; call rec else skip fi c
procedure main
  call rec";
    assert_eq!(
        err_on(rec_direct, &[0, 1], 1),
        MapError::Unsupported(Unsupported::Recursion)
    );
    assert_eq!(
        err_on(rec_direct, &[0, 1], 2),
        MapError::Unsupported(Unsupported::Recursion)
    );
    let rec_mutual = "\
c x
procedure a
  if c then call b else skip fi c
procedure b
  x += 1; call a
procedure main
  call a";
    assert_eq!(
        err_on(rec_mutual, &[0, 1], 1),
        MapError::Unsupported(Unsupported::Recursion)
    );

    let unsound_post = "\
c x
procedure bump
  x += 1
procedure main
  if c then call bump else skip fi c;
  if 1 then skip else skip fi x == 1";
    assert_eq!(err_on(unsound_post, &[0], 1), asrt("main"));

    let bad_internal = "\
c x z
procedure needs_zero
  if 1 then skip else skip fi z == 0;
  x += 1
procedure main
  if c then call needs_zero else skip fi c";
    assert_eq!(err_on(bad_internal, &[0, 1, 2], 1), asrt("needs_zero"));

    let clobber_loop = "\
c x i
procedure bump_i
  i += 1
procedure main
  from i == 0 do
    if c then call bump_i else skip fi c;
    x += 1
  loop i += 1 until i == 3";
    assert_eq!(
        err_on(clobber_loop, &[0, 1], 1),
        MapError::Control {
            proc: "main".into()
        }
    );

    // Memoized doubling guarded call chain hits MAX_OPS cleanly in O(depth).
    let mut big = String::from("c x\nprocedure p0\n  x += 1\n");
    for i in 1..=14 {
        big.push_str(&format!(
            "procedure p{i}\n  call p{prev}; call p{prev}\n",
            prev = i - 1
        ));
    }
    big.push_str("procedure main\n  if c then call p14 else skip fi c\n");
    assert!(matches!(
        err_on(&big, &[0, 1], 1),
        MapError::TooLong { ops } if ops > 4096
    ));
}
