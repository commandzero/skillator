//! Scope plan preconditions and reversible execution.
use super::journal::Stage;
use super::*;
use crate::reconcile::execution::{MaterializationStage, require_removal_identity};

impl PlanItem {
    pub(super) fn verify_source(&self) -> Result<(), ApplyFailure> {
        if let Some(materialization) = self.materialization() {
            materialization.validate_source().map_err(|error| {
                failed(format!(
                    "source {} for {} is unavailable or has changed: {}",
                    materialization.source.display(),
                    self.path.display(),
                    describe_failure(error)
                ))
            })?;
        }
        Ok(())
    }

    pub(super) fn validate_for_transaction(&self, target: &Target) -> Result<(), ApplyFailure> {
        let path = &self.path;
        ensure_contained_physical_parent(path, target.root())?;
        match &self.operation {
            Operation::WriteFile { expected, .. } | Operation::DiscardArtifact { expected } => {
                require_fingerprint(path, expected)
            }
            Operation::Remove {
                expected, identity, ..
            } => {
                require_removal_identity(path, *identity)?;
                require_fingerprint(path, expected)
            }
            Operation::CreateDirectory => require_fingerprint(path, &EntryFingerprint::Missing),
            Operation::Materialize { expected, .. } => {
                require_fingerprint(path, expected)?;
                self.verify_source()
            }
            Operation::Recover {
                artifact,
                artifact_expected,
                container,
                destination,
                destination_expected,
            } => {
                ensure_contained_physical_parent(destination, target.root())?;
                validate_backup(artifact, artifact_expected, container.as_ref())?;
                require_fingerprint(destination, destination_expected)
            }
            Operation::RemoveEmptyArtifact { identity } => validate_empty(path, *identity),
            Operation::None => Err(failed(&self.reason)),
        }
    }

    pub(super) fn apply_in_transaction(
        &self,
        journal: &mut Journal<'_>,
    ) -> Result<(), ApplyFailure> {
        let path = &self.path;
        match &self.operation {
            Operation::CreateDirectory => journal.ensure_directories(path),
            Operation::WriteFile { bytes, expected } => {
                journal.publish(path, expected, Stage::Bytes(bytes))
            }
            Operation::Materialize { expected, .. } => {
                let materialization = self.materialization().expect("materialization operation");
                let source = materialization.validate_source()?;
                let stage = match materialization.kind {
                    MaterializationKind::Linked => Stage::Link(&source),
                    MaterializationKind::Copied => {
                        let EntryFingerprint::Directory(tree) = materialization.source_expected
                        else {
                            return Err(ApplyFailure::Changed);
                        };
                        Stage::Copy(tree)
                    }
                };
                journal.publish(path, expected, stage)
            }
            Operation::Remove {
                expected, identity, ..
            } => journal.displace(path, expected, *identity),
            Operation::DiscardArtifact { expected } => journal.displace(path, expected, None),
            Operation::Recover {
                artifact,
                artifact_expected,
                container,
                destination,
                ..
            } => journal.restore_artifact(
                (artifact, artifact_expected),
                destination,
                container.as_ref(),
            ),
            Operation::RemoveEmptyArtifact { identity } => {
                validate_empty(path, *identity)?;
                journal.displace(
                    path,
                    &EntryFingerprint::Directory(TreeSnapshot {
                        entries: Default::default(),
                    }),
                    None,
                )
            }
            Operation::None => Err(failed(&self.reason)),
        }
    }

    fn materialization(&self) -> Option<MaterializationStage<'_>> {
        match &self.operation {
            Operation::Materialize {
                source,
                metadata_name,
                source_expected,
                kind,
                expected,
            } => Some(MaterializationStage {
                source,
                metadata_name,
                source_expected,
                kind,
                expected,
            }),
            _ => None,
        }
    }
}

fn validate_backup(
    path: &Path,
    expected: &EntryFingerprint,
    container: Option<&BackupArtifact>,
) -> Result<(), ApplyFailure> {
    match container {
        Some(container) if container.matches(expected) => Ok(()),
        Some(_) => Err(ApplyFailure::Changed),
        None => require_fingerprint(path, expected),
    }
}

fn validate_empty(path: &Path, identity: ContainerIdentity) -> Result<(), ApplyFailure> {
    if identity.contents(path).is_ok_and(|entry| entry.is_none()) {
        Ok(())
    } else {
        Err(ApplyFailure::Changed)
    }
}
