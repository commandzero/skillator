use std::path::{Path, PathBuf};

thread_local! {
    static STAGING_FAILURE: std::cell::RefCell<Option<Fault>> = const { std::cell::RefCell::new(None) };
    static NEXT_CHECKPOINT: std::cell::RefCell<Option<CheckpointHook>> = const { std::cell::RefCell::new(None) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Checkpoint {
    ConfigurationPublished,
    ConfigurationExchanged,
}

struct CheckpointHook {
    checkpoint: Checkpoint,
    run: Box<dyn FnOnce(&Path)>,
}

pub(crate) fn on_next_checkpoint(checkpoint: Checkpoint, run: impl FnOnce(&Path) + 'static) {
    NEXT_CHECKPOINT.set(Some(CheckpointHook {
        checkpoint,
        run: Box::new(run),
    }));
}

pub(super) fn reach_checkpoint(checkpoint: Checkpoint, path: &Path) {
    let hook =
        NEXT_CHECKPOINT.with_borrow_mut(|hook| hook.take_if(|hook| hook.checkpoint == checkpoint));
    if let Some(hook) = hook {
        (hook.run)(path);
    }
}

struct Fault {
    path: PathBuf,
    run: Box<dyn FnOnce() -> bool>,
}

pub(crate) fn fail_next_staging_at(path: PathBuf) {
    on_next_staging(path, || true);
}

pub(crate) fn on_next_staging(path: PathBuf, run: impl FnOnce() -> bool + 'static) {
    STAGING_FAILURE.set(Some(Fault {
        path,
        run: Box::new(run),
    }));
}

pub(super) fn staging_failed(destination: &Path) -> bool {
    let fault = STAGING_FAILURE.with_borrow_mut(|fault| {
        if fault
            .as_ref()
            .is_some_and(|fault| fault.path == destination)
        {
            return fault.take();
        }
        None
    });
    fault.is_some_and(|fault| (fault.run)())
}
