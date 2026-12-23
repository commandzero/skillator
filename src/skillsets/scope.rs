//! Expand saved Skillset selections into one Enablement per directory and Skill.

use super::Catalog;
use crate::config::RepositoryConfig;
use crate::domain::{Enablement, SkillDirectoryKey, SkillKey, SkillsetId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Membership {
    pub(crate) directory: SkillDirectoryKey,
    pub(crate) id: SkillsetId,
    pub(crate) name: String,
    pub(crate) members: Vec<SkillKey>,
}

pub(crate) struct EffectiveScope {
    pub(crate) config: RepositoryConfig,
    pub(crate) memberships: Vec<Membership>,
    pub(crate) unavailable: Vec<(SkillDirectoryKey, SkillsetId)>,
    contributions: BTreeMap<(SkillDirectoryKey, SkillKey), BTreeSet<SkillsetId>>,
}

impl EffectiveScope {
    pub(crate) fn contributors(
        &self,
        directory: &SkillDirectoryKey,
        skill: &SkillKey,
    ) -> impl Iterator<Item = &SkillsetId> {
        self.contributions
            .get(&(directory.clone(), skill.clone()))
            .into_iter()
            .flatten()
    }
}

pub(crate) fn resolve_scope(
    config: &RepositoryConfig,
    catalog: &Catalog,
    previous: &[Membership],
) -> EffectiveScope {
    let mut result = EffectiveScope {
        config: config.clone(),
        memberships: Vec::new(),
        unavailable: Vec::new(),
        contributions: BTreeMap::new(),
    };
    let mut enablements: BTreeMap<_, _> = config
        .enablements()
        .iter()
        .cloned()
        .map(|entry| ((entry.directory().clone(), entry.skill().clone()), entry))
        .collect();
    for directory in config.skill_directories() {
        for id in directory.skillsets() {
            let membership = if let Some(set) = catalog.get(id) {
                Some(Membership {
                    directory: directory.key().clone(),
                    id: id.clone(),
                    name: set.name.clone(),
                    members: set.members.clone(),
                })
            } else {
                result
                    .unavailable
                    .push((directory.key().clone(), id.clone()));
                previous
                    .iter()
                    .find(|entry| &entry.directory == directory.key() && &entry.id == id)
                    .cloned()
            };
            let Some(membership) = membership else {
                continue;
            };
            for skill in &membership.members {
                let key = (directory.key().clone(), skill.clone());
                enablements.entry(key.clone()).or_insert_with(|| {
                    Enablement::new(
                        key.0.clone(),
                        key.1.clone(),
                        directory.mode_for_skillset_member(skill),
                    )
                });
                result
                    .contributions
                    .entry(key)
                    .or_default()
                    .insert(id.clone());
            }
            result.memberships.push(membership);
        }
    }
    result.config = RepositoryConfig::new(
        config.skill_directories().to_vec(),
        enablements.into_values().collect(),
    )
    .expect("effective Enablements preserve valid directory and skill identities");
    result
}
