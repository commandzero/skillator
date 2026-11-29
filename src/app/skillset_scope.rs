//! Shared Skillset resolution for scope observation and reconciliation.

use super::*;
use crate::config::SKILLSET_STATE_PATH;
use crate::domain::{Enablement, SkillsetId};
use crate::materialization::EntryFingerprint;
use crate::reconcile::{
    DeferredSkills, ReconcileOptions, SkillsetRemoval, execute_locked,
    prepare_transition_with_options,
};
use crate::skillsets::{
    Catalog, CatalogSession, EffectiveScope, ManagedEntry, ScopeState, StateSession, resolve_scope,
};
use std::collections::BTreeSet;

pub(crate) fn inspect_effective_scope(
    paths: &AppPaths,
    target: &Target,
    config: &RepositoryConfig,
) -> EffectiveScope {
    let catalog = if config.has_skillsets() {
        crate::remote::load_skillset_catalog(paths.home())
            .map(|session| session.catalog)
            .unwrap_or_default()
    } else {
        Catalog::default()
    };
    let previous = StateSession::load(target)
        .map(|session| session.state.memberships)
        .unwrap_or_default();
    resolve_scope(config, &catalog, &previous)
}

pub(super) struct SkillsetScopePlan {
    catalog: Result<Option<CatalogSession>, String>,
    state: Result<StateSession, String>,
    effective: EffectiveScope,
    prior_direct: BTreeSet<(SkillDirectoryKey, SkillKey)>,
    diagnostics: Vec<ReportDiagnostic>,
    deferred: DeferredSkills,
    before: RepositoryConfig,
}

impl SkillsetScopePlan {
    pub(super) fn prepare(
        paths: &AppPaths,
        target: &Target,
        (original, desired): (&RepositoryConfig, &RepositoryConfig),
        library: &LibrarySnapshot,
    ) -> Option<Self> {
        let uses_skillsets = original.has_skillsets() || desired.has_skillsets();
        if !uses_skillsets && !target.root().join(SKILLSET_STATE_PATH).exists() {
            return None;
        }
        let state = StateSession::load(target);
        let catalog = if uses_skillsets {
            crate::remote::load_skillset_catalog(paths.home()).map(Some)
        } else {
            Ok(None)
        };
        let empty = Catalog::default();
        let definitions = catalog
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .map_or(&empty, |session| &session.catalog);
        let previous = state
            .as_ref()
            .ok()
            .map(|session| session.state.memberships.as_slice())
            .unwrap_or_default();
        let effective = resolve_scope(desired, definitions, previous);
        let mut diagnostics = scope_diagnostics(&state, &catalog, &effective);
        let deferred = deferred_members(
            desired,
            &effective,
            (definitions, library),
            &mut diagnostics,
        );
        let before = direct_entries_without_records(original, previous_state(&state), library);
        let prior_direct = original
            .enablements()
            .iter()
            .map(|entry| (entry.directory().clone(), entry.skill().clone()))
            .collect();
        Some(Self {
            catalog,
            state,
            effective,
            prior_direct,
            diagnostics,
            deferred,
            before,
        })
    }

    pub(super) fn config(&self) -> &RepositoryConfig {
        &self.effective.config
    }

    pub(super) fn reconciliation(
        &self,
        target: &Target,
        (library, repository_skills): (&LibrarySnapshot, &RepositorySkillExceptions),
        locks: TargetLocks,
    ) -> Result<PreparedPlan, TargetBusy> {
        let options = ReconcileOptions {
            library,
            repository_skills,
            deferred: &self.deferred,
        };
        let mut prepared =
            prepare_transition_with_options(target, (&self.before, self.config()), options, locks)?;
        self.extend_plan(target, &mut prepared, library);
        Ok(prepared)
    }

    fn extend_plan(&self, target: &Target, prepared: &mut PreparedPlan, library: &LibrarySnapshot) {
        if self.effective.config.has_skillsets() {
            prepared.add_skillset_control(target, &self.effective.config);
        }
        let Ok(state) = &self.state else { return };
        let observed = crate::target::observe(target, &self.effective.config, library);
        let removals = state
            .state
            .entries
            .iter()
            .filter(|entry| !self.entry_still_enabled(target, &observed, entry))
            .map(|entry| plan_removal(target, entry, &self.before, library))
            .collect();
        prepared.add_skillset_removals(target, removals);
    }

    fn entry_still_enabled(
        &self,
        target: &Target,
        observed: &crate::target::ObservedState,
        entry: &ManagedEntry,
    ) -> bool {
        let path = entry.path(target);
        self.has_unavailable_contribution(entry)
            || observed.enablements().any(|item| {
                item.path() == Some(&path)
                    || item.unresolved()
                        && item.enablement().directory() == &entry.directory
                        && item.enablement().skill() == &entry.skill
            })
    }

    fn has_unavailable_contribution(&self, entry: &ManagedEntry) -> bool {
        self.effective.unavailable.iter().any(|(directory, id)| {
            directory == &entry.directory
                && self
                    .effective
                    .contributors(directory, &entry.skill)
                    .any(|contributor| contributor == id)
        })
    }

    pub(super) fn revalidate(&self) -> Result<(), WorkflowError> {
        if let Ok(Some(catalog)) = &self.catalog
            && !catalog.unchanged().map_err(invalid_skillset)?
        {
            return Err(invalid_skillset(
                "Skillset catalog changed since preview. Review a new plan.",
            ));
        }
        if let Ok(state) = &self.state
            && !state.unchanged().map_err(invalid_skillset)?
        {
            return Err(invalid_skillset(
                "Skillset reconciliation state changed since preview. Review a new plan.",
            ));
        }
        Ok(())
    }

    pub(super) fn run(
        &self,
        (prepared, authorization): (&mut PreparedPlan, Authorization),
        (target, library): (&Target, &LibrarySnapshot),
        diagnostics: &mut Vec<ReportDiagnostic>,
    ) -> Result<ApplyResult, WorkflowError> {
        self.revalidate()?;
        let result = execute_locked(
            prepared,
            authorization,
            (target, &self.effective.config, library),
        );
        self.persist(target, &result, diagnostics);
        Ok(result)
    }

    pub(super) fn persist(
        &self,
        target: &Target,
        result: &ApplyResult,
        diagnostics: &mut Vec<ReportDiagnostic>,
    ) {
        let Ok(state) = &self.state else { return };
        let next = ScopeState {
            memberships: self.effective.memberships.clone(),
            entries: self.verified_entries(target, result, &state.state.entries),
        };
        if self.has_pending_recovery(result, &next.entries) {
            diagnostics.push(problem("skillset_pending_removal", "Skillset entries may remain after recovery. Run sync again to verify and remove eligible entries.".to_owned()));
        }
        if let Err(error) = state.save(target, &next) {
            diagnostics.push(problem("skillset_state_not_saved", error));
        }
    }

    fn has_pending_recovery(&self, result: &ApplyResult, entries: &[ManagedEntry]) -> bool {
        if !result
            .outcomes()
            .iter()
            .any(|outcome| outcome.action == Action::Recover)
        {
            return false;
        }
        entries.iter().any(|entry| {
            !self
                .config()
                .enablements()
                .iter()
                .any(|skill| skill.directory() == &entry.directory && skill.skill() == &entry.skill)
        })
    }

    fn verified_entries(
        &self,
        target: &Target,
        result: &ApplyResult,
        previous: &[ManagedEntry],
    ) -> Vec<ManagedEntry> {
        let removed = applied_paths(result, |action| action == Action::RemoveUnmanaged);
        let applied = applied_paths(result, |action| {
            matches!(action, Action::Link | Action::Copy | Action::Replace)
        });
        // Retain the ownership record while an interrupted removal has no confirmed outcome.
        let mut entries: BTreeMap<_, _> = previous
            .iter()
            .filter_map(|entry| {
                let path = entry.path(target);
                (!removed.contains(path.as_path())).then(|| (path, entry.clone()))
            })
            .collect();
        for observation in result.final_observed().enablements() {
            let Some(path) = observation.path() else {
                continue;
            };
            let key = (
                observation.enablement().directory().clone(),
                observation.enablement().skill().clone(),
            );
            let existing = entries.contains_key(path);
            if self.can_record(observation, &key, (existing, applied.contains(path)))
                && let Some(entry) = ManagedEntry::capture(target, observation)
            {
                entries.insert(path.to_owned(), entry);
            }
        }
        entries.into_values().collect()
    }

    fn can_record(
        &self,
        observation: &crate::target::EnablementObservation,
        key: &(SkillDirectoryKey, SkillKey),
        (existing, applied): (bool, bool),
    ) -> bool {
        if observation.comparison() != crate::target::Comparison::InSync {
            return false;
        }
        if observation.tracked() {
            return false;
        }
        let contributed = self.effective.contributors(&key.0, &key.1).next().is_some();
        match (contributed, existing, applied) {
            (_, true, true) | (true, false, true) => true,
            (true, false, false) => self.prior_direct.contains(key),
            _ => false,
        }
    }

    pub(super) fn complete_report(&self, report: &mut CommandReport) {
        report.diagnostics.extend(self.diagnostics.iter().cloned());
        if report.diagnostics.iter().any(|diagnostic| {
            matches!(
                diagnostic.code.as_str(),
                "unavailable_skillset"
                    | "unavailable_skillset_member"
                    | "skillset_catalog_unavailable"
                    | "skillset_state_unavailable"
                    | "skillset_state_not_saved"
                    | "skillset_pending_removal"
            )
        }) || report.changes.iter().any(|change| {
            matches!(
                change.outcome,
                ReportOutcome::Blocked
                    | ReportOutcome::NotAuthorized
                    | ReportOutcome::Failed
                    | ReportOutcome::RecoveryRequired
                    | ReportOutcome::RolledBack
            )
        }) {
            report.status = ReportStatus::NotConverged;
            report.exit_status = 1;
        }
    }
}

fn applied_paths(result: &ApplyResult, selects: impl Fn(Action) -> bool) -> BTreeSet<&Path> {
    result
        .outcomes()
        .iter()
        .filter(|outcome| outcome.outcome == Outcome::Applied && selects(outcome.action))
        .map(|outcome| outcome.path.as_path())
        .collect()
}

fn deferred_members(
    desired: &RepositoryConfig,
    effective: &EffectiveScope,
    (catalog, library): (&Catalog, &LibrarySnapshot),
    diagnostics: &mut Vec<ReportDiagnostic>,
) -> DeferredSkills {
    effective
        .config
        .enablements()
        .iter()
        .filter_map(|entry| {
            let mut contributors = effective
                .contributors(entry.directory(), entry.skill())
                .peekable();
            contributors.peek()?;
            let unavailable = library.resolve(entry.skill()).is_none();
            if unavailable {
                diagnostics.push(unavailable_member(entry));
            }
            let direct = desired
                .enablements()
                .iter()
                .any(|selected| same_skill(selected, entry));
            let defined = contributors.any(|id| catalog.get(id).is_some());
            (unavailable || !(direct || defined))
                .then(|| (entry.directory().clone(), entry.skill().clone()))
        })
        .collect()
}

fn same_skill(left: &Enablement, right: &Enablement) -> bool {
    left.directory() == right.directory() && left.skill() == right.skill()
}

fn unavailable_member(entry: &Enablement) -> ReportDiagnostic {
    problem(
        "unavailable_skillset_member",
        format!(
            "Skillset member {}:{} is unavailable in Skill Directory `{}`",
            entry.skill().source(),
            entry.skill().path(),
            entry.directory()
        ),
    )
}

fn previous_state(state: &Result<StateSession, String>) -> &[ManagedEntry] {
    state
        .as_ref()
        .map(|session| session.state.entries.as_slice())
        .unwrap_or_default()
}

fn direct_entries_without_records(
    original: &RepositoryConfig,
    previous: &[ManagedEntry],
    library: &LibrarySnapshot,
) -> RepositoryConfig {
    let entries = original
        .enablements()
        .iter()
        .filter(|entry| {
            !previous.iter().any(|record| {
                &record.directory == entry.directory()
                    && &record.skill == entry.skill()
                    && record.has_expected_path(original, library)
            })
        })
        .cloned()
        .collect();
    config_with_entries(original, entries)
}

fn plan_removal(
    target: &Target,
    entry: &ManagedEntry,
    original: &RepositoryConfig,
    library: &LibrarySnapshot,
) -> SkillsetRemoval {
    let path = entry.path(target);
    let (observed, owner) = if entry.has_expected_path(original, library) {
        let observed = inspect_managed_path(&path);
        let owner = entry.ownership(&path, &observed);
        (observed, owner)
    } else if entry.path_is_missing(target) {
        (EntryFingerprint::Missing, None)
    } else {
        (EntryFingerprint::Uninspectable, None)
    };
    SkillsetRemoval {
        path,
        observed,
        owner,
    }
}

fn config_with_entries(config: &RepositoryConfig, entries: Vec<Enablement>) -> RepositoryConfig {
    RepositoryConfig::new(config.skill_directories().to_vec(), entries)
        .expect("scope Skill Directories are already validated")
}

fn inspect_managed_path(path: &Path) -> EntryFingerprint {
    let Some(parent) = path.parent() else {
        return EntryFingerprint::Uninspectable;
    };
    match crate::fs_safety::PhysicalDirectory::open(parent) {
        Ok(_) => crate::materialization::fingerprint(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => EntryFingerprint::Missing,
        Err(_) => EntryFingerprint::Uninspectable,
    }
}

fn scope_diagnostics(
    state: &Result<StateSession, String>,
    catalog: &Result<Option<CatalogSession>, String>,
    scope: &EffectiveScope,
) -> Vec<ReportDiagnostic> {
    let mut diagnostics = Vec::new();
    if let Err(error) = state {
        diagnostics.push(problem("skillset_state_unavailable", error.clone()));
    }
    if let Err(error) = catalog {
        diagnostics.push(problem("skillset_catalog_unavailable", error.clone()));
    }
    for (directory, id) in &scope.unavailable {
        diagnostics.push(problem(
            "unavailable_skillset",
            format!("Skillset id:{id} is unavailable in Skill Directory `{directory}`"),
        ));
    }
    diagnostics
}

fn problem(code: &str, message: String) -> ReportDiagnostic {
    ReportDiagnostic {
        code: code.to_owned(),
        severity: "error".to_owned(),
        message,
        data: None,
    }
}

pub(super) fn invalid_skillset(error: impl ToString) -> WorkflowError {
    WorkflowError::InvalidInput {
        message: error.to_string(),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ScopeSkillsetEdit<'a> {
    pub(crate) selector: &'a str,
    pub(crate) directory: Option<&'a str>,
    pub(crate) enable: bool,
}

pub(super) fn set_skillset_selection(
    paths: &AppPaths,
    config: &RepositoryConfig,
    ScopeSkillsetEdit {
        selector,
        directory: wanted_directory,
        enable,
    }: ScopeSkillsetEdit<'_>,
) -> Result<(RepositoryConfig, SkillsetId), WorkflowError> {
    let key = select_directory(config, wanted_directory)?;
    let id = if !enable && let Some(id) = selector.strip_prefix("id:") {
        SkillsetId::try_from(id.to_owned()).map_err(invalid_skillset)?
    } else {
        crate::remote::load_skillset_catalog(paths.home())
            .map_err(invalid_skillset)?
            .catalog
            .find(selector)
            .map(|set| set.id.clone())
            .ok_or_else(|| invalid_skillset(format!("Unknown Skillset `{selector}`")))?
    };
    let mut directories = config.skill_directories().to_vec();
    let directory = directories
        .iter_mut()
        .find(|directory| directory.key() == &key)
        .expect("selected directory exists");
    directory.set_skillset(id.clone(), enable);
    let staged = config
        .with_skill_directories(directories)
        .map_err(|issues| invalid_skillset(format_issues("invalid Skillset selection", &issues)))?;
    Ok((staged, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_user_save_refuses_a_catalog_changed_before_commit() {
        let home = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(home.path().to_owned());
        let (library, _) = load_library_snapshot(&paths).unwrap();
        let catalog = CatalogSession::local(paths.home()).unwrap();
        let mut staged = catalog.catalog.clone();
        let id = staged
            .edit(None, "development".to_owned(), Vec::new())
            .unwrap();
        catalog.save(&staged, &library).unwrap();
        let session = UserScopeWorkflow::load(&paths).unwrap();
        let mut directories = session.config.skill_directories().to_vec();
        directories[0].set_skillset(id.clone(), true);
        let desired = session.config.with_skill_directories(directories).unwrap();
        let prepared = UserScopeWorkflow::prepare_save(&paths, &session, desired).unwrap();
        let open_catalog = CatalogSession::local(paths.home()).unwrap();
        staged
            .edit(Some(&id), "engineering".to_owned(), Vec::new())
            .unwrap();
        open_catalog.save(&staged, &library).unwrap();
        let result = UserScopeWorkflow::commit_save(&paths, prepared, Authorization::SafeOnly);
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("catalog changed since preview")
        );
        assert!(!paths.user_config().exists());
    }
}
