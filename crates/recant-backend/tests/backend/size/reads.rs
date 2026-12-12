use super::module;
use recant_backend::rules::flows::CHUNK;

#[test]
fn a_blocks_emission_is_the_same_where_its_reads_hold() {
    use recant_backend::Target;
    use recant_backend::far::Far;
    use recant_backend::flow::ProcCode;
    use recant_backend::long::{Long, NONE};
    use recant_backend::regs::Layout;
    let m = module(
        "v0 v1\nprocedure p\n  v1 += 1\nprocedure main\n  call p;\n  if v0 == 0 then\n  call p;\n  v1 += 2\n  else skip fi v0 == 0;\n  call p\n",
    );
    let (none, layout) = (Far::new(), Layout::registers(2).expect("fits"));
    let blocks = m.main.blocks.len();
    let base: Vec<_> = (0..blocks)
        .map(|k| {
            ProcCode::new(&m.main, Target::Main, layout, (&none, NONE))
                .block(k)
                .expect("emits")
        })
        .collect();
    let mut differs = 0;
    for site in 0..3 {
        let long = Long::from([(Target::Main.site(site), i64::from(CHUNK))]);
        let malformed = Long::from([(Target::Main.site(site), 1 << 15)]);
        for (k, b) in base.iter().enumerate() {
            let e = ProcCode::new(&m.main, Target::Main, layout, (&none, &long))
                .block(k)
                .expect("emits");
            let hold = b.reads.hold(&none, &long);
            assert_eq!(hold, e.text == b.text, "site {site}, block {k}");
            if !hold {
                assert_eq!(e.len, b.len + 3);
                let mut bad = ProcCode::new(&m.main, Target::Main, layout, (&none, &malformed));
                assert!(matches!(
                    bad.block(k),
                    Err(recant_backend::Error::TooFar { .. })
                ));
            }
            differs += usize::from(!hold);
        }
    }
    assert_eq!(differs, 3, "each site's own block");
}
