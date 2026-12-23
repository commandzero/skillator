//! Apply scoped edits with an undo journal.
use super::*;
use crate::config::SaveError;

mod configuration;
mod journal;
mod operations;
mod save;
pub(crate) use configuration::ConfigurationEdit;
use journal::Journal;

pub(crate) struct TransactionResult {
    pub(crate) apply: ApplyResult,
    pub(crate) committed: bool,
    pub(crate) configuration_error: Option<String>,
    pub(crate) recovery: Vec<String>,
    pub(crate) retained: Vec<PathBuf>,
}

pub(crate) struct ScopeTransaction<'a> {
    pub(crate) prepared: &'a PreparedPlan,
    pub(crate) target: &'a Target,
    pub(crate) desired: &'a RepositoryConfig,
    pub(crate) library: &'a LibrarySnapshot,
    pub(crate) configuration: ConfigurationEdit<'a>,
    pub(crate) authorization: Authorization,
}

impl ScopeTransaction<'_> {
    pub(crate) fn run_cli(
        &self,
        verify_scope: impl Fn() -> Result<(), SaveError>,
    ) -> Result<TransactionResult, SaveError> {
        self.configuration.previous(self.target)?;
        let mut batch = Batch::new(self.target);
        if let Err(outcome) = self.preflight() {
            batch.outcomes.push(outcome);
        } else {
            let previous = self.configuration.previous(self.target)?;
            self.apply_batch(&mut batch, &previous, verify_scope);
        }
        Ok(batch.result(|| observe(self.target, self.desired, self.library)))
    }

    fn preflight(&self) -> Result<(), ApplyOutcome> {
        for item in self.prepared.plan.items() {
            self.validate(item)?;
        }
        Ok(())
    }

    fn validate(&self, item: &PlanItem) -> Result<(), ApplyOutcome> {
        if item.safety == Safety::Blocked {
            return Err(outcome(item, Outcome::Blocked, item.reason.clone()));
        }
        if item.safety == Safety::Guarded && self.authorization == Authorization::SafeOnly {
            return Err(outcome(
                item,
                Outcome::NotAuthorized,
                "This change needs confirmation; review the path before using --force".to_owned(),
            ));
        }
        if !mutations_unprotected(self.prepared, self.target, item) {
            return Err(outcome(
                item,
                Outcome::Blocked,
                "Git status changed or could not be checked; review the changes and retry"
                    .to_owned(),
            ));
        }
        item.validate_for_transaction(self.target)
            .map_err(|error| failed_outcome(item, error))
    }

    fn apply_batch(
        &self,
        batch: &mut Batch<'_>,
        previous: &EntryFingerprint,
        verify_scope: impl Fn() -> Result<(), SaveError>,
    ) {
        for item in self.prepared.plan.items() {
            if let Err(error) = verify_scope() {
                batch.configuration_error = Some(failed(error));
                return;
            }
            if let Err(outcome) = self.perform(item, &mut batch.journal) {
                batch.outcomes.push(outcome);
                return;
            }
            batch
                .outcomes
                .push(outcome(item, Outcome::Applied, "applied".to_owned()));
        }
        match self.publish_configuration(previous, &mut batch.journal, verify_scope) {
            Ok(()) => batch.committed = true,
            Err(error) => batch.configuration_error = Some(error),
        }
    }

    fn publish_configuration(
        &self,
        previous: &EntryFingerprint,
        journal: &mut Journal<'_>,
        verify_scope: impl Fn() -> Result<(), SaveError>,
    ) -> Result<(), ApplyFailure> {
        journal.verify()?;
        verify_scope().map_err(failed)?;
        self.configuration.publish(self.target, previous, journal)?;
        for item in self.prepared.plan.items() {
            item.verify_source()?;
        }
        self.configuration
            .verify_published(self.target, previous, journal)?;
        verify_scope().map_err(failed)
    }

    fn perform(&self, item: &PlanItem, journal: &mut Journal<'_>) -> Result<(), ApplyOutcome> {
        self.validate(item)?;
        item.apply_in_transaction(journal)
            .map_err(|error| failed_outcome(item, error))
    }
}

struct Batch<'a> {
    journal: Journal<'a>,
    outcomes: Vec<ApplyOutcome>,
    committed: bool,
    configuration_error: Option<ApplyFailure>,
}

impl<'a> Batch<'a> {
    fn new(target: &'a Target) -> Self {
        Self {
            journal: Journal::new(target),
            outcomes: Vec::new(),
            committed: false,
            configuration_error: None,
        }
    }

    fn result(self, observe_final: impl FnOnce() -> ObservedState) -> TransactionResult {
        let Self {
            journal,
            outcomes,
            committed,
            configuration_error,
        } = self;
        let pending_recovery =
            matches!(configuration_error, Some(ApplyFailure::RecoveryRequired(_)))
                || outcomes
                    .iter()
                    .any(|item| item.outcome == Outcome::RecoveryRequired);
        let cleanup = if committed {
            journal.finish()
        } else {
            journal.rollback(pending_recovery)
        };
        let mut outcomes = outcomes;
        if !committed {
            mark_reversed_outcomes(
                &mut outcomes,
                !pending_recovery && cleanup.recovery.is_empty(),
            );
        }
        TransactionResult {
            apply: ApplyResult {
                outcomes,
                final_observed: observe_final(),
            },
            committed,
            configuration_error: configuration_error.map(describe_failure),
            recovery: cleanup.recovery,
            retained: cleanup.retained,
        }
    }
}

fn mark_reversed_outcomes(outcomes: &mut [ApplyOutcome], restored: bool) {
    for applied in outcomes
        .iter_mut()
        .filter(|item| item.outcome == Outcome::Applied)
    {
        if restored {
            applied.outcome = Outcome::RolledBack;
            applied.message = "A later change failed; the original state was restored".to_owned();
        } else {
            applied.outcome = Outcome::RecoveryRequired;
            applied.message =
                "The transaction could not be fully restored; see the recovery paths".to_owned();
        }
    }
}

fn mutations_unprotected(prepared: &PreparedPlan, target: &Target, item: &PlanItem) -> bool {
    git_protected_paths(item).into_iter().flatten().all(|path| {
        let expected = prepared
            .git_facts
            .get(path)
            .and_then(|facts| facts.as_ref().ok());
        match (expected, target_path_facts(target, path).ok()) {
            (Some(expected), Some(current)) => git_protection_matches(expected, &current),
            _ => false,
        }
    })
}

fn path_unprotected(target: &Target, path: &Path) -> bool {
    target_path_facts(target, path).is_ok_and(|facts| git_protection_matches(&facts, &facts))
}

fn require_fingerprint(path: &Path, expected: &EntryFingerprint) -> Result<(), ApplyFailure> {
    if &fingerprint(path) == expected {
        Ok(())
    } else {
        Err(ApplyFailure::Changed)
    }
}

fn failed_outcome(item: &PlanItem, error: ApplyFailure) -> ApplyOutcome {
    let state = match error {
        ApplyFailure::Changed => Outcome::Blocked,
        ApplyFailure::Failed(_) => Outcome::Failed,
        ApplyFailure::RolledBack(_) => Outcome::RolledBack,
        ApplyFailure::RecoveryRequired(_) => Outcome::RecoveryRequired,
    };
    outcome(item, state, describe_failure(error))
}

fn describe_failure(error: ApplyFailure) -> String {
    match error {
        ApplyFailure::Changed => "path changed after planning".to_owned(),
        ApplyFailure::Failed(message)
        | ApplyFailure::RolledBack(message)
        | ApplyFailure::RecoveryRequired(message) => message,
    }
}
