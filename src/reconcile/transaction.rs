//! Apply CLI enablement edits with one undo journal and a final configuration write.
use super::*;
use crate::config::{Fingerprint, SaveError};
use crate::fs_safety::PhysicalDirectory;

mod journal;
mod operations;
use journal::Journal;

pub(crate) struct ConfigurationEdit<'a> {
    pub(crate) path: &'a Path,
    pub(crate) bytes: &'a [u8],
    pub(crate) expected: &'a Fingerprint,
}

impl ConfigurationEdit<'_> {
    pub(crate) fn changed(&self) -> bool {
        self.expected != &Fingerprint::for_bytes(self.bytes)
    }

    fn previous(&self, target: &Target) -> Result<EntryFingerprint, SaveError> {
        ensure_contained_physical_parent(self.path, target.root()).map_err(save_failure)?;
        let entry = fingerprint(self.path);
        let current = match &entry {
            EntryFingerprint::Missing => Fingerprint::Absent,
            EntryFingerprint::File(bytes) => Fingerprint::for_bytes(bytes),
            _ => return Err(SaveError::Stale),
        };
        if &current == self.expected {
            Ok(entry)
        } else {
            Err(SaveError::Stale)
        }
    }

    fn verify_current(
        &self,
        target: &Target,
        expected: &EntryFingerprint,
    ) -> Result<(), ApplyFailure> {
        if !path_unprotected(target, self.path) {
            return Err(failed(
                "configuration Git protection changed; review it and retry",
            ));
        }
        ensure_contained_physical_parent(self.path, target.root())?;
        require_fingerprint(self.path, expected)
    }

    fn publish(
        &self,
        target: &Target,
        previous: &EntryFingerprint,
        journal: &mut Journal<'_>,
    ) -> Result<(), ApplyFailure> {
        self.verify_current(target, previous)?;
        if !self.changed() {
            return Ok(());
        }
        journal.publish_configuration(self.path, previous, self.bytes)?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| failed("configuration has no parent"))?;
        PhysicalDirectory::open(parent)
            .and_then(|directory| directory.sync())
            .map_err(failed)
    }
}

fn save_failure(error: ApplyFailure) -> SaveError {
    SaveError::Io(std::io::Error::other(describe_failure(error)))
}

pub(crate) struct TransactionResult {
    pub(crate) apply: ApplyResult,
    pub(crate) committed: bool,
    pub(crate) configuration_error: Option<String>,
    pub(crate) recovery: Vec<String>,
    pub(crate) retained: Vec<PathBuf>,
}

pub(crate) struct CliTransaction<'a> {
    pub(crate) prepared: &'a PreparedPlan,
    pub(crate) target: &'a Target,
    pub(crate) desired: &'a RepositoryConfig,
    pub(crate) library: &'a LibrarySnapshot,
    pub(crate) configuration: ConfigurationEdit<'a>,
    pub(crate) authorization: Authorization,
}

impl CliTransaction<'_> {
    pub(crate) fn run(&self) -> Result<TransactionResult, SaveError> {
        self.configuration.previous(self.target)?;
        let mut batch = Batch::new(self.target);
        if let Err(outcome) = self.preflight() {
            batch.outcomes.push(outcome);
        } else {
            let previous = self.configuration.previous(self.target)?;
            self.apply_batch(&mut batch, &previous);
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
        item.validate_for_cli(self.target)
            .map_err(|error| failed_outcome(item, error))
    }

    fn apply_batch(&self, batch: &mut Batch<'_>, previous: &EntryFingerprint) {
        for item in self.prepared.plan.items() {
            if let Err(outcome) = self.perform(item, &mut batch.journal) {
                batch.outcomes.push(outcome);
                return;
            }
            batch
                .outcomes
                .push(outcome(item, Outcome::Applied, "applied".to_owned()));
        }
        match self.publish_configuration(previous, &mut batch.journal) {
            Ok(()) => batch.committed = true,
            Err(error) => batch.configuration_error = Some(error),
        }
    }

    fn publish_configuration(
        &self,
        previous: &EntryFingerprint,
        journal: &mut Journal<'_>,
    ) -> Result<(), ApplyFailure> {
        journal.verify()?;
        self.configuration.publish(self.target, previous, journal)?;
        #[cfg(test)]
        test_faults::reach_checkpoint(Checkpoint::ConfigurationPublished, self.configuration.path);
        for item in self.prepared.plan.items() {
            item.verify_cli_source()?;
        }
        journal.verify()?;
        // A repair can change the filesystem without adding a configuration undo record.
        if !self.configuration.changed() {
            self.configuration.verify_current(self.target, previous)?;
        }
        Ok(())
    }

    fn perform(&self, item: &PlanItem, journal: &mut Journal<'_>) -> Result<(), ApplyOutcome> {
        self.validate(item)?;
        item.apply_for_cli(journal)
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
    mutation_paths(item).into_iter().flatten().all(|path| {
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
