//! Report and register transactional CLI enablement saves.
use super::*;
use crate::reconcile::{ConfigurationEdit, ScopeTransaction, TransactionResult};

pub(super) struct CliSave<'a> {
    pub(super) transaction: ScopeTransaction<'a>,
    pub(super) diagnostics: Vec<ReportDiagnostic>,
    pub(super) configuration_action: Option<&'static str>,
}

impl<'a> CliSave<'a> {
    pub(super) fn transaction(
        prepared: &'a PreparedPlan,
        scope: (&'a Target, &'a RepositoryConfig, &'a LibrarySnapshot),
        configuration: ConfigurationEdit<'a>,
        force: bool,
    ) -> ScopeTransaction<'a> {
        let (target, desired, library) = scope;
        let authorization = if force {
            Authorization::AllGuarded
        } else {
            Authorization::SafeOnly
        };
        ScopeTransaction {
            prepared,
            target,
            desired,
            library,
            configuration,
            authorization,
        }
    }

    pub(super) fn commit(
        mut self,
        scope: Option<&SkillsetScopePlan>,
    ) -> Result<CommandReport, WorkflowError> {
        let target = self.transaction.target;
        if let Some(scope) = scope {
            scope.revalidate(target).map_err(save_error)?;
        }
        let result = self
            .transaction
            .run_cli(|| scope.map_or(Ok(()), |scope| scope.revalidate(target)))
            .map_err(save_error)?;
        let root = self.transaction.target.root();
        let force = self.transaction.authorization == Authorization::AllGuarded;
        if let Some(scope) = scope
            && result.committed
        {
            scope.persist(
                self.transaction.target,
                &result.apply,
                &mut self.diagnostics,
            );
        }
        let mut report = if result.committed {
            report_apply(root, &result.apply, force, &mut self.diagnostics)
        } else {
            report_aborted(root, &result.apply, &mut self.diagnostics)
        };
        self.add_configuration_change(&mut report, &result);
        if let Some(scope) = scope {
            scope.complete_report(&mut report);
        }
        if !result.recovery.is_empty() {
            report.status = ReportStatus::NotConverged;
            report.exit_status = 1;
        }
        append_transaction_diagnostics(&mut report.diagnostics, result.recovery, result.retained);
        Ok(report)
    }

    fn add_configuration_change(&self, report: &mut CommandReport, result: &TransactionResult) {
        let edit = &self.transaction.configuration;
        if let Some(message) = &result.configuration_error {
            report.diagnostics.push(ReportDiagnostic {
                code: "configuration_save_failed".to_owned(),
                severity: "error".to_owned(),
                message: format!("Could not save {}: {message}", edit.path.display()),
                data: Some(BTreeMap::from([(
                    "path".to_owned(),
                    display_path(self.transaction.target.root(), edit.path),
                )])),
            });
        }
        if let Some(action) = self
            .configuration_action
            .filter(|_| result.committed && edit.changed())
        {
            report.changes.push(ReportChange {
                path: LOCAL_TARGET_CONFIG.to_owned(),
                action: action.to_owned(),
                safety: "safe".to_owned(),
                outcome: ReportOutcome::Applied,
            });
        }
    }
}

impl TargetStatePlanner {
    pub(super) fn commit_cli(
        mut self,
        paths: &AppPaths,
        force: bool,
    ) -> Result<CommandReport, WorkflowError> {
        let path = self.target.root().join(LOCAL_TARGET_CONFIG);
        self.validate_configuration_at_commit(&path, false)?;
        let report = CliSave {
            transaction: CliSave::transaction(
                &self.prepared,
                (
                    &self.target,
                    self.skillsets
                        .as_ref()
                        .map_or(&self.desired, SkillsetScopePlan::config),
                    &self.library,
                ),
                ConfigurationEdit {
                    path: &path,
                    bytes: &self.configuration_bytes,
                    expected: &self.configuration_expected,
                },
                force,
            ),
            diagnostics: std::mem::take(&mut self.diagnostics),
            configuration_action: Some("write_target_configuration"),
        }
        .commit(self.skillsets.as_ref())?;
        if report.exit_status == 0 {
            register_target(paths, &self.target)?;
        }
        Ok(report)
    }
}

pub(super) fn append_transaction_diagnostics(
    diagnostics: &mut Vec<ReportDiagnostic>,
    recovery: Vec<String>,
    retained: Vec<PathBuf>,
) {
    diagnostics.extend(recovery.into_iter().map(|message| ReportDiagnostic {
        code: "recovery_required".to_owned(),
        severity: "error".to_owned(),
        message,
        data: None,
    }));
    diagnostics.extend(retained.into_iter().map(|path| ReportDiagnostic {
        code: "transaction_files_retained".to_owned(),
        severity: "info".to_owned(),
        message: format!("Previous transaction files retained at {}", path.display()),
        data: None,
    }));
}
