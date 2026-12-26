use crate::cli_fixture::{comments, has, spellings};
use recant_fmt::format_str;

fn round_trip(source: &str) -> String {
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted, "idempotence");
    assert_eq!(spellings(source), spellings(&formatted), "{formatted}");
    assert_eq!(comments(source), comments(&formatted), "{formatted}");
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned(),
        "{formatted}"
    );
    formatted
}

#[test]
fn pub_visibility_and_effect_clauses_format_cleanly_and_idempotently() {
    let messy = r#"edition "2027"
pub const LIMIT:u32=4
pub type Word=u32
pub struct Box{v:u32}
pub enum Flag{Off,On}
pub const fn twice(x:u32)->u32{return x+x}
a:[u32;4]
x:u32
impl Box{
  pub const TAG:u32=1
  pub fn inc(&mut self)needs[]fails[]{self.v+=1}
}
#[budget(erased_bits<=0)]
pub fn work(i:&u32)needs[Memory]fails[Bounds,Assert]requires i<4{
  assert i<4
  x^=a[i]
}
pub fn multiline(v:&mut u32)
  needs[Burn,Park]
  fails[]
{
  park v
  wake v
  burn v
}
fn main(){
  skip
}
"#;
    let formatted = round_trip(messy);
    has(
        &formatted,
        &[
            "pub const LIMIT: u32 = 4\n",
            "pub type Word = u32\n",
            "pub struct Box { v: u32 }\n",
            "pub enum Flag { Off, On }\n",
            "pub const fn twice(x: u32) -> u32 {\n  return x + x\n}\n",
            "  pub const TAG: u32 = 1\n",
            "  pub fn inc(&mut self) needs [] fails [] {\n    self.v += 1\n  }\n",
            "#[budget(erased_bits <= 0)]\npub fn work(i: &u32) needs [Memory] fails [Bounds, Assert] requires i < 4 {\n",
            "pub fn multiline(v: &mut u32)\n  needs [Burn, Park]\n  fails []\n{\n",
        ],
    );
}
