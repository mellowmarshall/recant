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
fn traits_and_type_generics_format_cleanly_and_idempotently() {
    let messy = r#"edition "2027"
pub trait Step{
  const DELTA:u32;
  #[budget(erased_bits<=0)]
  fn step(&mut self)needs[]fails[];
  fn twice(&mut self){cant self.step();cant self.step()}
}
trait Tag{const ID:u32;const fn id()->u32;}
struct AddStep{value:u32}
struct Pair<T>{a:T,b:T}
struct Block<T,const N:usize>{items:[T;N]}
enum Choice<T>{Empty,Value(T)}
a:AddStep
p:Pair<Pair<u32>>
ap:Pair<[u32;4]>
b:Block<u32,2>
c:Choice<u32>
acc:u32
impl Step for AddStep{
  const DELTA:u32=3
  fn step(&mut self)needs[]fails[]{self.value+=Self::DELTA}
}
impl Tag for AddStep{const ID:u32=7;const fn id()->u32{return 7}}
impl<T>Pair<T>{fn flip(&mut self){self.a<=>self.b}}
impl<T,const N:usize>Block<T,N>{fn ends(&mut self){self.items[0]<=>self.items[N-1]}}
fn run<T:Step+Tag>(t:&mut T,out:&mut u32){cant t.twice();out+=T::DELTA+T::ID+T::id()}
fn main(){
  cant run::<AddStep>(&mut a,&mut acc)
  cant p.flip()
  cant ap.flip()
  cant b.ends()
}
"#;
    let formatted = round_trip(messy);
    has(
        &formatted,
        &[
            "pub trait Step {\n",
            "  const DELTA: u32;\n",
            "  #[budget(erased_bits <= 0)]\n  fn step(&mut self) needs [] fails [];\n",
            "  fn twice(&mut self) {\n",
            "struct Pair<T> { a: T, b: T }\n",
            "struct Block<T, const N: usize> { items: [T; N] }\n",
            "p: Pair<Pair<u32>>\n",
            "ap: Pair<[u32; 4]>\n",
            "impl Step for AddStep {\n",
            "impl<T> Pair<T> {\n",
            "impl<T, const N: usize> Block<T, N> {\n",
            "fn run<T: Step + Tag>(t: &mut T, out: &mut u32) {\n",
            "  cant run::<AddStep>(&mut a, &mut acc)\n",
        ],
    );
}
