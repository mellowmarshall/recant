#![doc = "Composite literals as binary operands in const values: canonical layout."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

const MESSY: &str = "edition \"2027\"\nstruct Point{x:u32,y:u32}\nstruct One{x:u32}\nstruct Wrapper{ok:bool}\nconst x:u32=4\nconst EQ:bool=[1,2]==[1,2]\nconst T :bool = ( 1,2 )!=( 1,3 )\nconst S: bool = Point{x:1,y:2}==Point { x: 1, y: 2 }\nconst C:bool=Point{x:1,y:2}==Point{x:1,y:2}&&[1]==[1]||( 1,2 )==( 1,2 )\nconst A=[[1,2]==[1,2],( 1,2 )!=( 1,3 )]\nconst R=Wrapper{ok:[1,2]==[1,2]}\nconst U=([1,2]==[1,2],( 3,4 )==( 3,4 ))\nconst P=One{x}\nconst Q:bool=One{x,}==One{x,}\nconst W:bool=([1,2])==[1,2]\nconst H=b\"hi\" [ 0 ]\nconst fn same(a:u32)->bool{let bytes=b\"hi\"\n[a,2]==[1,2]&&bytes[0]==104}\nconst assert [1,2]==[1,2],\"same\"\nout:u32\nfn main(){out+=b\"hi\" [0]}\n";

#[test]
fn composite_comparisons_format_canonically_and_idempotently() {
    let formatted = format_str(MESSY).unwrap();
    for line in [
        "const EQ: bool = [1, 2] == [1, 2]\n",
        "const T: bool = (1, 2) != (1, 3)\n",
        "const S: bool = Point { x: 1, y: 2 } == Point { x: 1, y: 2 }\n",
        "const C: bool = Point { x: 1, y: 2 } == Point { x: 1, y: 2 } && [1] == [1] || (1, 2) == (1, 2)\n",
        "const A = [[1, 2] == [1, 2], (1, 2) != (1, 3)]\n",
        "const R = Wrapper { ok: [1, 2] == [1, 2] }\n",
        "const U = ([1, 2] == [1, 2], (3, 4) == (3, 4))\n",
        "const P = One { x }\n",
        "const Q: bool = One { x, } == One { x, }\n",
        "const W: bool = ([1, 2]) == [1, 2]\n",
        "const H = b\"hi\"[0]\n",
        "  let bytes = b\"hi\"\n  [a, 2] == [1, 2] && bytes[0] == 104\n",
        "const assert [1, 2] == [1, 2], \"same\"\n",
        "  out += b\"hi\"[0]\n",
    ] {
        assert!(formatted.contains(line), "{line}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        parse_checked(MESSY).unwrap().unspanned(),
        parse_checked(&formatted).unwrap().unspanned()
    );
}

#[test]
fn a_byte_string_and_a_bracket_on_the_next_line_stay_two_statements() {
    let source = "edition \"2027\"\n\nconst fn pair() -> [u32; 2] {\n  let bytes = b\"hi\"\n  [bytes[0], 2]\n}\nconst fn one() -> [u32; 1] {\n  let bytes = b\"hi\"\n  [bytes.len()]\n}\nfn main() {}\n";
    assert_eq!(format_str(source).unwrap(), source);
}
