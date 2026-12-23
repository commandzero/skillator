//! Separate Library inventory, catalog, and follower registry saves.

use super::*;

type InventoryDraft = (LibraryConfig, Vec<LibraryAcquisition>);

pub(super) struct LibrarySave<'a> {
    pub(super) paths: &'a AppPaths,
    pub(super) session: &'a mut crate::app::LibrarySession,
    pub(super) working: &'a mut LibraryConfig,
    pub(super) staged: &'a mut Option<InventoryDraft>,
    pub(super) pending_switch: &'a mut Option<(Scope, Option<usize>)>,
    pub(super) error: Option<&'a str>,
    pub(super) hosts: &'a RefCell<HostUi>,
    pub(super) refresh: &'a RefCell<LibraryRefresh>,
    pub(super) catalog: &'a RefCell<LibraryCatalog>,
}

impl LibrarySave<'_> {
    pub(super) fn apply(
        mut self,
        model: &mut Model,
        effect: Effect,
    ) -> Result<Option<InteractionExit>, WorkflowError> {
        let ready = match effect {
            Effect::PrepareSave { fast } => self.prepare(model, fast)?,
            _ => true,
        };
        if !ready {
            return Ok(None);
        }
        let inventory = self.save_inventory(model);
        let catalog = self.catalog.borrow_mut().save(self.paths);
        model.dirty = inventory.is_err() || catalog.is_err();
        let mut hosts = self.hosts.borrow_mut();
        self.catalog.borrow().refresh_rows(
            model,
            &mut hosts,
            self.refresh.borrow().snapshot.as_deref(),
        );
        let registry = save_host_registry(model, &mut hosts);
        let results = [
            ("Library inventory", inventory),
            ("Skillset catalog", catalog),
            ("Host registry", registry),
        ];
        let successful = show_save_result(model, &results);
        Ok(self.continue_after_save(model, &mut hosts, successful))
    }

    fn prepare(&mut self, model: &mut Model, fast: bool) -> Result<bool, WorkflowError> {
        let mut hosts = self.hosts.borrow_mut();
        if model.host_index == 0 {
            hosts.local_rows = model.rows.clone();
        }
        let config = library_config_from_rows(self.working, &hosts.local_rows)?;
        let acquisitions = library_acquisitions_from_rows(&hosts.local_rows);
        let catalog_dirty = self.catalog.borrow().dirty();
        let can_fast_save =
            acquisitions.is_empty() && library_fast_save_is_safe(&self.session.config, &config);
        if fast && can_fast_save {
            *self.staged =
                inventory_dirty(self.session, model, (&config, &acquisitions), catalog_dirty)
                    .then_some((config, acquisitions));
            Ok(true)
        } else {
            review_library_save(
                self.session,
                model,
                (config, acquisitions, catalog_dirty),
                self.staged,
            );
            Ok(false)
        }
    }

    fn save_inventory(&mut self, model: &mut Model) -> Result<bool, String> {
        let Some((config, acquisitions)) = self.staged.take() else {
            return Ok(false);
        };
        if let Err(error) = LibraryWorkflow::save_with_acquisitions(
            self.paths,
            self.session,
            &config,
            &acquisitions,
            true,
        ) {
            *self.staged = Some((config, acquisitions));
            return Err(error.to_string());
        }
        *self.session = LibraryWorkflow::load(self.paths).map_err(|error| error.to_string())?;
        *self.working = self.session.config.clone();
        refresh_local_after_save(
            self.paths,
            self.session,
            model,
            (&mut self.hosts.borrow_mut(), &mut self.refresh.borrow_mut()),
        );
        Ok(true)
    }

    fn continue_after_save(
        &mut self,
        model: &mut Model,
        hosts: &mut HostUi,
        successful: bool,
    ) -> Option<InteractionExit> {
        if !successful {
            *self.pending_switch = None;
            return None;
        }
        if hosts.offer_initial_sync(model) {
            return None;
        }
        match self.pending_switch.take() {
            Some((_, Some(index))) => {
                hosts.select_host(model, index, self.error);
                None
            }
            Some((destination, None)) => Some(InteractionExit::Scope(destination)),
            None => model.exit_after_save.then_some(InteractionExit::Exit(0)),
        }
    }
}

fn save_host_registry(model: &mut Model, hosts: &mut HostUi) -> Result<bool, String> {
    if hosts.registry.is_none() {
        return Ok(false);
    }
    let saved = hosts.save_registry()?;
    model.host_dirty = false;
    Ok(saved)
}

fn show_save_result(model: &mut Model, results: &[(&str, Result<bool, String>)]) -> bool {
    let success = results.iter().all(|(_, result)| result.is_ok());
    let messages = results
        .iter()
        .map(|(subject, result)| match result {
            Ok(true) => format!("{subject}: saved"),
            Ok(false) => format!("{subject}: unchanged"),
            Err(error) => format!("{subject}: failed ({error})"),
        })
        .collect::<Vec<_>>();
    model.overlay = if success {
        Overlay::Notice(messages.join(" · "))
    } else {
        Overlay::Diagnostic {
            title: "Library save failed".to_owned(),
            body: messages.join("\n\n"),
        }
    };
    success
}

fn inventory_dirty(
    session: &crate::app::LibrarySession,
    model: &Model,
    (config, acquisitions): (&LibraryConfig, &[LibraryAcquisition]),
    catalog_dirty: bool,
) -> bool {
    if config != &session.config || !acquisitions.is_empty() {
        return true;
    }
    !catalog_dirty && (model.dirty || session.first_run)
}

pub(super) fn review_library_save(
    session: &crate::app::LibrarySession,
    model: &mut Model,
    (config, acquisitions, catalog_dirty): (LibraryConfig, Vec<LibraryAcquisition>, bool),
    staged: &mut Option<InventoryDraft>,
) {
    let affected = std::env::current_dir()
        .ok()
        .and_then(|directory| TargetWorkflow::load(directory).ok())
        .filter(|target| !target.first_run)
        .map(|target| {
            LibraryWorkflow::affected_references(&session.config, &config, &target.config)
        })
        .unwrap_or_default();
    *staged = inventory_dirty(session, model, (&config, &acquisitions), catalog_dirty)
        .then_some((config, acquisitions));
    model.overlay = if affected.is_empty()
        && staged
            .as_ref()
            .is_none_or(|(_, acquisitions)| acquisitions.is_empty())
    {
        if model.host_index == 0 {
            Overlay::ConfirmSave
        } else {
            Overlay::ConfirmSaveWarning(
                "Save local changes? Follower inventory is read-only. Only local Library and host registry changes can be saved.\ny/Enter save · n/Esc return".to_owned(),
            )
        }
    } else {
        let count = staged
            .as_ref()
            .map_or(0, |(_, acquisitions)| acquisitions.len());
        Overlay::ConfirmSaveWarning(format!(
            "Save library changes? {count} skills to add to the library. The current repository will no longer be able to find {} enabled skills.\ny/Enter proceed · n/Esc return",
            affected.len(),
        ))
    };
}

fn refresh_local_after_save(
    paths: &AppPaths,
    session: &crate::app::LibrarySession,
    model: &mut Model,
    (hosts, refresh): (&mut HostUi, &mut LibraryRefresh),
) {
    let snapshot = Arc::new(LibraryWorkflow::snapshot(paths, &session.config));
    let rows = library_rows(&session.config, &snapshot);
    refresh.invalidate();
    refresh.snapshot = Some(snapshot);
    replace_local_rows(model, hosts, rows);
}

fn library_fast_save_is_safe(original: &LibraryConfig, staged: &LibraryConfig) -> bool {
    original == staged
}
