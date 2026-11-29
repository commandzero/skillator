use std::path::{Path, PathBuf};

thread_local! {
    static STAGING_FAILURE: std::cell::RefCell<Option<Fault>> = const { std::cell::RefCell::new(None) };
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
