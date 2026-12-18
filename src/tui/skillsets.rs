//! Skillset row presentation and per-directory selection effects.

use super::model::{CheckState, Row, RowKind};
use crate::config::SkillDirectoryConfig;
use crate::domain::{MaterializationKind, SkillKey, SkillPath, SourceKey};
use crate::library::LibrarySnapshot;
use crate::skillsets::{Catalog, EffectiveScope, Skillset};
use std::collections::BTreeMap;

mod editor;
pub use editor::Editor;

pub(super) fn catalog_rows(catalog: &Catalog, library: Option<&LibrarySnapshot>) -> Vec<Row> {
    catalog
        .sets()
        .map(|set| definition_row(set, library, None))
        .collect()
}

pub(super) fn definition_row(
    set: &Skillset,
    library: Option<&LibrarySnapshot>,
    check: Option<CheckState>,
) -> Row {
    let mut row = Row::new(RowKind::Skillset, set.name.clone());
    row.inventory_id = Some(format!("skillset:{}", set.id));
    row.skillset_id = Some(set.id.clone());
    row.skillset_members = set.members.clone();
    row.check = check;
    row.initial_check = check;
    row.description = format!("{} members", set.members.len());
    row.frontmatter = set
        .members
        .iter()
        .map(|key| {
            let status = if library.is_some_and(|library| library.resolve(key).is_none()) {
                " (unavailable)"
            } else {
                ""
            };
            format!("{}:{}{status}", key.source(), key.path())
        })
        .collect::<Vec<_>>()
        .join("\n");
    row
}

pub(super) fn add_scope_rows(
    rows: &mut Vec<Row>,
    directory: &SkillDirectoryConfig,
    effective: &EffectiveScope,
    (catalog, library): (&Catalog, &LibrarySnapshot),
) {
    let mut sets = catalog
        .sets()
        .map(|set| {
            let check = if directory.skillsets().contains(&set.id) {
                CheckState::Checked
            } else {
                CheckState::Unchecked
            };
            definition_row(set, Some(library), Some(check))
        })
        .collect::<Vec<_>>();
    for id in directory
        .skillsets()
        .iter()
        .filter(|id| catalog.get(id).is_none())
    {
        let previous = effective
            .memberships
            .iter()
            .find(|item| &item.directory == directory.key() && &item.id == id);
        let set = Skillset {
            id: id.clone(),
            name: previous.map_or_else(|| format!("id:{id}"), |prior| prior.name.clone()),
            members: previous
                .map(|prior| prior.members.clone())
                .unwrap_or_default(),
        };
        let mut row = definition_row(&set, Some(library), Some(CheckState::Checked));
        row.available = false;
        row.description = "Definition unavailable".to_owned();
        sets.push(row);
    }
    if sets.is_empty() {
        return;
    }
    sets.sort_by(|left, right| left.name.cmp(&right.name));
    let index = rows
        .iter()
        .position(|row| row.kind != RowKind::Diagnostic)
        .unwrap_or(rows.len());
    rows.splice(index..index, sets);
    for row in rows.iter_mut() {
        if let Some(key) = row_skill(row) {
            row.member_mode = Some(directory.mode_for_skillset_member(&key));
        }
    }
    refresh_contributions(rows, true);
}

pub(super) fn refresh_contributions(rows: &mut [Row], initial: bool) {
    let mut by_skill = BTreeMap::<SkillKey, Vec<String>>::new();
    for set in rows
        .iter()
        .filter(|row| row.kind == RowKind::Skillset && row.check == Some(CheckState::Checked))
    {
        for member in &set.skillset_members {
            by_skill
                .entry(member.clone())
                .or_default()
                .push(set.name.clone());
        }
    }
    for row in rows {
        let Some(key) = row_skill(row) else { continue };
        let contributors = by_skill.get(&key).cloned().unwrap_or_default();
        update_membership(row, contributors);
        if initial {
            row.initial_via_skillset = !row.via_skillsets.is_empty();
            row.initial_check = row.check;
            row.initial_mode = row.mode;
        } else {
            super::reducer::refresh_staged_state(row);
        }
    }
}

fn update_membership(row: &mut Row, contributors: Vec<String>) {
    let was_enabled = !row.via_skillsets.is_empty();
    row.via_skillsets = contributors;
    if row.via_skillsets.is_empty() {
        if was_enabled {
            clear_member_mode(row);
        }
        return;
    }
    if row.check == Some(CheckState::User) {
        row.check = Some(CheckState::Unchecked);
    }
    row.mode = row
        .mode
        .or(row.member_mode)
        .or(Some(MaterializationKind::Linked));
}

fn clear_member_mode(row: &mut Row) {
    if row.check == Some(CheckState::Checked) {
        return;
    }
    row.mode = None;
    row.check = row.inherited_user.then_some(CheckState::User).or(row.check);
}

pub(super) fn store_directory_choices(directory: &mut SkillDirectoryConfig, rows: &[Row]) {
    for row in rows {
        store_row_choice(directory, row);
    }
}

fn store_row_choice(directory: &mut SkillDirectoryConfig, row: &Row) {
    let checked = row.check == Some(CheckState::Checked);
    if let Some(id) = &row.skillset_id {
        directory.set_skillset(id.clone(), checked);
    } else if let Some(key) = row_skill(row) {
        if checked {
            directory.set_skillset_member_mode(key, None);
        } else if !row.via_skillsets.is_empty() {
            directory.set_skillset_member_mode(key, row.mode);
        }
    }
}

pub(super) fn row_skill(row: &Row) -> Option<SkillKey> {
    if row.kind != RowKind::Skill || row.repository_candidate {
        return None;
    }
    let source = SourceKey::parse(row.group.as_deref()?).ok()?;
    let path = SkillPath::parse(row.skill_path.as_deref()?).ok()?;
    Some(SkillKey::new(source, path))
}

pub(super) fn toggle_set(model: &mut super::model::Model, row: &Row) {
    if model.workspace != super::model::Workspace::Target {
        return;
    }
    if !row.available && row.initial_check != Some(CheckState::Checked) {
        return;
    }
    let selected = &mut model.rows[model.selected];
    let check = if row.check == Some(CheckState::Checked) {
        CheckState::Unchecked
    } else {
        CheckState::Checked
    };
    selected.check = Some(check);
    selected.action = match (selected.initial_check, check) {
        (Some(old), new) if old == new => "",
        (_, CheckState::Checked) => "Enable",
        _ => "Disable",
    }
    .to_owned();
    refresh_contributions(&mut model.rows, false);
    model.dirty = true;
}
