#![doc = "Canonical formatting for const-generic array-length comprehension bounds."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

const MESSY: &str = r#"edition "2027"
const fn fir<const K:u32>(window:[i32;K],taps:[i32;K])->i32{let mut acc:i32=0;for j in 0..K{acc+=window[j]*taps[K-1-j]};(acc+16384)>>$15}
const fn ch_len<const N:u32,const K:u32,const P:u32,const S:u32>(x:[i32;N],h:[i32;K])->[i32;(N-K+S-P)/S]{let frames=x.windows::<K>();[fir::<_>(frames[i],h)for i in(P..len(frames)).step_by(S)]}
const fn ch_method<const N:u32,const K:u32,const P:u32,const S:u32>(x:[i32;N],h:[i32;K])->[i32;(N-K+S-P)/S]{let frames=x.windows::<K>();[fir::<_>(frames[i],h)for i in(P..frames . len ( )).step_by(S)]}
const fn ch_inc<const N:u32,const K:u32,const P:u32,const S:u32>(x:[i32;N],h:[i32;K])->[i32;(N-K+S-P)/S]{let frames=x.windows::<K>();[fir::<_>(frames[i],h)for i in(P..=(len(frames)-1)).rev().step_by(S)]}
const fn ch_arith<const N:u32,const K:u32,const P:u32,const S:u32>(x:[i32;N],h:[i32;K])->[i32;(N-K+S-P)/S]{let frames=x.windows::<K>();[fir::<_>(frames[i],h)for i in(P..(len(x)-K+1)).step_by(S).rev()]}
const fn phase_bank<const N:u32,const P:u32,const S:u32>(bank:[i32;N])->[i32;(N-P+S-1)/S]{[bank[i]for i in(P..len(bank)).step_by(S)]}
const fn grid_method<const R:u32,const C:u32>(g:[[i32;C];R])->[[i32;C];R]{[[g[r][c]for c in 0..g[0].len()]for r in 0..g.len()]}
const X:[i32;8]=[1000,2000,3000,4000,5000,6000,7000,8000]
const H:[i32;4]=[4096,8192,8192,4096]
const G:[[i32;3];2]=[[1,2,3],[4,5,6]]
const A=ch_len::<_,4,0,2>(X,H)
const B=ch_method::<8,4,1,2>(X,H)
const C=ch_inc::<_,_,0,2>(X,H)
const D=ch_arith::<_,_,0,2>(X,H)
const P=phase_bank::<_,0,2>(H)
const M=grid_method(G)
out:i32
fn main(){out+=A[0]+B[0]+C[0]+D[0]+P[0]+M[0][0]}
"#;

#[test]
fn const_length_comprehensions_format_idempotently_and_preserve_ast() {
    let formatted = format_str(MESSY).unwrap();
    for line in [
        "  [fir::<_>(frames[i], h) for i in (P..len(frames)).step_by(S)]\n",
        "  [fir::<_>(frames[i], h) for i in (P..frames.len()).step_by(S)]\n",
        "  [fir::<_>(frames[i], h) for i in (P..=(len(frames) - 1)).rev().step_by(S)]\n",
        "  [fir::<_>(frames[i], h) for i in (P..(len(x) - K + 1)).step_by(S).rev()]\n",
        "  [bank[i] for i in (P..len(bank)).step_by(S)]\n",
        "  [[g[r][c] for c in 0..g[0].len()] for r in 0..g.len()]\n",
    ] {
        assert!(formatted.contains(line), "{line}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(MESSY).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}
