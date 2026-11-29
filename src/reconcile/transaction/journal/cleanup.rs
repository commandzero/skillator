//! Dispose of a payload only after isolating and verifying the entry moved.
use super::*;
use crate::fs_safety::PhysicalDirectory;

pub(super) struct Holding {
    pub(super) artifact: BackupArtifact,
    pub(super) expected: Vec<Stamp>,
}

impl Holding {
    pub(super) fn cleanup(&self, target: &Target) -> Result<(), ApplyFailure> {
        ensure_contained_physical_parent(&self.artifact.container, target.root())?;
        let contents = self
            .artifact
            .identity
            .contents(&self.artifact.container)
            .map_err(failed)?;
        if let Some(path) = contents {
            let stamp = self.verified_payload(&path)?;
            let origin = self.artifact.open().map_err(failed)?;
            #[cfg(test)]
            test_faults::reach_checkpoint(Checkpoint::ArtifactPayloadVerified, &path);
            dispose_payload(&origin, &path, stamp)?;
        }
        self.artifact.cleanup_empty()
    }

    fn verified_payload(&self, path: &Path) -> Result<&Stamp, ApplyFailure> {
        if path != self.artifact.payload {
            return Err(ApplyFailure::Changed);
        }
        self.expected
            .iter()
            .find(|stamp| stamp.matches(path))
            .ok_or(ApplyFailure::Changed)
    }
}

fn dispose_payload(
    origin: &PhysicalDirectory,
    path: &Path,
    expected: &Stamp,
) -> Result<(), ApplyFailure> {
    let parent = path
        .parent()
        .ok_or_else(|| failed("payload has no parent"))?;
    let name = path
        .file_name()
        .ok_or_else(|| failed("payload has no basename"))?;
    if !origin.is_at(parent) {
        return Err(recovery_at(
            path,
            "payload container changed during cleanup".to_owned(),
        ));
    }
    let quarantine = BackupArtifact::stage_in(origin, parent, path)?;
    let isolated = quarantine
        .open()
        .map_err(|error| recovery_at(&quarantine.container, error.to_string()))?;
    if let Err(error) = origin.move_child(name, &isolated, name) {
        quarantine.cleanup_empty()?;
        return Err(failed(error));
    }
    verify_and_remove(origin, (&isolated, &quarantine), path, expected)
}

fn verify_and_remove(
    origin: &PhysicalDirectory,
    (isolated, quarantine): (&PhysicalDirectory, &BackupArtifact),
    path: &Path,
    expected: &Stamp,
) -> Result<(), ApplyFailure> {
    let name = path.file_name().expect("isolated payload has a basename");
    if !isolated.is_at(&quarantine.container) || !expected.matches(&quarantine.payload) {
        return restore_unverified(origin, isolated, quarantine, path);
    }
    isolated
        .remove_verified(name, expected.identity)
        .map_err(|error| recovery_at(&quarantine.payload, error.to_string()))?;
    quarantine.cleanup_empty()
}

fn restore_unverified(
    origin: &PhysicalDirectory,
    isolated: &PhysicalDirectory,
    quarantine: &BackupArtifact,
    path: &Path,
) -> Result<(), ApplyFailure> {
    let name = path.file_name().expect("isolated payload has a basename");
    if isolated.move_child(name, origin, name).is_ok() {
        quarantine.cleanup_empty()?;
        return Err(recovery_at(
            path,
            "payload changed during cleanup and was preserved".to_owned(),
        ));
    }
    Err(recovery_at(
        &quarantine.payload,
        format!(
            "payload changed during cleanup and could not be returned to {}",
            path.display()
        ),
    ))
}
