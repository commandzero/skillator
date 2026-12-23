//! Desired-state saves publish configuration first. Ordinary operation failures
//! are independent, but an invalidated preview reverses the whole save.
use super::configuration::save_failure;
use super::journal::Cleanup;
use super::*;

impl ScopeTransaction<'_> {
    pub(crate) fn save(
        &self,
        verify_scope: impl Fn() -> Result<(), SaveError>,
        save_state: impl FnOnce(&ApplyResult) -> Result<(), SaveError>,
    ) -> Result<(ApplyResult, Cleanup), SaveError> {
        let previous = self.configuration.previous(self.target)?;
        verify_scope()?;
        let mut journal = Journal::new(self.target);
        if let Err(error) = self
            .configuration
            .publish(self.target, &previous, &mut journal)
        {
            let preserve = matches!(error, ApplyFailure::RecoveryRequired(_));
            return Err(rollback(journal, save_failure(error), preserve));
        }
        let result = self
            .apply_independent(&mut journal, &verify_scope)
            .and_then(|result| {
                self.configuration
                    .verify_published(self.target, &previous, &journal)
                    .map_err(save_failure)?;
                verify_scope()?;
                save_state(&result)?;
                Ok(result)
            });
        let mut result = match result {
            Ok(result) => result,
            Err(error) => return Err(rollback(journal, error, false)),
        };
        let cleanup = journal.finish();
        // Stages and backups are visible to observation until cleanup completes.
        result.final_observed = observe(self.target, self.desired, self.library);
        Ok((result, cleanup))
    }

    fn apply_independent<'a>(
        &'a self,
        journal: &mut Journal<'a>,
        verify_scope: impl Fn() -> Result<(), SaveError>,
    ) -> Result<ApplyResult, SaveError> {
        let published = EntryFingerprint::File(self.configuration.bytes.to_vec());
        let mut outcomes = Vec::new();
        for item in self.prepared.plan.items() {
            verify_scope()?;
            self.configuration
                .verify_current(self.target, &published)
                .map_err(save_failure)?;
            outcomes.push(self.apply_one(item, journal));
        }
        for (item, result) in self.prepared.plan.items().iter().zip(&outcomes) {
            if result.outcome == Outcome::Applied {
                item.verify_source().map_err(save_failure)?;
            }
        }
        Ok(ApplyResult {
            outcomes,
            final_observed: observe(self.target, self.desired, self.library),
        })
    }

    fn apply_one<'a>(&'a self, item: &PlanItem, journal: &mut Journal<'a>) -> ApplyOutcome {
        let mut operation = Journal::new(self.target);
        match self.perform(item, &mut operation) {
            Ok(()) => {
                journal.absorb(operation);
                outcome(item, Outcome::Applied, "applied".to_owned())
            }
            Err(mut failure) => {
                let cleanup = operation.rollback(failure.outcome == Outcome::RecoveryRequired);
                if !cleanup.recovery.is_empty() {
                    failure.outcome = Outcome::RecoveryRequired;
                    failure
                        .message
                        .push_str(&format!("\n{}", cleanup.recovery.join("\n")));
                }
                failure
            }
        }
    }
}

fn rollback(journal: Journal<'_>, error: SaveError, preserve: bool) -> SaveError {
    let cleanup = journal.rollback(preserve);
    if cleanup.recovery.is_empty() {
        return error;
    }
    SaveError::Io(std::io::Error::other(format!(
        "{error}\n{}",
        cleanup.recovery.join("\n")
    )))
}
