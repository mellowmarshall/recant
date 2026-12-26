#![doc = "Reversible priority dispatch over classifiers observing the same event stream."]

use crate::emit::{ProcWriter, Rom};
use crate::emit_tcn::{emit_classifier, lower_source};
use crate::tcn::{MAX_TCN_STORE_WORDS, TcnError, TcnStreamSpec, eval_tcn_reference};
use crate::tcn_parked::{ParkedWeightConfig, WeightBank, WeightLifecycle};
use crate::tcn_stream::TCN_RMIR_FUEL;
use recant_mir::interp;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf::{self, Checked};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::ops::Range;

const SHARED_VARS: [&str; 5] = ["acc", "q", "t", "fired", "action"];

/// Closed action vocabulary. The position in the priority list is the wire ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WatcherAction {
    /// The stream remains active.
    Running,
    /// The task completed successfully.
    Succeeded,
    /// The task failed.
    Failed,
    /// The stream requires another input.
    NeedsInput,
    /// Repeated events indicate a loop.
    StuckLoop,
}

/// A classifier identified by its unique model name.
#[derive(Clone, Debug, PartialEq)]
pub struct WatcherClassifier {
    /// Validated independently, including its own initial input zero point.
    pub model: TcnStreamSpec,
    /// Exactly one (class index, action) pair per class, in any order.
    pub handlers: Vec<(usize, WatcherAction)>,
}

/// Highest priority among the proposed actions wins, including on duplicate proposals.
#[derive(Clone, Debug, PartialEq)]
pub struct WatcherSpec {
    /// One or more classifiers with the same window and frame dimensions.
    pub classifiers: Vec<WatcherClassifier>,
    /// Distinct enabled actions, highest priority first.
    pub priority: Vec<WatcherAction>,
}

fn invalid(why: &'static str) -> TcnError {
    TcnError::InvalidLabels { why }
}

impl WatcherSpec {
    /// Check all models, handler coverage and structural reachability of every action.
    pub fn validate(&self) -> Result<(), TcnError> {
        self.table().map(|_| ())
    }

    fn table(&self) -> Result<Vec<Vec<usize>>, TcnError> {
        let first = &self
            .classifiers
            .first()
            .ok_or_else(|| invalid("empty watcher"))?
            .model;
        let n = self.priority.len();
        if n == 0 || self.priority.iter().collect::<BTreeSet<_>>().len() != n {
            return Err(invalid("empty or duplicate watcher action IDs"));
        }
        let mut names = BTreeSet::new();
        let mut used = vec![false; n];
        let mut rows = Vec::new();
        let mut words = SHARED_VARS.len();
        for classifier in &self.classifiers {
            let model = &classifier.model;
            let geometry = model.validate()?;
            if !names.insert(&model.name) {
                return Err(invalid("duplicate classifier ID"));
            }
            for (context, expected, actual) in [
                ("watcher window", first.window_len, model.window_len),
                ("watcher channels", first.in_channels, model.in_channels),
            ] {
                if actual != expected {
                    return Err(TcnError::ShapeMismatch {
                        context,
                        expected,
                        actual,
                    });
                }
            }
            let class_and_vote = 2;
            words += model.in_channels * model.window_len
                + geometry.naive_activation_cells
                + class_and_vote;
            if words > MAX_TCN_STORE_WORDS {
                return Err(TcnError::LimitExceeded {
                    what: "watcher store words",
                    actual: words,
                    limit: MAX_TCN_STORE_WORDS,
                });
            }
            let mut row = vec![None; model.head.num_classes];
            for &(class, action) in &classifier.handlers {
                let rank = self
                    .priority
                    .iter()
                    .position(|a| *a == action)
                    .ok_or_else(|| invalid("undeclared watcher action"))?;
                let entry = row
                    .get_mut(class)
                    .ok_or_else(|| invalid("class index out of range"))?;
                if entry.replace(rank).is_some() {
                    return Err(invalid("duplicate class handler"));
                }
                used[rank] = true;
            }
            let row = row
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| invalid("non-exhaustive watcher handlers"))?;
            if !row.contains(&(n - 1)) {
                return Err(invalid("lowest priority action is shadowed"));
            }
            rows.push(row);
        }
        if used.contains(&false) {
            return Err(invalid("unreachable watcher action"));
        }
        Ok(rows)
    }
}

/// A single checked R-MIR module with one output slot. All classes, logits,
/// votes and weight registers are uncomputed before returning from main.
pub struct WatcherProgram {
    /// Combined classifier and dispatch module.
    pub module: Module,
    /// Native source, using only generated identifiers and dense integer IDs.
    pub source: String,
    /// Flat initial store with each input padded and the shared ROM appended.
    pub initial_store: Vec<u32>,
    /// Classifier windows in NCL order, in specification order.
    pub inputs: Vec<Range<usize>>,
    /// Dense output index into the action priority list.
    pub output: usize,
    /// Charge and weight telemetry for the whole module.
    pub lifecycle: WeightLifecycle,
    table: Vec<Vec<usize>>,
}

fn write_dispatch(source: &mut String, rows: &[Vec<usize>], actions: usize) {
    let mut votes = ProcWriter::start(source, format_args!("watch_votes"));
    for (i, row) in rows.iter().enumerate() {
        votes.stmt(format_args!(
            "if (c{i}_out_class < {}) then skip else skip fi 1",
            row.len()
        ));
        for (class, rank) in row.iter().enumerate() {
            let cond = format!("(c{i}_out_class == {class})");
            votes.stmt(format_args!(
                "if {cond} then vote{i} ^= {rank} else skip fi {cond}"
            ));
        }
    }
    votes.finish();
    let mut dispatch = ProcWriter::start(source, format_args!("watch_dispatch"));
    dispatch.stmt(format_args!("call watch_votes"));
    let guards: Vec<_> = (0..actions)
        .map(|rank| {
            (0..rows.len())
                .map(|i| format!("(vote{i} == {rank})"))
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect();
    let branch = dispatch.next_stmt();
    for (rank, guard) in guards.iter().enumerate() {
        let _ = write!(branch, "if {guard} then action ^= {rank}; fired += 1 else ");
    }
    branch.push_str("skip");
    for guard in guards.iter().rev() {
        let _ = write!(branch, " fi {guard}");
    }
    dispatch.stmt(format_args!("if (fired == 1) then skip else skip fi 1"));
    dispatch.stmt(format_args!("fired -= 1"));
    dispatch.stmt(format_args!("uncall watch_votes"));
    dispatch.finish();
}

/// Lower a complete compute-dispatch-uncompute step. One bank and three
/// arithmetic temporaries are shared by all classifiers.
pub fn lower_watcher(
    spec: &WatcherSpec,
    config: &ParkedWeightConfig,
) -> Result<WatcherProgram, TcnError> {
    let table = spec.table()?;
    let mut bank = WeightBank::new(*config);
    let mut rom = Rom {
        words: Vec::new(),
        stages: Vec::new(),
        tables: Vec::new(),
    };
    let mut vars: Vec<String> = SHARED_VARS.map(String::from).into();
    let output = vars.len() - 1;
    let mut helpers = String::new();
    let mut inputs = Vec::new();
    let mut compute = String::new();
    let mut body = ProcWriter::start(&mut compute, format_args!("watch_compute"));
    body.stmt(format_args!("call tcn_load"));
    for (i, classifier) in spec.classifiers.iter().enumerate() {
        let prefix = format!("c{i}_");
        let (layout, code) =
            emit_classifier(&classifier.model, &mut rom, &prefix, Some(&mut bank))?;
        inputs.push(vars.len()..vars.len() + layout.input.len());
        vars.extend_from_slice(&layout.vars[..layout.scratch.start]);
        vars.push(format!("vote{i}"));
        helpers.push_str(&code);
        body.stmt(format_args!("call {prefix}tcn_forward_logits"));
        body.stmt(format_args!("call {prefix}tcn_argmax_copy"));
    }
    body.finish();
    bank.declare(&mut vars)?;
    let mut source = vars.join(" ");
    source.push('\n');
    source.push_str(&helpers);
    bank.write_loader(&mut source);
    source.push_str(&compute);
    write_dispatch(&mut source, &table, spec.priority.len());
    source.push_str("\n#[budget(erased_bits <= 0)]");
    let mut main = ProcWriter::start(&mut source, format_args!("main"));
    main.stmt(format_args!("call watch_compute"));
    main.stmt(format_args!("call watch_dispatch"));
    main.stmt(format_args!("uncall watch_compute"));
    main.finish();
    let module = lower_source(&source)?;
    let mut initial_store = vec![0; vars.len()];
    for (range, classifier) in inputs.iter().zip(&spec.classifiers) {
        initial_store[range.clone()].fill(classifier.model.layers[0].requant.input_zero() as u32);
    }
    initial_store.extend(rom.words);
    let lifecycle = bank.inspect(&module, &initial_store)?;
    Ok(WatcherProgram {
        module,
        source,
        initial_store,
        inputs,
        output,
        lifecycle,
        table,
    })
}

/// Bounded stream state. Only the windows and step counter change on commit.
pub struct WatcherState {
    spec: WatcherSpec,
    program: WatcherProgram,
    store: Vec<u32>,
    steps: usize,
}

impl WatcherState {
    /// Lower once and initialize each causal window with its own quantized zero.
    pub fn new(spec: &WatcherSpec) -> Result<Self, TcnError> {
        Self::with_config(spec, &ParkedWeightConfig::default())
    }

    /// Choose how the combined program allocates its weight registers.
    pub fn with_config(spec: &WatcherSpec, config: &ParkedWeightConfig) -> Result<Self, TcnError> {
        let program = lower_watcher(spec, config)?;
        Ok(Self {
            spec: spec.clone(),
            store: program.initial_store.clone(),
            program,
            steps: 0,
        })
    }

    /// Inspect the exact program executed by this watcher.
    pub fn program(&self) -> &WatcherProgram {
        &self.program
    }

    /// Number of successfully committed frames.
    pub fn steps(&self) -> usize {
        self.steps
    }

    /// Current NCL input of one classifier, in specification order.
    pub fn window(&self, index: usize) -> Option<Vec<i8>> {
        let range = self.program.inputs.get(index)?.clone();
        Some(self.store[range].iter().map(|&v| v as i8).collect())
    }

    /// Ingest a single frame and return the sole winning enum.
    pub fn step(&mut self, frame: &[i8]) -> Result<WatcherAction, TcnError> {
        self.advance(std::iter::once(frame)).map(|v| v[0])
    }

    /// Commit the entire batch only after every reference comparison and reverse run succeeds.
    pub fn step_batch(&mut self, frames: &[Vec<i8>]) -> Result<Vec<WatcherAction>, TcnError> {
        self.advance(frames.iter().map(Vec::as_slice))
    }

    fn advance<'a>(
        &mut self,
        frames: impl Iterator<Item = &'a [i8]>,
    ) -> Result<Vec<WatcherAction>, TcnError> {
        let checked = wf::check(&self.program.module)
            .map_err(|e| TcnError::Execution(format!("watcher wf failed: {e:?}")))?;
        let mut candidate = self.store.clone();
        let mut actions = Vec::new();
        let mut step = self.steps;
        for frame in frames {
            let expected = self.slide_and_predict(&mut candidate, frame)?;
            let rank = self.verify(&checked, &candidate, step, expected)?;
            actions.push(self.spec.priority[rank]);
            step = step
                .checked_add(1)
                .ok_or_else(|| TcnError::Execution("watcher step counter overflow".into()))?;
        }
        self.steps = step;
        self.store = candidate;
        Ok(actions)
    }

    fn slide_and_predict(&self, store: &mut [u32], frame: &[i8]) -> Result<usize, TcnError> {
        let width = self.spec.classifiers[0].model.in_channels;
        if frame.len() != width {
            return Err(TcnError::ShapeMismatch {
                context: "watcher frame",
                expected: width,
                actual: frame.len(),
            });
        }
        let mut best = self.spec.priority.len();
        for (i, classifier) in self.spec.classifiers.iter().enumerate() {
            let model = &classifier.model;
            let window = &mut store[self.program.inputs[i].clone()];
            for (row, &input) in window.chunks_exact_mut(model.window_len).zip(frame) {
                row.rotate_left(1);
                row[model.window_len - 1] = input as i32 as u32;
            }
            let values: Vec<_> = window.iter().map(|&v| v as i8).collect();
            let class = eval_tcn_reference(model, &values)?.predicted_class;
            best = best.min(self.program.table[i][class]);
        }
        Ok(best)
    }

    fn verify(
        &self,
        checked: &Checked<'_>,
        start: &[u32],
        step: usize,
        expected: usize,
    ) -> Result<usize, TcnError> {
        let run = |dir, words: &[u32]| {
            interp::run(checked, dir, TCN_RMIR_FUEL, 0, words)
                .map_err(|e| TcnError::Execution(format!("watcher step {step} ({dir:?}): {e:?}")))
        };
        let mut end = run(Dir::Forward, start)?;
        let actual = end[self.program.output] as usize;
        if actual != expected {
            return Err(TcnError::ParityMismatch {
                step,
                expected,
                actual,
            });
        }
        if run(Dir::Backward, &end)? != start {
            return Err(TcnError::ReverseRoundtripMismatch { step });
        }
        end[self.program.output] = 0;
        if end != start {
            return Err(TcnError::Execution(format!(
                "watcher step {step} changed non-output words"
            )));
        }
        Ok(actual)
    }
}
