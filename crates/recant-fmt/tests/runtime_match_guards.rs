#![doc = "Canonical runtime match arm guard formatting."]
use recant_fmt::format_str;

const SOURCE: &str = "edition \"2027\"\nenum Mode{Idle,Add(u32),Rect{w:u32,h:u32}}\nmode:Mode\nmodes:[Mode;2]\ntab:[u32;4]\ni:u32\nx:u32\nflag:bool\nk:u32\nout:u32\nfn main(){match mode{Mode::Add(v)if v>10=>{out+=1},// first\nMode::Rect{w,h}if(w==h)=>{out+=2},Mode::Idle|Mode::Add(_)if flag=>{},_ if tab[i]>0=>{out+=3},_=>{}}\nmatch modes[i]{Mode::Add(v)if v>k&&!flag=>{out+=v},_=>{}}\nmatch x+k{0..=15 if flag=>{out+=4},1|3 if k>0 // why\n=>{out+=5},0..8 if\nk!=0=>{},_ if flag=>{},_=>{}}}\n";

#[test]
fn runtime_match_guards_format_and_idempotency() {
    let formatted = format_str(SOURCE).unwrap();
    for text in [
        "  match mode {\n    Mode::Add(v) if v > 10 => {\n      out += 1\n    }, // first\n",
        "    Mode::Rect { w, h } if (w == h) => {\n      out += 2\n    },\n",
        "    Mode::Idle | Mode::Add(_) if flag => {},\n    _ if tab[i] > 0 => {\n      out += 3\n    },\n    _ => {}\n",
        "  match modes[i] {\n    Mode::Add(v) if v > k && !flag => {\n      out += v\n    },\n",
        "  match x + k {\n    0..=15 if flag => {\n      out += 4\n    },\n    1 | 3 if k > 0 // why\n    => {\n      out += 5\n    },\n",
        "    0..8 if k != 0 => {},\n    _ if flag => {},\n    _ => {}\n",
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
