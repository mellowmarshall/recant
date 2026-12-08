#![doc = "Canonical constant if let and while let formatting."]
use recant_fmt::format_str;

const SOURCE: &str = "edition \"2027\"\nenum Step{Done,Next(u32)}\nenum Packet{Empty,Data{len:u32,tag:u32},Pair(u32,u32)}\nconst K:u32=if let Step::Next(v)=step(5){v*10}else{0}\nconst L:u32=if let Packet::Data{len,..}=Packet::Pair(1,2){len}else if let Packet::Pair(a,b)=Packet::Pair(1,2){a+b}else{0}\nconst assert if let 1..=3=K{false}else{true}\nconst fn step(n:u32)->Step{if n==0{Step::Done}else{Step::Next(n-1)}}\nconst fn sum(start:u32)->u32{let mut cur=start\nlet mut acc:u32=0\nwhile let Step::Next(next)=step(cur){acc+=next\ncur=next}\nwhile let 1|2=acc{acc+=7}\nif let Step::Done=step(acc){acc+=1}else if acc>9{acc+=2}else if let 3..=5=acc{acc+=3}\nacc}\nout:u32\nimpl Step{const fn get(self)->u32{if let Self::Next(v)=self{v}else{0}}}\nfn main(){out+=K+L+sum(4)}\n";

#[test]
fn if_let_and_while_let_format_and_idempotency() {
    let formatted = format_str(SOURCE).unwrap();
    for text in [
        "const K: u32 = if let Step::Next(v) = step(5) {\n  v * 10\n} else {\n  0\n}\n",
        "const L: u32 = if let Packet::Data { len, .. } = Packet::Pair(1, 2) {\n  len\n} else if let Packet::Pair(a, b) = Packet::Pair(1, 2) {\n  a + b\n} else {\n  0\n}\n",
        "const assert if let 1..=3 = K {\n  false\n} else {\n  true\n}\n",
        "  while let Step::Next(next) = step(cur) {\n    acc += next\n    cur = next\n  }\n",
        "  while let 1 | 2 = acc {\n    acc += 7\n  }\n",
        "  if let Step::Done = step(acc) {\n    acc += 1\n  } else if acc > 9 {\n    acc += 2\n  } else if let 3..=5 = acc {\n    acc += 3\n  }\n",
        "    if let Self::Next(v) = self {\n      v\n    } else {\n      0\n    }\n",
    ] {
        assert!(formatted.contains(text), "{text}\n{formatted}");
    }
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(SOURCE).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
