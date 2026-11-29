//! User-owned directory loading and tab construction.
use super::invalid;
use super::model::{Row, TargetTabScope};
use super::target::{self, TargetTab};
use crate::app::{AppPaths, UserScopeSession, UserScopeWorkflow, WorkflowError};
use crate::config::{Fingerprint, LibraryConfig, RepositoryConfig, SkillDirectoryConfig};
use crate::domain::SkillKey;
use crate::library::LibrarySnapshot;
use crate::target::{Target, observe};
use std::collections::BTreeSet;

pub(super) fn load_user_for_tui(
    paths: &AppPaths,
) -> Result<(UserScopeSession, Option<String>), WorkflowError> {
    match UserScopeWorkflow::load(paths) {
        Ok(session) => Ok((session, None)),
        Err(error @ WorkflowError::InvalidInput { .. }) => Ok((
            UserScopeSession {
                target: Target::user(paths.home()).map_err(invalid)?,
                config: RepositoryConfig::empty(),
                fingerprint: Fingerprint::Absent,
                first_run: false,
            },
            Some(error.to_string()),
        )),
        Err(error) => Err(error),
    }
}

pub(super) fn user_enabled_skills(session: &UserScopeSession) -> BTreeSet<SkillKey> {
    let mut skills = session
        .config
        .enablements()
        .iter()
        .map(|enablement| enablement.skill().clone())
        .collect::<BTreeSet<_>>();
    if session.config.has_skillsets()
        && let Ok(state) = crate::skillsets::StateSession::load(&session.target)
    {
        skills.extend(applied_group_members(session, &state.state));
    }
    skills
}

fn applied_group_members<'a>(
    session: &'a UserScopeSession,
    state: &'a crate::skillsets::ScopeState,
) -> impl Iterator<Item = SkillKey> + 'a {
    state
        .entries
        .iter()
        .filter(|entry| {
            state.memberships.iter().any(|set| {
                set.directory == entry.directory
                    && set.members.contains(&entry.skill)
                    && session.config.skill_directories().iter().any(|directory| {
                        directory.key() == &set.directory && directory.skillsets().contains(&set.id)
                    })
            }) && entry.path(&session.target).join("SKILL.md").is_file()
        })
        .map(|entry| entry.skill.clone())
}

pub(super) fn tabs(
    session: &UserScopeSession,
    effective: &RepositoryConfig,
    library: &LibrarySnapshot,
    library_config: &LibraryConfig,
) -> Vec<TargetTab> {
    let observed = observe(&session.target, effective, library);
    session
        .config
        .skill_directories()
        .iter()
        .cloned()
        .zip(target::target_rows(
            &session.config,
            library,
            library_config,
            &observed,
            &BTreeSet::new(),
            None,
        ))
        .map(|(directory, rows)| TargetTab {
            scope: TargetTabScope::User,
            directory,
            rows,
        })
        .collect()
}

pub(super) fn rows_for_new_directory(
    directory: &SkillDirectoryConfig,
    session: &UserScopeSession,
    library: &LibrarySnapshot,
    library_config: &LibraryConfig,
) -> Vec<Row> {
    let observed = observe(&session.target, &session.config, library);
    target::rows_for_directory(
        directory,
        &session.config,
        library,
        library_config,
        &observed,
        &BTreeSet::new(),
        None,
    )
}
