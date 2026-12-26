#![doc = "Budget and energy-parameter loading for `recant test`."]

use crate::args_test::TestCmd;
use crate::exit::Exit;
use crate::{cost, energy_budget, project};
use recant_energy::Params;
use recant_syntax::manifest::Manifest;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub(crate) struct PreparedBudget<'a> {
    pub(crate) budgets: &'a str,
    pub(crate) entries: Vec<energy_budget::Budget>,
    pub(crate) params: Result<&'a Params, Exit>,
    pub(crate) id: String,
    pub(crate) root: Option<PathBuf>,
    pub(crate) virtual_id: Option<&'a str>,
}

pub(super) struct BudgetStore {
    pub(super) files: BTreeMap<String, Option<Vec<energy_budget::Budget>>>,
    pub(super) params: BTreeMap<Option<String>, Result<Params, Exit>>,
    pub(super) has_budgets: bool,
}

impl BudgetStore {
    pub(super) fn new(has_budgets: bool) -> Self {
        Self {
            files: BTreeMap::new(),
            params: BTreeMap::new(),
            has_budgets,
        }
    }

    pub(super) fn preload(&mut self, c: &TestCmd, errors: &mut Vec<String>) {
        if let Some(budgets) = c.budgets.as_deref() {
            self.load_budgets(budgets, errors);
            self.load_params(c.params.as_deref(), errors);
        }
    }

    pub(super) fn load_budgets(
        &mut self,
        path: &str,
        errors: &mut Vec<String>,
    ) -> Option<&Vec<energy_budget::Budget>> {
        self.files
            .entry(path.to_owned())
            .or_insert_with(|| match energy_budget::read(path, true) {
                Ok(entries) => Some(entries),
                Err(e) => {
                    errors.push(e);
                    None
                }
            })
            .as_ref()
    }

    pub(super) fn load_params(&mut self, path: Option<&str>, errors: &mut Vec<String>) {
        let key = path.map(str::to_owned);
        self.params.entry(key).or_insert_with(|| {
            match crate::profile_energy::params(&crate::args::EnergyOpts {
                params: path.map(str::to_owned),
                cmos_ops: None,
                cmos_rv32: None,
            }) {
                Ok((params, _)) => Ok(params),
                Err(e) => {
                    if let Some(p) = path {
                        errors.push(format!("could not load parameters {p} ({e:?})"));
                    }
                    Err(e)
                }
            }
        });
    }

    pub(super) fn resolve_paths(
        c: &TestCmd,
        manifest: Option<&Manifest>,
    ) -> Result<(Option<String>, Option<String>), String> {
        let budgets =
            project::defaults(manifest, c.budgets.clone(), |m| m.energy.budgets.as_ref())?;
        let params = project::defaults(manifest, c.params.clone(), |m| m.energy.params.as_ref())?;
        Ok((budgets, params))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare<'a>(
        &'a mut self,
        file_path: &str,
        unnamed_stdin: bool,
        manifest: Option<&Manifest>,
        budgets_path: Option<&'a str>,
        params_path: &Option<String>,
        stdin_budget_id: Option<&'a str>,
        errors: &mut Vec<String>,
    ) -> (Option<String>, Option<PreparedBudget<'a>>) {
        let Some(budgets_path) = budgets_path else {
            return (None, None);
        };
        self.has_budgets = true;
        self.load_params(params_path.as_deref(), errors);
        let (id, root) = cost::located_path_with_manifest(file_path, unnamed_stdin, manifest);
        let Some(entries) = self.load_budgets(budgets_path, errors).cloned() else {
            return (Some(id), None);
        };
        let prepared = entries.iter().any(|b| b.program == id).then(|| {
            let params = match self.params.get(params_path) {
                Some(Ok(p)) => Ok(p),
                Some(Err(e)) => Err(*e),
                None => Err(Exit::Io),
            };
            PreparedBudget {
                budgets: budgets_path,
                entries,
                params,
                id: id.clone(),
                root,
                virtual_id: stdin_budget_id,
            }
        });
        (Some(id), prepared)
    }
}
