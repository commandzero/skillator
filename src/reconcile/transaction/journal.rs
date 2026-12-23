//! Filesystem undo records for a scope transaction.
use super::*;
use crate::fs_safety::{EntryIdentity, PhysicalDirectory};
use crate::reconcile::artifacts::{identify_new_directory, physical_parent};

mod cleanup;
use cleanup::{Holding, archive_empty};
mod staging;
pub(super) use staging::Stage;
mod paths;
use paths::{checked_exchange, checked_move, validate_move_path};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    identity: EntryIdentity,
    fingerprint: EntryFingerprint,
}

impl Stamp {
    pub(super) fn read(path: &Path) -> Result<Self, ApplyFailure> {
        let identity = EntryIdentity::read(path).map_err(failed)?;
        let fingerprint = fingerprint(path);
        if matches!(
            fingerprint,
            EntryFingerprint::Missing | EntryFingerprint::Uninspectable
        ) || EntryIdentity::read(path).ok() != Some(identity)
        {
            return Err(ApplyFailure::Changed);
        }
        Ok(Self {
            identity,
            fingerprint,
        })
    }

    fn matches(&self, path: &Path) -> bool {
        Self::read(path).is_ok_and(|stamp| &stamp == self)
    }
}

enum Undo {
    Move {
        from: PathBuf,
        to: PathBuf,
        stamp: Stamp,
    },
    Directory {
        path: PathBuf,
        identity: ContainerIdentity,
    },
    Configuration {
        stage: PathBuf,
        path: PathBuf,
        prior: Stamp,
        installed: Stamp,
    },
}

pub(super) struct Journal<'a> {
    target: &'a Target,
    undo: Vec<Undo>,
    holdings: Vec<Holding>,
    recovered: Vec<BackupArtifact>,
}

#[derive(Default)]
pub(crate) struct Cleanup {
    pub(crate) recovery: Vec<String>,
    pub(crate) retained: Vec<PathBuf>,
}

impl<'a> Journal<'a> {
    pub(super) fn new(target: &'a Target) -> Self {
        Self {
            target,
            undo: Vec::new(),
            holdings: Vec::new(),
            recovered: Vec::new(),
        }
    }

    /// A successful independent operation remains reversible until the scope inputs are final.
    pub(super) fn absorb(&mut self, operation: Self) {
        self.undo.extend(operation.undo);
        self.holdings.extend(operation.holdings);
        self.recovered.extend(operation.recovered);
    }

    pub(super) fn ensure_directories(&mut self, path: &Path) -> Result<(), ApplyFailure> {
        let root = self.target.root();
        let relative = path.strip_prefix(root).map_err(failed)?;
        let mut current = root.to_owned();
        for component in relative.components() {
            current.push(component);
            self.ensure_directory(&current)?;
        }
        Ok(())
    }

    fn ensure_directory(&mut self, path: &Path) -> Result<(), ApplyFailure> {
        match ContainerIdentity::read(path) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let (parent, name) = physical_parent(path).map_err(failed)?;
                parent
                    .create(name, rustix::fs::Mode::from_bits_truncate(0o777))
                    .map_err(failed)?;
                let identity = identify_new_directory(&parent, path)?;
                self.undo.push(Undo::Directory {
                    path: path.to_owned(),
                    identity,
                });
                Ok(())
            }
            Err(error) => Err(failed(error)),
        }
    }

    pub(super) fn publish(
        &mut self,
        path: &Path,
        expected: &EntryFingerprint,
        stage: Stage<'_>,
    ) -> Result<(), ApplyFailure> {
        let (candidate_path, candidate) = self.stage(path, stage)?;
        self.displace(path, expected, None)?;
        NoFaults.before_publication(path);
        if NoFaults.fail_publication(path) {
            return Err(failed("injected publication failure"));
        }
        self.record_move(&candidate_path, path, candidate)
    }

    pub(super) fn publish_configuration(
        &mut self,
        path: &Path,
        expected: &EntryFingerprint,
        bytes: &[u8],
    ) -> Result<(), ApplyFailure> {
        if *expected == EntryFingerprint::Missing {
            return self.publish(path, expected, Stage::Bytes(bytes));
        }
        let (stage, installed) = self.stage(path, Stage::Bytes(bytes))?;
        let prior = Stamp::read(path)?;
        if &prior.fingerprint != expected {
            return Err(ApplyFailure::Changed);
        }
        self.holdings
            .last_mut()
            .expect("stage is registered")
            .expected
            .push(prior.clone());
        checked_exchange(self.target, (&stage, &installed), (path, &prior))?;
        self.undo.push(Undo::Configuration {
            stage,
            path: path.to_owned(),
            prior,
            installed,
        });
        Ok(())
    }

    fn stage(&mut self, path: &Path, stage: Stage<'_>) -> Result<(PathBuf, Stamp), ApplyFailure> {
        if NoFaults.fail_staging(path) {
            return Err(failed("injected staging failure"));
        }
        let parent = path
            .parent()
            .ok_or_else(|| failed("destination has no parent"))?;
        self.ensure_directories(parent)?;
        let holder = BackupArtifact::stage(parent, path)?;
        self.holdings.push(Holding {
            artifact: holder.clone(),
            expected: Vec::new(),
        });
        let directory = holder.open().map_err(failed)?;
        let name = holder.payload.file_name().expect("stage has a basename");
        stage.write(&directory, name).map_err(failed)?;
        let candidate = Stamp::read(&holder.payload)?;
        let candidate_is_bound = directory.is_at(&holder.container)
            && directory.entry_identity(name).ok() == Some(candidate.identity);
        if !candidate_is_bound || !stage.matches(&candidate.fingerprint) {
            return Err(recovery_at(
                &holder.container,
                "staged content changed".to_owned(),
            ));
        }
        self.holdings
            .last_mut()
            .expect("stage is registered")
            .expected
            .push(candidate.clone());
        Ok((holder.payload, candidate))
    }

    pub(super) fn displace(
        &mut self,
        path: &Path,
        expected: &EntryFingerprint,
        identity: Option<EntryIdentity>,
    ) -> Result<(), ApplyFailure> {
        if *expected == EntryFingerprint::Missing {
            return require_fingerprint(path, expected);
        }
        let prior = Stamp::read(path)?;
        if &prior.fingerprint != expected
            || identity.is_some_and(|identity| prior.identity != identity)
        {
            return Err(ApplyFailure::Changed);
        }
        if identity.is_some() {
            crate::skillsets::check_removal_payload(path).map_err(failed)?;
        }
        let parent = path
            .parent()
            .ok_or_else(|| failed("destination has no parent"))?;
        let holder = BackupArtifact::create(parent, path)?;
        self.holdings.push(Holding {
            artifact: holder.clone(),
            expected: vec![prior.clone()],
        });
        self.record_move(path, &holder.payload, prior)
    }

    pub(super) fn restore_artifact(
        &mut self,
        (artifact, expected): (&Path, &EntryFingerprint),
        destination: &Path,
        container: Option<&BackupArtifact>,
    ) -> Result<(), ApplyFailure> {
        let stamp = Stamp::read(artifact)?;
        if &stamp.fingerprint != expected {
            return Err(ApplyFailure::Changed);
        }
        self.record_move(artifact, destination, stamp)?;
        self.recovered.extend(container.cloned());
        Ok(())
    }

    fn record_move(&mut self, from: &Path, to: &Path, stamp: Stamp) -> Result<(), ApplyFailure> {
        checked_move(self.target, from, to, &stamp)?;
        self.undo.push(Undo::Move {
            from: to.to_owned(),
            to: from.to_owned(),
            stamp,
        });
        Ok(())
    }

    pub(super) fn verify(&self) -> Result<(), ApplyFailure> {
        let mut entries = std::collections::BTreeMap::new();
        for change in &self.undo {
            change.expected_entries(&mut entries);
            if let Undo::Directory { path, identity } = change
                && ContainerIdentity::read(path).ok() != Some(*identity)
            {
                return Err(failed(format!("new folder changed: {}", path.display())));
            }
        }
        for (path, stamp) in entries {
            verify_entry(self.target, path, stamp)?;
        }
        Ok(())
    }

    pub(super) fn rollback(self, preserve_holdings: bool) -> Cleanup {
        let (directories, moves): (Vec<_>, Vec<_>) = self
            .undo
            .into_iter()
            .rev()
            .partition(|undo| matches!(undo, Undo::Directory { .. }));
        let recovery = reverse_changes(self.target, moves);
        let mut cleanup = if recovery.is_empty() && !preserve_holdings {
            clean_holdings(self.target, &self.holdings)
        } else {
            let mut recovery = recovery;
            recovery.extend(retained_holdings(&self.holdings));
            Cleanup {
                recovery,
                retained: Vec::new(),
            }
        };
        for change in directories {
            if let Undo::Directory { path, identity } = change {
                cleanup.record(&path, archive_empty(self.target, &path, identity));
            }
        }
        cleanup
    }

    pub(super) fn finish(self) -> Cleanup {
        let mut cleanup = clean_holdings(self.target, &self.holdings);
        for container in self.recovered {
            let path = &container.container;
            cleanup.record(path, archive_empty(self.target, path, container.identity));
        }
        cleanup
    }
}

impl Undo {
    fn expected_entries<'a>(
        &'a self,
        entries: &mut std::collections::BTreeMap<&'a Path, Option<&'a Stamp>>,
    ) {
        match self {
            Self::Move { from, to, stamp } => {
                entries.insert(to, None);
                entries.insert(from, Some(stamp));
            }
            Self::Configuration {
                stage,
                path,
                prior,
                installed,
            } => {
                entries.insert(stage, Some(prior));
                entries.insert(path, Some(installed));
            }
            Self::Directory { .. } => {}
        }
    }

    fn reverse(self, target: &Target) -> Result<(), String> {
        match self {
            Self::Move { from, to, stamp } => {
                checked_move(target, &from, &to, &stamp).map_err(|error| {
                    format!(
                        "Cannot restore {} from {}: {}",
                        to.display(),
                        from.display(),
                        describe_failure(error)
                    )
                })
            }
            Self::Directory { .. } => {
                unreachable!("new folders are archived after reversing moves")
            }
            Self::Configuration {
                stage,
                path,
                prior,
                installed,
            } => checked_exchange(target, (&stage, &prior), (&path, &installed)).map_err(|error| {
                format!(
                    "Cannot restore {} from {}: {}",
                    path.display(),
                    stage.display(),
                    describe_failure(error)
                )
            }),
        }
    }
}

fn clean_holdings(target: &Target, holdings: &[Holding]) -> Cleanup {
    let mut cleanup = Cleanup::default();
    for holding in holdings.iter().rev() {
        cleanup.record(&holding.artifact.container, holding.cleanup(target));
    }
    cleanup
}

impl Cleanup {
    fn record(&mut self, path: &Path, result: Result<PathBuf, ApplyFailure>) {
        match result {
            Ok(path) => self.retained.push(path),
            Err(error) => self.recovery.push(format!(
                "Cannot archive transaction files at {}: {}",
                path.display(),
                describe_failure(error)
            )),
        }
    }
}

fn retained_holdings(holdings: &[Holding]) -> impl Iterator<Item = String> + '_ {
    holdings.iter().map(|holding| {
        format!(
            "Transaction files retained at {}",
            holding.artifact.container.display()
        )
    })
}

fn recovery_at(path: &Path, reason: String) -> ApplyFailure {
    ApplyFailure::RecoveryRequired(format!("{}: {reason}", path.display()))
}

fn verify_entry(target: &Target, path: &Path, stamp: Option<&Stamp>) -> Result<(), ApplyFailure> {
    validate_move_path(target, path)?;
    let matches = match stamp {
        Some(stamp) => stamp.matches(path),
        None => fingerprint(path) == EntryFingerprint::Missing,
    };
    if matches {
        Ok(())
    } else {
        Err(failed(format!(
            "transaction path changed: {}",
            path.display()
        )))
    }
}

fn reverse_changes(target: &Target, changes: Vec<Undo>) -> Vec<String> {
    changes
        .into_iter()
        .filter_map(|change| change.reverse(target).err())
        .collect()
}
