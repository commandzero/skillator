//! Private bounded backup containers and identity checks.
use super::*;
use crate::fs_safety::{EntryIdentity, PhysicalDirectory};

pub(super) fn unique_artifact(parent: &Path, kind: &str) -> PathBuf {
    let sequence = OPERATION_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".skillator-{kind}-{}-{sequence}",
        std::process::id()
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ContainerIdentity {
    pub(super) device: u64,
    pub(super) inode: u64,
}

impl ContainerIdentity {
    pub(super) fn read(path: &Path) -> std::io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err(std::io::Error::other(
                "backup container is not a physical directory",
            ));
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }

    pub(super) fn contents(self, path: &Path) -> std::io::Result<Option<PathBuf>> {
        if Self::read(path)? != self {
            return Err(std::io::Error::other("backup container changed"));
        }
        let mut entries = fs::read_dir(path)?;
        let payload = entries.next().transpose()?.map(|entry| entry.path());
        if entries.next().transpose()?.is_some() || Self::read(path)? != self {
            return Err(std::io::Error::other(
                "backup container changed or has multiple entries",
            ));
        }
        Ok(payload)
    }

    pub(super) fn remove_empty(self, path: &Path) -> std::io::Result<()> {
        let (parent, name) = physical_parent(path)?;
        let current = parent.child(name)?.identity()?;
        if Self::from(current) != self {
            return Err(std::io::Error::other("backup container changed"));
        }
        parent.remove_empty(name, current)
    }
}

impl From<EntryIdentity> for ContainerIdentity {
    fn from(entry: EntryIdentity) -> Self {
        Self {
            device: entry.device,
            inode: entry.inode,
        }
    }
}

pub(super) fn physical_parent(
    path: &Path,
) -> std::io::Result<(PhysicalDirectory, &std::ffi::OsStr)> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("path has no parent"))?;
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("path has no basename"))?;
    Ok((PhysicalDirectory::open(parent)?, name))
}

#[derive(Debug, Clone)]
pub(super) struct BackupArtifact {
    pub(super) container: PathBuf,
    pub(super) payload: PathBuf,
    pub(super) identity: ContainerIdentity,
}

impl BackupArtifact {
    pub(super) fn create(parent: &Path, destination: &Path) -> Result<Self, ApplyFailure> {
        Self::create_container(parent, destination, "backup")
    }

    pub(super) fn stage(parent: &Path, destination: &Path) -> Result<Self, ApplyFailure> {
        Self::create_container(parent, destination, "stage")
    }

    pub(super) fn stage_in(
        directory: &PhysicalDirectory,
        parent: &Path,
        destination: &Path,
    ) -> Result<Self, ApplyFailure> {
        Self::create_in(directory, parent, destination, "stage")
    }

    fn create_container(
        parent: &Path,
        destination: &Path,
        kind: &str,
    ) -> Result<Self, ApplyFailure> {
        let directory = PhysicalDirectory::open(parent).map_err(failed)?;
        Self::create_in(&directory, parent, destination, kind)
    }

    fn create_in(
        directory: &PhysicalDirectory,
        parent: &Path,
        destination: &Path,
        kind: &str,
    ) -> Result<Self, ApplyFailure> {
        let basename = destination
            .file_name()
            .ok_or_else(|| ApplyFailure::Failed("destination has no basename".to_owned()))?;
        loop {
            let container = unique_artifact(parent, kind);
            if reserve_artifact(directory, parent, &container)? {
                return Self::identify_created(directory, container, basename);
            }
        }
    }

    fn identify_created(
        parent: &PhysicalDirectory,
        container: PathBuf,
        basename: &std::ffi::OsStr,
    ) -> Result<Self, ApplyFailure> {
        let identity = identify_new_directory(parent, &container)?;
        Ok(Self {
            payload: container.join(basename),
            container,
            identity,
        })
    }

    pub(super) fn open(&self) -> std::io::Result<PhysicalDirectory> {
        let directory = PhysicalDirectory::open(&self.container)?;
        if ContainerIdentity::from(directory.identity()?) != self.identity {
            return Err(std::io::Error::other("backup container changed"));
        }
        Ok(directory)
    }

    pub(super) fn matches(&self, expected: &EntryFingerprint) -> bool {
        self.identity
            .contents(&self.container)
            .ok()
            .flatten()
            .as_ref()
            == Some(&self.payload)
            && &fingerprint(&self.payload) == expected
            && self
                .identity
                .contents(&self.container)
                .ok()
                .flatten()
                .as_ref()
                == Some(&self.payload)
    }

    pub(super) fn remove_empty(&self) -> std::io::Result<()> {
        self.identity.remove_empty(&self.container)
    }

    pub(super) fn cleanup_empty(&self) -> Result<(), ApplyFailure> {
        self.remove_empty().map_err(|error| {
            ApplyFailure::RecoveryRequired(format!(
                "An empty backup folder could not be removed at {}: {error}",
                self.container.display()
            ))
        })
    }

    pub(super) fn capture(&self, source: &Path) -> Result<(), ApplyFailure> {
        if self
            .identity
            .contents(&self.container)
            .map_err(failed)?
            .is_some()
        {
            return Err(ApplyFailure::Changed);
        }
        if let Err(error) = rename_noreplace(source, &self.payload) {
            self.cleanup_empty()?;
            return Err(failed(error));
        }
        Ok(())
    }

    pub(super) fn remove_payload(&self) -> std::io::Result<()> {
        if self.identity.contents(&self.container)?.as_ref() != Some(&self.payload) {
            return Err(std::io::Error::other("backup container changed"));
        }
        remove_any(&self.payload)
    }

    pub(super) fn restore(&self, destination: &Path) -> std::io::Result<()> {
        if self.identity.contents(&self.container)?.as_ref() != Some(&self.payload) {
            return Err(std::io::Error::other("backup container changed"));
        }
        rename_noreplace(&self.payload, destination)
    }
}

fn reserve_artifact(
    directory: &PhysicalDirectory,
    parent: &Path,
    container: &Path,
) -> Result<bool, ApplyFailure> {
    #[cfg(test)]
    test_faults::reach_checkpoint(Checkpoint::ArtifactParentChecked, parent);
    if !directory.is_at(parent) {
        return Err(ApplyFailure::Changed);
    }
    let name = container
        .file_name()
        .expect("generated container has a basename");
    match directory.create(name, rustix::fs::Mode::RWXU) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(failed(error)),
    }
}

pub(super) fn identify_new_directory(
    parent: &PhysicalDirectory,
    path: &Path,
) -> Result<ContainerIdentity, ApplyFailure> {
    let name = path.file_name().expect("created directory has a basename");
    let result = parent.child(name).and_then(|child| {
        if child.is_at(path) {
            child.identity()
        } else {
            Err(std::io::Error::other(
                "parent or child changed during creation",
            ))
        }
    });
    result.map(ContainerIdentity::from).map_err(|error| {
        ApplyFailure::RecoveryRequired(format!(
            "A directory created at {} could not be verified: {error}",
            path.display()
        ))
    })
}
