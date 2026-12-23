//! Save a new desired configuration or reconcile an existing one.
use super::*;
use crate::config::Fingerprint;
use crate::reconcile::ScopeTransaction;

impl SkillsetScopePlan {
    pub(in crate::app) fn save(
        &self,
        transaction: ScopeTransaction<'_>,
        source: Option<(&Path, &Fingerprint)>,
        diagnostics: &mut Vec<ReportDiagnostic>,
    ) -> Result<ApplyResult, WorkflowError> {
        let target = transaction.target;
        let verify = || {
            self.revalidate(target)?;
            source.map_or(Ok(()), |(path, expected)| {
                verify_configuration_bytes(path, expected)
            })
        };
        let (result, cleanup) = transaction
            .save(verify, |result| {
                if let Err(error) = self.save_state(target, result, diagnostics) {
                    // Ordinary write failures are retryable. A stale input invalidates the save.
                    verify()?;
                    diagnostics.push(problem("skillset_state_not_saved", error));
                }
                Ok(())
            })
            .map_err(save_error)?;
        crate::app::cli_save::append_transaction_diagnostics(
            diagnostics,
            cleanup.recovery,
            cleanup.retained,
        );
        Ok(result)
    }

    pub(in crate::app) fn sync(
        &self,
        (prepared, authorization): (&mut PreparedPlan, Authorization),
        (target, library, expected): (&Target, &LibrarySnapshot, &Fingerprint),
        diagnostics: &mut Vec<ReportDiagnostic>,
    ) -> Result<ApplyResult, WorkflowError> {
        let path = target.root().join(LOCAL_TARGET_CONFIG);
        let verify = || {
            self.revalidate(target)?;
            verify_configuration_bytes(&path, expected)
        };
        verify().map_err(save_error)?;
        let mut stale = Ok(());
        let result = execute_locked(
            prepared,
            authorization,
            (target, self.config(), library),
            || {
                stale = verify().map_err(|error| error.to_string());
                stale.clone()
            },
        );
        match stale.and_then(|()| verify().map_err(|error| error.to_string())) {
            Ok(()) => self.persist(target, &result, diagnostics),
            Err(error) => diagnostics.push(problem("skillset_plan_stale", error)),
        }
        Ok(result)
    }
}

fn verify_configuration_bytes(path: &Path, expected: &Fingerprint) -> Result<(), SaveError> {
    let bytes = crate::skillsets::read_plain_file(path)?;
    let current = bytes.map_or(Fingerprint::Absent, |bytes| Fingerprint::for_bytes(&bytes));
    if current != *expected {
        return Err(SaveError::ChangedPlan(format!(
            "Scope configuration changed since preview at {}. Review a new plan.",
            path.display()
        )));
    }
    Ok(())
}
