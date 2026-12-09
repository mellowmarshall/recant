#![doc = "Chained index-after-field constant reads and byte strings in constant tuples: canonical layout."]
use recant_fmt::format_str;
use recant_syntax::parse_checked;

const MESSY: &str = "edition \"2027\"\nstruct Arr{arr:[u32;2],n:u8}\nconst ROWS:[([u32;2],u8);2]=[([1,2],3),([4,5],6)]\nconst PS:[Arr;2]=[Arr{arr:[1,2],n:3},Arr{arr:[4,5],n:6}]\nconst DEEP:[([[u32;3];2],u8);1]=[([[1,2,3],[4,5,6]],7)]\nconst C0 = ROWS [ 0 ] . 0 [ 1 ]\nconst C1:u32=PS[ 0 ].arr [1]+ROWS[1] . 0[0]\nconst C2 = DEEP[0].0 [1] [ 2 ]\nconst C3:[u32;ROWS[0] . 0[1]]=[ 7;2 ]\nconst C4 = ROWS[0].0[1] . count_ones ( )\nconst C5 = ( b\"hi\",42  as u32 )\nconst C6 = ( ( b\"a\",b\"b\" ),2 )\nconst assert b\"abc\" . split_first ( )==( 'a',b\"bc\" )&&( b\"hi\",1 )!=( b\"ho\",1 )\nconst assert ( b\"hi\",1 ) . 0 . len ( )==2&&C5 . 0==b\"hi\"\nconst fn pick(i:u32)->u32{let rows=ROWS\nlet ( ( x,y ),n )=( ( b\"a\",b\"b\" ),2 )\nlet row=rows[i].0\n[1,2][0]+match rows[i] . 0[1]{2=>x.len(),_=>y.len()+n}+row[0]}\nout:u32\nfn main(){out+=ROWS[0] . 0[1]+PS[1].arr [0]+pick( 0 )}\n";

#[test]
fn chained_reads_and_byte_string_tuples_format_tightly_and_idempotently() {
    let formatted = format_str(MESSY).unwrap();
    for line in [
        "const C0 = ROWS[0].0[1]\n",
        "const C1: u32 = PS[0].arr[1] + ROWS[1].0[0]\n",
        "const C2 = DEEP[0].0[1][2]\n",
        "const C3: [u32; ROWS[0].0[1]] = [7; 2]\n",
        "const C4 = ROWS[0].0[1].count_ones()\n",
        "const C5 = (b\"hi\", 42 as u32)\n",
        "const C6 = ((b\"a\", b\"b\"), 2)\n",
        "const assert b\"abc\".split_first() == ('a', b\"bc\") && (b\"hi\", 1) != (b\"ho\", 1)\n",
        "const assert (b\"hi\", 1).0.len() == 2 && C5.0 == b\"hi\"\n",
        "  let ((x, y), n) = ((b\"a\", b\"b\"), 2)\n",
        "  let row = rows[i].0\n  [1, 2][0] + match rows[i].0[1] {",
        "  out += ROWS[0].0[1] + PS[1].arr[0] + pick(0)\n",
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
fn a_bracket_on_the_next_line_stays_a_new_construct() {
    let source = "edition \"2027\"\n\nconst ROWS: [([u32; 2], u8); 1] = [([1, 2], 3)]\nconst fn tail() -> [u32; 1] {\n  let rows = ROWS\n  let head = rows[0].0[1]\n  [head]\n}\nconst fn first() -> u32 {\n  let rows = ROWS\n  let row = rows[0].0\n  [row[0]][0]\n}\nfn main() {}\n";
    parse_checked(source).unwrap();
    assert_eq!(format_str(source).unwrap(), source);
}
