#![doc = "Enum transition formatting and round trips."]

#[test]
fn retag_formatting_is_canonical_and_idempotent() {
    let source = "edition \"2027\"\nenum State{Idle,Active(u32)}\ns:State\na:[State;2]\ni:u32\nimpl State{fn start(&mut self){retag self:Self::Idle->Self::Active}}\nfn main(){retag s : State :: Idle->State::Active;retag a [i]:State::Idle -> State::Active}";
    let formatted = recant_fmt::format_str(source).unwrap();
    for want in [
        "retag s: State::Idle -> State::Active",
        "retag a[i]: State::Idle -> State::Active",
        "retag self: Self::Idle -> Self::Active",
    ] {
        assert!(formatted.contains(want), "{formatted}");
    }
    assert_eq!(recant_fmt::format_str(&formatted).unwrap(), formatted);
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned()
    );
}
