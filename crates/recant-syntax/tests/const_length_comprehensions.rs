#![doc = "Const comprehension array-length endpoints and symbolic shape preservation."]
use recant_syntax::parse_checked;

fn accept(decls: &str) {
    let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}\n");
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn fir_windows_and_polyphase_length_endpoints() {
    accept(
        r#"
const fn fir<const K: u32>(window: [i32; K], taps: [i32; K]) -> i32 {
  let mut acc: i32 = 0
  for j in 0..K {
    acc += window[j] * taps[K - 1 - j]
  }
  (acc + 16384) >>$ 15
}
const fn ch_len<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in (P..len(frames)).step_by(S)]
}
const fn ch_method<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in (P..frames.len()).step_by(S)]
}
const fn ch_inc<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in (P..=(len(frames) - 1)).step_by(S)]
}
const fn ch_inc_method<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in (P..=(frames.len() - 1)).step_by(S)]
}
const fn ch_arith<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in (P..(len(x) - K + 1)).step_by(S)]
}
const fn ch_arith_method<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in (P..(x.len() - K + 1)).step_by(S)]
}
const fn ch_sr<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in (P..len(frames)).step_by(S).rev()]
}
const fn ch_rs<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {
  let frames = x.windows::<K>()
  [fir::<_>(frames[i], h) for i in (P..frames.len()).rev().step_by(S)]
}
const fn phase_len<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..len(bank)).step_by(S)]
}
const fn phase_method<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..bank.len()).step_by(S)]
}
const fn phase_paren<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..(len(bank))).step_by(S)]
}
const fn phase_copy<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  let copy = bank
  [bank[i] for i in (P..len(copy)).step_by(S)]
}
const fn phase_lift<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  let t = [bank[i] for i in (P..N).step_by(S)]
  [t[i] for i in 0..len(t)]
}
const fn phase_lift_method<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  let t = [bank[i] for i in (P..N).step_by(S)]
  [t[i] for i in 0..t.len()]
}
const SIGNAL: [i32; 64] = [-11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0, -5100, 3600, -1500, 7200, 2100, -3000, 5700, 600, -4500, 4200, -900, 7800, 2700, -2400, 6300, 1200, 9900, 4800, -900, 7200, 1500, 9600, 3900, -1800, 6300, 600, 8700, 3000, -2700, 5400, -300, -6000, 2100, -3600, 4500, -1200, -6900, 1200, -4500, 3600, -2100, -7800, 300, -5400, 2700, -3000, -8700, -600, -6300]
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const WANT_A: [i32; 17] = [-1707, -984, -177, 757, 975, 772, 1248, 2116, 2709, 2788, 2498, 2138, 865, -407, -753, -1057, -1361]
const WANT_B: [i32; 16] = [-1523, -673, 177, 984, 865, 746, 1568, 2403, 2870, 2738, 2416, 1728, 371, -565, -785, -1131]
const WANT_C: [i32; 16] = [-1169, -362, 488, 959, 755, 973, 1931, 2649, 2795, 2539, 2295, 1360, 3, -680, -984, -1330]
const assert ch_len::<_, _, 0, 3>(SIGNAL, H) == WANT_A
const assert ch_len::<64, 16, 1, 3>(SIGNAL, H) == WANT_B
const assert ch_len::<_, _, 2, 3>(SIGNAL, H) == WANT_C
const assert ch_method::<_, _, 0, 3>(SIGNAL, H) == WANT_A
const assert ch_inc::<_, _, 1, 3>(SIGNAL, H) == WANT_B
const assert ch_inc_method::<_, _, 2, 3>(SIGNAL, H) == WANT_C
const assert ch_arith::<_, _, 0, 3>(SIGNAL, H) == WANT_A
const assert ch_arith_method::<_, _, 1, 3>(SIGNAL, H) == WANT_B
const assert ch_sr::<_, _, 1, 3>(SIGNAL, H) == WANT_B.reverse()
const assert ch_rs::<_, _, 1, 3>(SIGNAL, H)[0] == WANT_A[16]
const assert ch_rs::<_, _, 1, 3>(SIGNAL, H)[15] == WANT_A[1]
const assert phase_len::<_, 0, 3>(H) == [-300, 500, 3200, 3200, 500, -300]
const assert phase_method::<_, 1, 3>(H) == [-200, 1300, 3700, 2300, 0]
const assert phase_paren::<_, 2, 3>(H) == [0, 2300, 3700, 1300, -200]
const assert phase_copy::<_, 0, 3>(H) == [-300, 500, 3200, 3200, 500, -300]
const assert phase_lift::<_, 1, 3>(H) == [-200, 1300, 3700, 2300, 0]
const assert phase_lift_method::<_, 2, 3>(H) == [0, 2300, 3700, 1300, -200]
"#,
    );
}

#[test]
fn symbolic_identity_concrete_combinators_grids_and_branches() {
    let source = r#"edition "2027"
struct Bank<const N: u32> { taps: [i32; N] }
const fn dot<const K: u32>(a: [i32; K], b: [i32; K]) -> i32 {
  let mut acc: i32 = 0
  for i in 0..K { acc += a[i] * b[i] }
  acc
}
const fn bump(n: u32) -> u32 { n + 1 }
const fn copy_len<const N: u32>(bank: [i32; N]) -> [i32; N] {
  [bank[i] for i in 0..len(bank)]
}
const fn copy_method<const N: u32>(bank: [i32; N]) -> [i32; N] {
  [bank[i] for i in 0..bank.len()]
}
const fn copy_rev<const N: u32>(bank: [i32; N]) -> [i32; N] {
  [bank[i] for i in (0..len(bank)).rev()]
}
const fn copy_method_rev<const N: u32>(bank: [i32; N]) -> [i32; N] {
  [bank[i] for i in (0..bank.len()).rev()]
}
const fn chained_id<const N: u32>(bank: [i32; N]) -> [i32; N] {
  let c = [bank[i] for i in 0..len(bank)]
  [c[i] for i in 0..c.len()]
}
const fn dot_with_n<const N: u32>(bank: [i32; N]) -> i32 {
  dot([bank[i] for i in 0..len(bank)], [bank[i] for i in 0..N])
}
const fn peel<const N: u32>(a: [i32; N + 1]) -> [i32; N] {
  [a[i] for i in 0..(len(a) - 1)]
}
const fn concrete_trim(a: [i32; 6]) -> [i32; 4] {
  [a[i] for i in 1..(a.len() - 1)]
}
const fn concrete_inclusive(a: [i32; 5]) -> [i32; 3] {
  [a[i] for i in (0..=(len(a) - 1)).step_by(2)]
}
const fn prefix_to_bank<const N: u32>(prefix: [i32; 2], bank: [i32; N]) -> [i32; N - 2] {
  [bank[i] for i in len(prefix)..len(bank)]
}
const fn direct_combinators<const N: u32, const K: u32>(x: [i32; N], y: [i32; K]) -> [i32; N + K] {
  let both = x.concat(y)
  [both[i] for i in 0..x.concat(y).len()]
}
const fn split_tail<const N: u32, const K: u32>(x: [i32; N]) -> [i32; N - K] {
  let (_, tail) = x.split_at::<K>()
  [tail[i] for i in 0..x.split_at::<K>().1.len()]
}
const fn take_id<const N: u32, const K: u32>(x: [i32; N]) -> [i32; K] {
  let head = x.take::<K>()
  [head[i] for i in 0..len(x.take::<K>())]
}
const fn grid_copy<const R: u32, const C: u32>(g: [[i32; C]; R]) -> [[i32; C]; R] {
  [[g[r][c] for c in 0..len(g[0])] for r in 0..len(g)]
}
const fn grid_method<const R: u32, const C: u32>(g: [[i32; C]; R]) -> [[i32; C]; R] {
  [[g[r][c] for c in 0..g[0].len()] for r in 0..g.len()]
}
const fn grid_rows<const R: u32, const C: u32>(g: [[i32; C]; R]) -> [[i32; C]; R] {
  [[row[c] for c in 0..len(row)] for row in g]
}
const fn branch_len<const P: u32, const N: u32>(a: [i32; N], flip: bool) -> [i32; N - P] {
  if flip {
    [a[i] for i in (P..len(a)).rev()]
  } else {
    [a[i] for i in P..=(a.len() - 1)]
  }
}
const fn cond_bound<const P: u32, const N: u32, const M: u32>(a: [i32; N], b: [i32; M]) -> [u32; M] {
  [i for i in 0..(if P == 0 { len(a) } else { b.len() })]
}
const fn bumped_bound<const N: u32>(a: [i32; N]) -> [u32; N + 1] {
  [i for i in 0..bump(a.len())]
}
const fn narrow_len<const N: u32>(a: [i32; N]) -> [u8; N] {
  [i for i in (0 as u8)..len(a)]
}
const fn window_row_len<const N: u32, const K: u32>(x: [i32; N]) -> [i32; K] {
  let frames = x.windows::<K>()
  [frames[0][j] for j in 0..len(frames[0])]
}
const fn deferred_lower_bound<const N: u32, const K: u32>(x: [i32; N]) -> [i32; 2] {
  let frames = x.windows::<K>()
  [frames[i][0] for i in (len(frames) - 2)..frames.len()]
}
const fn symbolic_lower_inc<const N: u32>(a: [i32; N]) -> [i32; 2] {
  [a[i] for i in (a.len() - 2)..=(len(a) - 1)]
}
const fn symbolic_lower_to_concrete<const N: u32>(a: [i32; N]) -> [u32; 6 - N] {
  [i for i in len(a)..6]
}
const B: Bank<6> = Bank::<6>::make([10, 20, 30, 40, 50, 60])
const G: [[i32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]
const assert copy_len([1, 2, 3, 4]) == [1, 2, 3, 4]
const assert copy_method([1, 2, 3, 4]) == [1, 2, 3, 4]
const assert copy_rev([1, 2, 3, 4]) == [4, 3, 2, 1]
const assert copy_method_rev([1, 2, 3, 4]) == [4, 3, 2, 1]
const assert chained_id([5, 6, 7]) == [5, 6, 7]
const assert dot_with_n([1, 2, 3]) == 14
const assert peel::<3>([10, 20, 30, 40]) == [10, 20, 30]
const assert concrete_trim([1, 2, 3, 4, 5, 6]) == [2, 3, 4, 5]
const assert concrete_inclusive([10, 20, 30, 40, 50]) == [10, 30, 50]
const assert prefix_to_bank([0, 0], [10, 20, 30, 40, 50]) == [30, 40, 50]
const assert direct_combinators([1, 2], [3, 4, 5]) == [1, 2, 3, 4, 5]
const assert split_tail::<_, 2>([10, 20, 30, 40, 50]) == [30, 40, 50]
const assert take_id::<_, 3>([10, 20, 30, 40]) == [10, 20, 30]
const assert grid_copy(G) == G && grid_method(G) == G && grid_rows(G) == G
const assert branch_len::<1, 4>([10, 20, 30, 40], false) == [20, 30, 40]
const assert branch_len::<1, 4>([10, 20, 30, 40], true) == [40, 30, 20]
const assert cond_bound::<1, 5, 3>([0; 5], [0; 3]) == [0, 1, 2]
const assert bumped_bound([9, 8, 7]) == [0, 1, 2, 3]
const assert narrow_len([1, 2, 3, 4]) == [0, 1, 2, 3]
const assert window_row_len::<_, 3>([10, 20, 30, 40, 50]) == [10, 20, 30]
const assert deferred_lower_bound::<_, 3>([10, 20, 30, 40, 50]) == [20, 30]
const assert symbolic_lower_inc([10, 20, 30, 40]) == [30, 40]
const assert symbolic_lower_to_concrete([10, 20, 30, 40]) == [4, 5]
const assert B.mirror() == [60, 50, 40, 30, 20, 10]
const assert B.phase::<1, 2>() == [20, 40, 60]
out: u32
impl<const N: u32> Bank<N> {
  const fn make(taps: [i32; N]) -> Self { Self { taps: taps } }
  const fn mirror(self) -> [i32; N] { [self.taps[i] for i in (0..len(self.taps)).rev()] }
  const fn phase<const P: u32, const S: u32>(self) -> [i32; (N - P + S - 1) / S] {
    [self.taps[i] for i in (P..self.taps.len()).step_by(S)]
  }
}
fn main() {}
"#;
    parse_checked(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn imported_module_and_old_edition_preserved() {
    let lib = r#"edition "2027"
const START: u32 = 1
const STEP: u32 = 2
const fn win_first<const N: u32, const K: u32>(x: [i32; N]) -> [i32; (N - K + STEP - START) / STEP] {
  let frames = x.windows::<K>()
  [frames[i][0] for i in (START..len(frames)).step_by(STEP)]
}
const fn win_last<const N: u32, const K: u32>(x: [i32; N]) -> [i32; (N - K + STEP - START) / STEP] {
  let frames = x.windows::<K>()
  [frames[i][K - 1] for i in (START..=(frames.len() - 1)).rev().step_by(STEP)]
}
"#;
    let main = r#"edition "2027"
import "win.rc" as win
const START: u32 = 99
const STEP: u32 = 99
const A = win::win_first::<_, 3>([10, 20, 30, 40, 50, 60])
const B = win::win_last::<_, 3>([10, 20, 30, 40, 50, 60])
const assert A == [20, 40] && B == [60, 40]
out: i32
fn main() { out += A[0] + B[0] }
"#;
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "win.rc" {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), main, &read)
        .unwrap_or_else(|e| panic!("{e:?}"));

    let legacy = "x\ny\nprocedure main x += y + 1\n";
    parse_checked(legacy).unwrap_or_else(|e| panic!("{e:?}"));
}
