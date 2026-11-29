//! Scriptable Skillset catalog editing and inspection.

use super::*;
use crate::domain::SkillsetId;
use crate::skillsets::{CatalogSession, StateSession};
use skillset_scope::invalid_skillset;
use std::collections::BTreeSet;

pub(crate) enum CatalogEdit {
    Create {
        name: String,
        members: Vec<String>,
    },
    Update {
        selector: String,
        name: Option<String>,
        add: Vec<String>,
        remove: Vec<String>,
    },
    Delete {
        selector: String,
    },
}

#[derive(Serialize)]
pub(crate) struct SkillsetList {
    format_version: u8,
    pub(crate) read_only: bool,
    pub(crate) skillsets: Vec<SkillsetListEntry>,
}

#[derive(Serialize)]
pub(crate) struct SkillsetListEntry {
    pub(crate) id: SkillsetId,
    pub(crate) name: Option<String>,
    pub(crate) available: bool,
    pub(crate) enabled_in: Vec<String>,
    pub(crate) members: Vec<SkillsetListMember>,
}

#[derive(Serialize)]
pub(crate) struct SkillsetListMember {
    pub(crate) skill: SkillKey,
    pub(crate) available: bool,
}

pub(crate) struct SkillsetWorkflow;

impl SkillsetWorkflow {
    pub(crate) fn inspect(
        paths: &AppPaths,
        scope: Option<(&Target, &RepositoryConfig)>,
        selector: Option<&str>,
    ) -> Result<SkillsetList, WorkflowError> {
        let catalog = crate::remote::load_skillset_catalog(paths.home());
        if scope.is_none() {
            catalog.as_ref().map_err(invalid_skillset)?;
        }
        let (library, _) = load_library_snapshot(paths)?;
        let mut entries = catalog_entries(catalog.as_ref().ok(), &library);
        if let Some((target, config)) = scope {
            append_selections(&mut entries, (target, config), &library);
        }
        let skillsets = if let Some(selector) = selector {
            let id = select(catalog.as_ref().map_err(invalid_skillset)?, selector)?.clone();
            vec![entries.remove(&id).expect("catalog entries were indexed")]
        } else {
            entries.into_values().collect()
        };
        Ok(SkillsetList {
            format_version: 1,
            read_only: catalog.as_ref().map_or(true, |session| session.read_only),
            skillsets,
        })
    }

    pub(crate) fn edit(
        paths: &AppPaths,
        edit: CatalogEdit,
        mode: SyncMode,
    ) -> Result<CommandReport, WorkflowError> {
        let session =
            crate::remote::load_skillset_catalog(paths.home()).map_err(invalid_skillset)?;
        let (staged, label, id) = stage_edit(&session, edit)?;
        let (library, _) = load_library_snapshot(paths)?;
        session
            .validate_edit(&staged, &library)
            .map_err(invalid_skillset)?;
        let changed = staged != session.catalog;
        if matches!(mode, SyncMode::Apply { .. }) && changed {
            session.save(&staged, &library).map_err(invalid_skillset)?;
        }
        let change = changed.then(|| ReportChange {
            path: session.path.display().to_string(),
            action: "write_skillset_catalog".to_owned(),
            safety: "safe".to_owned(),
            outcome: if mode == SyncMode::Check {
                ReportOutcome::WouldApply
            } else {
                ReportOutcome::Applied
            },
        });
        let mut report =
            simple_report(session.path, mode, change.into_iter().collect(), Vec::new());
        describe_catalog_edit(&mut report, &session.catalog, (mode, changed), (label, &id));
        Ok(report)
    }
}

fn describe_catalog_edit(
    report: &mut CommandReport,
    catalog: &crate::skillsets::Catalog,
    (mode, changed): (SyncMode, bool),
    (label, id): (String, &SkillsetId),
) {
    if previewing_new_definition(catalog, mode, changed, id) {
        report.diagnostics.push(ReportDiagnostic {
            code: "planned_skillset".to_owned(),
            severity: "info".to_owned(),
            message: format!("Will create Skillset `{label}`"),
            data: Some(BTreeMap::from([("selector".to_owned(), label)])),
        });
    } else {
        describe_selection(report, &label, id);
    }
}

fn previewing_new_definition(
    catalog: &crate::skillsets::Catalog,
    mode: SyncMode,
    changed: bool,
    id: &SkillsetId,
) -> bool {
    if !changed || mode != SyncMode::Check {
        return false;
    }
    catalog.get(id).is_none()
}

fn stage_edit(
    session: &CatalogSession,
    edit: CatalogEdit,
) -> Result<(crate::skillsets::Catalog, String, SkillsetId), WorkflowError> {
    let mut staged = session.catalog.clone();
    let (label, id) = match edit {
        CatalogEdit::Create { name, members } => {
            let keys = parse_keys(members)?;
            let id = if let Some(existing) = session
                .catalog
                .find(&name)
                .filter(|set| set.members == keys)
            {
                existing.id.clone()
            } else {
                staged
                    .edit(None, name.clone(), keys)
                    .map_err(invalid_skillset)?
            };
            (name, id)
        }
        CatalogEdit::Update {
            selector,
            name,
            add,
            remove,
        } => {
            let id = select(session, &selector)?.clone();
            let original = session
                .catalog
                .get(&id)
                .expect("selected definition exists");
            let name = name.unwrap_or_else(|| original.name.clone());
            let add = parse_keys(add)?;
            let remove = parse_keys(remove)?;
            if add.iter().any(|key| remove.binary_search(key).is_ok()) {
                return Err(invalid_skillset(
                    "A Skill cannot be added and removed in one edit",
                ));
            }
            let mut members: BTreeSet<_> = original.members.iter().cloned().collect();
            members.retain(|key| remove.binary_search(key).is_err());
            members.extend(add);
            staged
                .edit(Some(&id), name.clone(), members.into_iter().collect())
                .map_err(invalid_skillset)?;
            (name, id)
        }
        CatalogEdit::Delete { selector } => {
            let id = match selector.strip_prefix("id:") {
                Some(id) => SkillsetId::try_from(id.to_owned()).map_err(invalid_skillset)?,
                None => select(session, &selector)?.clone(),
            };
            staged.delete(&id);
            (selector, id)
        }
    };
    Ok((staged, label, id))
}

fn catalog_entries(
    catalog: Option<&CatalogSession>,
    library: &LibrarySnapshot,
) -> BTreeMap<SkillsetId, SkillsetListEntry> {
    let Some(session) = catalog else {
        return BTreeMap::new();
    };
    session
        .catalog
        .sets()
        .map(|set| {
            (
                set.id.clone(),
                SkillsetListEntry {
                    id: set.id.clone(),
                    name: Some(set.name.clone()),
                    available: true,
                    enabled_in: Vec::new(),
                    members: report_members(&set.members, library),
                },
            )
        })
        .collect()
}

fn append_selections(
    entries: &mut BTreeMap<SkillsetId, SkillsetListEntry>,
    (target, config): (&Target, &RepositoryConfig),
    library: &LibrarySnapshot,
) {
    let state = StateSession::load(target).ok();
    let selections = config.skill_directories().iter().flat_map(|directory| {
        directory
            .skillsets()
            .iter()
            .map(move |id| (directory.key(), id))
    });
    for (directory, id) in selections {
        let entry = entries.entry(id.clone()).or_insert_with(|| {
            let prior = state.as_ref().and_then(|state| {
                state
                    .state
                    .memberships
                    .iter()
                    .find(|set| &set.directory == directory && &set.id == id)
            });
            SkillsetListEntry {
                id: id.clone(),
                name: prior.map(|set| set.name.clone()),
                available: false,
                enabled_in: Vec::new(),
                members: prior
                    .map(|set| report_members(&set.members, library))
                    .unwrap_or_default(),
            }
        });
        entry.enabled_in.push(directory.to_string());
    }
}

fn select<'a>(
    session: &'a CatalogSession,
    selector: &str,
) -> Result<&'a SkillsetId, WorkflowError> {
    session
        .catalog
        .find(selector)
        .map(|set| &set.id)
        .ok_or_else(|| invalid_skillset(format!("Unknown Skillset `{selector}`")))
}

fn parse_keys(selectors: Vec<String>) -> Result<Vec<SkillKey>, WorkflowError> {
    let mut keys = selectors
        .iter()
        .map(|selector| SkillSelector::parse(selector).map(|selector| selector.key))
        .collect::<Result<Vec<_>, _>>()?;
    keys.sort();
    if keys.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(invalid_skillset("Duplicate Skillset member selector"));
    }
    Ok(keys)
}

fn report_members(members: &[SkillKey], library: &LibrarySnapshot) -> Vec<SkillsetListMember> {
    members
        .iter()
        .map(|key| SkillsetListMember {
            skill: key.clone(),
            available: library.resolve(key).is_some(),
        })
        .collect()
}

pub(super) fn describe_selection(report: &mut CommandReport, label: &str, id: &SkillsetId) {
    report.diagnostics.push(ReportDiagnostic {
        code: "selected_skillset".to_owned(),
        severity: "info".to_owned(),
        message: format!("Skillset `{label}` (id:{id})"),
        data: Some(BTreeMap::from([
            ("id".to_owned(), id.to_string()),
            ("selector".to_owned(), label.to_owned()),
        ])),
    });
}
