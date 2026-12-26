//! Streaming runner failure detection and error-atomicity tests for dilated
//! TCN stream classifiers.

use super::baby_jev_spec;
use recant_onnx::tcn::TcnError;
use recant_onnx::tcn_stream::{RmirTcnExecutor, TcnExecutor, TcnStreamRunner};

struct SabotageExecutor {
    forced_class: Option<u32>,
    leave_scratch: Option<usize>,
    corrupt_reverse: bool,
    fail_forward: bool,
    out_slot: usize,
}

impl TcnExecutor for SabotageExecutor {
    fn run_forward(&mut self, start: &[u32]) -> Result<(Vec<u32>, u64), TcnError> {
        if self.fail_forward {
            return Err(TcnError::Execution("injected forward failure".into()));
        }
        let mut out = start.to_vec();
        if let Some(idx) = self.leave_scratch {
            out[idx] = 7;
        }
        if let Some(cls) = self.forced_class {
            out[self.out_slot] = cls;
        }
        Ok((out, 1))
    }

    fn run_backward(&mut self, end: &[u32]) -> Result<(Vec<u32>, u64), TcnError> {
        let mut back = end.to_vec();
        if self.corrupt_reverse {
            back[0] ^= 1;
        }
        Ok((back, 1))
    }
}

#[test]
fn tcn_stream_runner_detects_bad_frame_parity_scratch_and_reverse_failures() {
    let spec = baby_jev_spec();
    let mut runner = TcnStreamRunner::new(&spec).expect("runner");
    let lay = runner.program().layout.clone();
    let mut rmir = RmirTcnExecutor::new(runner.program()).expect("rmir");

    let first_trace = runner.step_with(&[10, -5], &mut rmir).expect("first step");
    let window_before = runner.current_window_ncl();
    let report_before = runner.report();

    let mut dummy = SabotageExecutor {
        forced_class: None,
        leave_scratch: None,
        corrupt_reverse: false,
        fail_forward: false,
        out_slot: lay.output.start,
    };
    assert!(matches!(
        runner.step_with(&[1], &mut dummy),
        Err(TcnError::ShapeMismatch {
            context: "stream input frame",
            ..
        })
    ));
    assert_eq!(runner.current_window_ncl(), window_before);
    assert_eq!(runner.report(), report_before);

    dummy.fail_forward = true;
    assert!(matches!(
        runner.step_with(&[77, -88], &mut dummy),
        Err(TcnError::Execution(_))
    ));
    assert_eq!(runner.current_window_ncl(), window_before);
    assert_eq!(runner.report(), report_before);

    dummy.fail_forward = false;
    dummy.leave_scratch = Some(lay.hidden.start);
    assert!(matches!(
        runner.step_with(&[77, -88], &mut dummy),
        Err(TcnError::NonZeroScratch {
            nonzero_cells: 1,
            ..
        })
    ));
    assert_eq!(runner.current_window_ncl(), window_before);
    assert_eq!(runner.report(), report_before);
    assert_eq!(runner.report().residual_garbage_cells, 0);
    assert!(runner.report().all_scratch_zero_verified);

    dummy.leave_scratch = None;
    dummy.forced_class = Some(99);
    assert!(matches!(
        runner.step_with(&[77, -88], &mut dummy),
        Err(TcnError::ParityMismatch { actual: 99, .. })
    ));
    assert_eq!(runner.current_window_ncl(), window_before);
    assert_eq!(runner.report(), report_before);

    let mut clean = TcnStreamRunner::new(&spec).expect("clean runner");
    let clean_rep = clean
        .run_stream(&[vec![10, -5], vec![-15, 30]])
        .expect("clean run");
    assert_eq!(
        clean_rep.steps[0].predicted_class_id,
        first_trace.predicted_class_id
    );

    let mut bad_rev = SabotageExecutor {
        forced_class: Some(clean_rep.steps[1].predicted_class_id as u32),
        leave_scratch: None,
        corrupt_reverse: true,
        fail_forward: false,
        out_slot: lay.output.start,
    };
    assert!(matches!(
        runner.step_with(&[-15, 30], &mut bad_rev),
        Err(TcnError::ReverseRoundtripMismatch { step: 1 })
    ));
    assert_eq!(runner.current_window_ncl(), window_before);
    assert_eq!(runner.report(), report_before);

    runner
        .step_with(&[-15, 30], &mut rmir)
        .expect("second step");
    assert_eq!(runner.current_window_ncl(), clean.current_window_ncl());
    assert_eq!(runner.report(), clean_rep);
}
