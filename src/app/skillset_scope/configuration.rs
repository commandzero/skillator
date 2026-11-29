//! Configuration inputs captured when preparing a Skillset reconciliation.

use crate::config::{Fingerprint, SaveError};
use crate::reconcile::ConfigurationEdit;
use std::path::Path;

pub(in crate::app) struct ScopeConfiguration<'a> {
    pub(in crate::app) publication: Option<ConfigurationEdit<'a>>,
    pub(in crate::app) source: Option<(&'a Path, &'a Fingerprint)>,
}

impl ScopeConfiguration<'_> {
    pub(super) fn verify_source(&self) -> Result<(), SaveError> {
        self.source.map_or(Ok(()), |(path, expected)| {
            verify_configuration_bytes(path, expected)
        })
    }

    pub(super) fn verify_published(&self) -> Result<(), SaveError> {
        self.publication.as_ref().map_or(Ok(()), |edit| {
            verify_configuration_bytes(edit.path, &Fingerprint::for_bytes(edit.bytes))
        })
    }
}

fn verify_configuration_bytes(path: &Path, expected: &Fingerprint) -> Result<(), SaveError> {
    let bytes = crate::skillsets::read_plain_file(path)?;
    let current = bytes.map_or(Fingerprint::Absent, |bytes| Fingerprint::for_bytes(&bytes));
    if current != *expected {
        return Err(SaveError::ChangedPlan(format!(
            "Scope configuration changed since preview at {}. Review a new plan.",
            path.display()
        )));
    }
    Ok(())
}
