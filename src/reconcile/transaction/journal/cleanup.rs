//! Archive transaction directories without unlinking their contents or names.
use super::*;
use crate::fs_safety::PhysicalDirectory;

pub(super) struct Holding {
    pub(super) artifact: BackupArtifact,
    pub(super) expected: Vec<Stamp>,
}

impl Holding {
    pub(super) fn cleanup(&self, target: &Target) -> Result<PathBuf, ApplyFailure> {
        let container = &self.artifact.container;
        let identity = self.artifact.identity;
        let Some(payload) = identity.contents(container).map_err(failed)? else {
            return archive_empty(target, container, identity);
        };
        let stamp = self.verified_payload(&payload)?;
        #[cfg(test)]
        test_faults::reach_checkpoint(Checkpoint::ArtifactPayloadVerified, &payload);
        let name = payload.file_name().expect("payload has a basename");
        archive_directory(target, container, identity, |directory| {
            let path = directory.join(name);
            let contains_payload = identity
                .contents(directory)
                .is_ok_and(|entry| entry.as_ref() == Some(&path));
            contains_payload && stamp.matches(&path)
        })
        .map(|retained| retained.join(name))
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

pub(super) fn archive_empty(
    target: &Target,
    path: &Path,
    identity: ContainerIdentity,
) -> Result<PathBuf, ApplyFailure> {
    archive_directory(target, path, identity, |directory| {
        identity
            .contents(directory)
            .is_ok_and(|entry| entry.is_none())
    })
}

fn archive_directory(
    target: &Target,
    path: &Path,
    identity: ContainerIdentity,
    verify: impl Fn(&Path) -> bool,
) -> Result<PathBuf, ApplyFailure> {
    ensure_contained_physical_parent(path, target.root())?;
    let (parent, name) = physical_parent(path).map_err(failed)?;
    let origin = parent.child(name).map_err(failed)?;
    let root = target.lock_path();
    let archive = PhysicalDirectory::open(root).map_err(failed)?;
    let current = ContainerIdentity::from(origin.identity().map_err(failed)?);
    if current != identity || !verify(path) {
        return Err(ApplyFailure::Changed);
    }
    if !origin.is_at(path) || !archive.is_at(root) {
        return Err(ApplyFailure::Changed);
    }
    // Neither platform provides an unlink that checks the expected inode.
    // Moving the directory preserves even entries replaced during cleanup.
    let retained = move_to_archive(&parent, name, &archive, root)?;
    if verify(&retained) && origin.is_at(&retained) {
        Ok(retained)
    } else {
        Err(recovery_at(
            &retained,
            "transaction files changed while being moved and have been preserved".to_owned(),
        ))
    }
}

fn move_to_archive(
    parent: &PhysicalDirectory,
    name: &std::ffi::OsStr,
    archive: &PhysicalDirectory,
    root: &Path,
) -> Result<PathBuf, ApplyFailure> {
    loop {
        let retained = unique_artifact(root, "retained");
        let destination = retained.file_name().expect("archive has a basename");
        match parent.move_child(name, archive, destination) {
            Ok(()) => return Ok(retained),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(failed(error)),
        }
    }
}
