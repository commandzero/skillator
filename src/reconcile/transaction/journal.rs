//! Filesystem undo records for a CLI enablement transaction.
use super::*;
use std::os::unix::fs::MetadataExt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    identity: (u64, u64, u32),
    fingerprint: EntryFingerprint,
}

impl Stamp {
    pub(super) fn read(path: &Path) -> Result<Self, ApplyFailure> {
        let identity = entry_identity(path).map_err(failed)?;
        let fingerprint = fingerprint(path);
        if matches!(
            fingerprint,
            EntryFingerprint::Missing | EntryFingerprint::Uninspectable
        ) || entry_identity(path).ok() != Some(identity)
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

fn entry_identity(path: &Path) -> std::io::Result<(u64, u64, u32)> {
    let metadata = fs::symlink_metadata(path)?;
    Ok((metadata.dev(), metadata.ino(), metadata.mode()))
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

struct Holding {
    artifact: BackupArtifact,
    expected: Vec<Stamp>,
}

impl Holding {
    fn cleanup(&self, target: &Target) -> Result<(), ApplyFailure> {
        ensure_contained_physical_parent(&self.artifact.container, target.root())?;
        let contents = self
            .artifact
            .identity
            .contents(&self.artifact.container)
            .map_err(failed)?;
        if let Some(path) = contents {
            if path != self.artifact.payload
                || !self.expected.iter().any(|stamp| stamp.matches(&path))
            {
                return Err(ApplyFailure::Changed);
            }
            self.artifact.remove_payload().map_err(failed)?;
        }
        self.artifact.cleanup_empty()
    }
}

pub(super) struct Journal<'a> {
    target: &'a Target,
    undo: Vec<Undo>,
    holdings: Vec<Holding>,
    recovered: Vec<BackupArtifact>,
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
                fs::create_dir(path).map_err(failed)?;
                let identity = ContainerIdentity::read(path).map_err(|error| {
                    recovery_at(path, format!("new folder could not be identified: {error}"))
                })?;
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
        stage: impl FnOnce(&Path) -> Result<(), ApplyFailure>,
    ) -> Result<(), ApplyFailure> {
        let (candidate_path, candidate) = self.stage(path, stage)?;
        self.displace(path, expected)?;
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
            return self.publish(path, expected, |stage| stage_bytes(stage, bytes));
        }
        let (stage, installed) = self.stage(path, |stage| stage_bytes(stage, bytes))?;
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

    fn stage(
        &mut self,
        path: &Path,
        write: impl FnOnce(&Path) -> Result<(), ApplyFailure>,
    ) -> Result<(PathBuf, Stamp), ApplyFailure> {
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
        write(&holder.payload)?;
        let candidate = Stamp::read(&holder.payload)?;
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
    ) -> Result<(), ApplyFailure> {
        if *expected == EntryFingerprint::Missing {
            return require_fingerprint(path, expected);
        }
        let prior = Stamp::read(path)?;
        if &prior.fingerprint != expected {
            return Err(ApplyFailure::Changed);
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

    pub(super) fn rollback(self, preserve_holdings: bool) -> Vec<String> {
        let (directories, moves): (Vec<_>, Vec<_>) = self
            .undo
            .into_iter()
            .rev()
            .partition(|undo| matches!(undo, Undo::Directory { .. }));
        let mut errors = reverse_changes(self.target, moves);
        if errors.is_empty() && !preserve_holdings {
            errors.extend(clean_holdings(self.target, &self.holdings));
        } else {
            errors.extend(retained_holdings(&self.holdings));
        }
        errors.extend(reverse_changes(self.target, directories));
        errors
    }

    pub(super) fn finish(self) -> Vec<String> {
        let mut errors: Vec<_> = clean_holdings(self.target, &self.holdings).collect();
        for container in self.recovered {
            let result = ensure_contained_physical_parent(&container.container, self.target.root())
                .and_then(|()| container.cleanup_empty());
            if let Err(error) = result {
                errors.push(describe_failure(error));
            }
        }
        errors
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
            Self::Directory { path, identity } => restore_absent_directory(target, &path, identity),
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

fn restore_absent_directory(
    target: &Target,
    path: &Path,
    identity: ContainerIdentity,
) -> Result<(), String> {
    ensure_contained_physical_parent(path, target.root())
        .and_then(|()| identity.remove_empty(path).map_err(failed))
        .map_err(|error| {
            format!(
                "Cannot remove new folder {}: {}",
                path.display(),
                describe_failure(error)
            )
        })
}

fn checked_move(
    target: &Target,
    from: &Path,
    to: &Path,
    stamp: &Stamp,
) -> Result<(), ApplyFailure> {
    validate_move_path(target, from)?;
    validate_move_path(target, to)?;
    if !stamp.matches(from) {
        return Err(ApplyFailure::Changed);
    }
    rename_noreplace(from, to).map_err(failed)?;
    if stamp.matches(to) {
        return Ok(());
    }
    Err(recovery_at(
        to,
        format!("content changed during the move from {}", from.display()),
    ))
}

fn clean_holdings<'a>(
    target: &'a Target,
    holdings: &'a [Holding],
) -> impl Iterator<Item = String> + 'a {
    holdings.iter().rev().filter_map(move |holding| {
        holding.cleanup(target).err().map(|error| {
            format!(
                "Cannot clean transaction files at {}: {}",
                holding.artifact.container.display(),
                describe_failure(error)
            )
        })
    })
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

fn checked_exchange(
    target: &Target,
    (stage, staged): (&Path, &Stamp),
    (path, existing): (&Path, &Stamp),
) -> Result<(), ApplyFailure> {
    use crate::fs_safety::rename_exchange;
    validate_move_path(target, stage)?;
    validate_move_path(target, path)?;
    if !staged.matches(stage) || !existing.matches(path) {
        return Err(ApplyFailure::Changed);
    }
    rename_exchange(stage, path).map_err(failed)?;
    #[cfg(test)]
    test_faults::reach_checkpoint(Checkpoint::ConfigurationExchanged, stage);
    if staged.matches(path) && existing.matches(stage) {
        return Ok(());
    }
    // Neither side can safely be exchanged again once its expected contents are uncertain.
    Err(recovery_at(
        path,
        format!(
            "configuration changed during publication; related content is at {}",
            stage.display()
        ),
    ))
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

fn validate_move_path(target: &Target, path: &Path) -> Result<(), ApplyFailure> {
    ensure_contained_physical_parent(path, target.root())?;
    if !path_unprotected(target, path) {
        return Err(failed(format!(
            "Git protection changed or could not be checked: {}",
            path.display()
        )));
    }
    Ok(())
}

fn reverse_changes(target: &Target, changes: Vec<Undo>) -> Vec<String> {
    changes
        .into_iter()
        .filter_map(|change| change.reverse(target).err())
        .collect()
}
