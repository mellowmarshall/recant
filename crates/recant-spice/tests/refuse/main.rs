//! [`recant_spice::ngspice::refuse_runs`]' guard (issue #774), in its own
//! process: while it lives no other test here may start ngspice.
use recant_spice::ngspice::{refuse_runs, refusing, run};
use std::path::Path;

#[test]
fn a_refuse_guard_is_scoped_and_survives_a_panic() {
    assert!(!refusing());
    {
        let _g = refuse_runs();
        assert!(refusing());
        let e = run(Path::new("/nonexistent/ngspice"), Path::new("/"), "*\n");
        assert!(e.unwrap_err().to_string().contains("refused"));
        let _h = refuse_runs();
    }
    assert!(!refusing(), "the guards dropped");
    let r = std::panic::catch_unwind(|| {
        let _g = refuse_runs();
        panic!("a test that fails while refusing");
    });
    assert!(r.is_err());
    assert!(!refusing(), "the guard dropped on unwind");
    assert_eq!(recant_spice::ngspice::audit().0, 0, "no run was made");
}
