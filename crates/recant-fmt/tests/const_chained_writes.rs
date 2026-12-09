#![doc = "Chained index-after-field `const fn` assignment targets: canonical layout."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

const MESSY: &str = "edition \"2027\"\nstruct P{arr:[[u32;3];2]}\nstruct In{vals:[u32;2]}\nstruct Bx{inner:In}\nconst fn table(v:u32)->u32{let mut rows=[([1,2],3),([4,5],6)]\nlet mut ps=[P{arr:[[1,2,3],[4,5,6]]}]\nlet mut boxes=[Bx{inner:In{vals:[1,2]}}]\nrows[0] .0 [ 1 ]+=2\nps[ 0 ].arr [1] [ 2 ]^=3\n     boxes [0] . inner . vals[ 1 ]   =   11\nrows[1].0[0]   rotl=   v\nrows[1].0[1]<<=1\nrows[0].0[1]+ps[0].arr[1][2]+boxes[0].inner.vals[1]}\nconst fn pairs()->u32{let mut rows=[(1,2),(3,4)]\nrows [ 0 ] . 0=5\nrows[0].0}\nconst T:u32=table(1)+pairs()\nfn main(){}\n";

const CANONICAL: [&str; 7] = [
    "  rows[0].0 = 5\n",
    "  rows[0].0[1] += 2\n",
    "  ps[0].arr[1][2] ^= 3\n",
    "  boxes[0].inner.vals[1] = 11\n",
    "  rows[1].0[0] rotl= v\n",
    "  rows[1].0[1] <<= 1\n",
    "  rows[0].0[1] + ps[0].arr[1][2] + boxes[0].inner.vals[1]\n",
];

#[test]
fn chained_writes_format_tightly_and_idempotently() {
    let formatted = format_str(MESSY).unwrap();
    for line in CANONICAL {
        assert!(formatted.contains(line), "{line}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(MESSY).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}

#[test]
fn canonical_chained_writes_are_a_fixed_point() {
    let source = "edition \"2027\"\n\nconst fn f() -> u32 {\n  let mut rows = [([1, 2], 3)]\n  rows[0].0 = [4, 5]\n  rows[0].0[1] += 2\n  rows[0].0[1]\n}\nconst assert f() == 7\nfn main() {}\n";
    assert_eq!(format_str(source).unwrap(), source);
}
