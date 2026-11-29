//! Catalog state for the local Library workspace.

use super::*;
use crate::skillsets::{Catalog, CatalogSession};

pub(super) struct LibraryCatalog {
    session: Result<CatalogSession, String>,
    pub(super) staged: Catalog,
}

impl LibraryCatalog {
    pub(super) fn load(paths: &AppPaths) -> Self {
        let session = crate::remote::load_skillset_catalog(paths.home());
        let staged = session
            .as_ref()
            .map(|session| session.catalog.clone())
            .unwrap_or_default();
        Self { session, staged }
    }

    pub(super) fn dirty(&self) -> bool {
        self.session
            .as_ref()
            .is_ok_and(|session| session.catalog != self.staged)
    }

    pub(super) fn editable(&self, model: &Model) -> Result<(), String> {
        let session = self.session.as_ref().map_err(Clone::clone)?;
        if session.read_only || model.host_index != 0 {
            return Err(
                "Follower Skillset definitions are read-only. Edit the catalog on the leader."
                    .to_owned(),
            );
        }
        Ok(())
    }

    pub(super) fn save(&mut self, paths: &AppPaths) -> Result<bool, String> {
        if !self.dirty() {
            return Ok(false);
        }
        let session = self.session.as_ref().map_err(Clone::clone)?;
        let live = crate::remote::load_skillset_catalog(paths.home())?;
        if live.path != session.path || live.read_only {
            return Err("The writable Skillset catalog changed while editing".to_owned());
        }
        let library = LibraryWorkflow::load(paths).map_err(|error| error.to_string())?;
        session.save(
            &self.staged,
            &LibraryWorkflow::snapshot(paths, &library.config),
        )?;
        *self = Self::load(paths);
        Ok(true)
    }

    pub(super) fn refresh_rows(
        &self,
        model: &mut Model,
        hosts: &mut HostUi,
        library: Option<&LibrarySnapshot>,
    ) {
        let mut rows = if model.host_index == 0 {
            model.rows.clone()
        } else {
            hosts.local_rows.clone()
        };
        rows.retain(|row| row.kind != RowKind::Skillset);
        rows.splice(
            0..0,
            crate::tui::skillsets::catalog_rows(&self.staged, library),
        );
        replace_local_rows(model, hosts, rows);
    }
}
