//! Use verified parent handles for reversible publication and rollback.
use super::*;
use std::ffi::OsStr;

struct Entry<'a> {
    path: &'a Path,
    parent: PhysicalDirectory,
    name: &'a OsStr,
}

impl<'a> Entry<'a> {
    fn open(target: &Target, path: &'a Path) -> Result<Self, ApplyFailure> {
        validate_move_path(target, path)?;
        let (parent, name) = physical_parent(path).map_err(failed)?;
        Ok(Self { path, parent, name })
    }

    fn parent_matches(&self) -> bool {
        self.path
            .parent()
            .is_some_and(|path| self.parent.is_at(path))
    }

    fn matches(&self, stamp: &Stamp) -> bool {
        self.parent_matches()
            && stamp.matches(self.path)
            && self.parent.entry_identity(self.name).ok() == Some(stamp.identity)
    }
}

pub(super) fn checked_move(
    target: &Target,
    from: &Path,
    to: &Path,
    stamp: &Stamp,
) -> Result<(), ApplyFailure> {
    let source = Entry::open(target, from)?;
    let destination = Entry::open(target, to)?;
    if !source.matches(stamp) || !destination.parent_matches() {
        return Err(ApplyFailure::Changed);
    }
    source
        .parent
        .move_child(source.name, &destination.parent, destination.name)
        .map_err(failed)?;
    if source.parent_matches() && destination.matches(stamp) {
        return Ok(());
    }
    Err(recovery_at(
        to,
        format!("content changed during the move from {}", from.display()),
    ))
}

pub(super) fn checked_exchange(
    target: &Target,
    (stage, staged): (&Path, &Stamp),
    (path, existing): (&Path, &Stamp),
) -> Result<(), ApplyFailure> {
    let source = Entry::open(target, stage)?;
    let destination = Entry::open(target, path)?;
    if !source.matches(staged) || !destination.matches(existing) {
        return Err(ApplyFailure::Changed);
    }
    source
        .parent
        .exchange_child(source.name, &destination.parent, destination.name)
        .map_err(failed)?;
    #[cfg(test)]
    test_faults::reach_checkpoint(Checkpoint::ConfigurationExchanged, stage);
    if source.matches(existing) && destination.matches(staged) {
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

pub(super) fn validate_move_path(target: &Target, path: &Path) -> Result<(), ApplyFailure> {
    ensure_contained_physical_parent(path, target.root())?;
    if !path_unprotected(target, path) {
        return Err(failed(format!(
            "Git protection changed or could not be checked: {}",
            path.display()
        )));
    }
    Ok(())
}
