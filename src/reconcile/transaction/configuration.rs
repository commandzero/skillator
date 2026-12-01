//! Reversible publication of a scope configuration.
use super::*;
use crate::config::Fingerprint;
use crate::fs_safety::PhysicalDirectory;
use journal::Cleanup;

pub(crate) struct ConfigurationEdit<'a> {
    pub(crate) path: &'a Path,
    pub(crate) bytes: &'a [u8],
    pub(crate) expected: &'a Fingerprint,
}

impl ConfigurationEdit<'_> {
    pub(crate) fn changed(&self) -> bool {
        self.expected != &Fingerprint::for_bytes(self.bytes)
    }

    /// Keep the undo record until a save verifies the inputs to its prepared reconciliation.
    pub(crate) fn publish_checked(
        &self,
        target: &Target,
        verify_scope: impl FnOnce() -> Result<(), SaveError>,
    ) -> Result<Cleanup, SaveError> {
        let previous = self.previous(target)?;
        let mut journal = Journal::new(target);
        let publication = self.publish(target, &previous, &mut journal);
        let preserve_holdings = matches!(publication, Err(ApplyFailure::RecoveryRequired(_)));
        let result = publication
            .and_then(|()| self.verify_published(target, &previous, &journal))
            .map_err(save_failure)
            .and_then(|()| verify_scope());
        match result {
            Ok(()) => Ok(journal.finish()),
            Err(error) => Err(rollback_configuration(journal, error, preserve_holdings)),
        }
    }

    pub(super) fn previous(&self, target: &Target) -> Result<EntryFingerprint, SaveError> {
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

    pub(super) fn publish(
        &self,
        target: &Target,
        previous: &EntryFingerprint,
        journal: &mut Journal<'_>,
    ) -> Result<(), ApplyFailure> {
        self.verify_current(target, previous)?;
        if self.changed() {
            journal.publish_configuration(self.path, previous, self.bytes)?;
            let parent = self
                .path
                .parent()
                .ok_or_else(|| failed("configuration has no parent"))?;
            PhysicalDirectory::open(parent)
                .and_then(|directory| directory.sync())
                .map_err(failed)?;
        }
        #[cfg(test)]
        test_faults::reach_checkpoint(Checkpoint::ConfigurationPublished, self.path);
        Ok(())
    }

    pub(super) fn verify_published(
        &self,
        target: &Target,
        previous: &EntryFingerprint,
        journal: &Journal<'_>,
    ) -> Result<(), ApplyFailure> {
        journal.verify()?;
        // A repair can change the filesystem without adding a configuration undo record.
        if !self.changed() {
            self.verify_current(target, previous)?;
        }
        Ok(())
    }
}

fn rollback_configuration(
    journal: Journal<'_>,
    error: SaveError,
    preserve_holdings: bool,
) -> SaveError {
    let cleanup = journal.rollback(preserve_holdings);
    if cleanup.recovery.is_empty() {
        return error;
    }
    SaveError::Io(std::io::Error::other(format!(
        "{error}\n{}",
        cleanup.recovery.join("\n")
    )))
}

fn save_failure(error: ApplyFailure) -> SaveError {
    SaveError::Io(std::io::Error::other(describe_failure(error)))
}
