//! Skillset state control and verified materialization removal planning.

use super::*;

impl PreparedPlan {
    pub(crate) fn add_skillset_control(&mut self, target: &Target, desired: &RepositoryConfig) {
        let Some(repository) = target.git_repository() else {
            return;
        };
        let relative = Path::new(".agents/.gitignore");
        let path = target.root().join(relative);
        if desired
            .skill_directories()
            .iter()
            .any(|dir| crate::target::control_file_path(dir) == relative)
        {
            return;
        }
        if repository
            .facts_for(Path::new(crate::config::SKILLSET_STATE_PATH))
            .is_ok_and(|facts| facts.ignored)
        {
            return;
        }
        let facts = repository
            .facts_for(relative)
            .map_err(|error| error.to_string());
        let prior = fs::read(&path).ok();
        let entries = std::collections::BTreeSet::from([PathBuf::from("skillator-state.yaml")]);
        let bytes = crate::target::control_file_content(
            &entries,
            Path::new(".agents"),
            prior.as_deref(),
            None,
        )
        .into_bytes();
        let (state, _, protected, _) =
            crate::target::inspect_control_file(target, relative, facts.as_ref().ok(), &bytes);
        let expected = fingerprint(&path);
        let (safety, operation) = match state {
            _ if protected => (Safety::Blocked, Operation::None),
            ControlFileState::Missing | ControlFileState::PrefixRequired => {
                (Safety::Safe, Operation::WriteFile { bytes, expected })
            }
            ControlFileState::Modified => {
                (Safety::Guarded, Operation::WriteFile { bytes, expected })
            }
            _ => (Safety::Blocked, Operation::None),
        };
        self.git_facts.insert(path.clone(), facts);
        self.plan.items.insert(
            0,
            PlanItem {
                path,
                action: Action::WriteControlFile,
                safety,
                reason: "The Skillset reconciliation state needs a local ignore rule".to_owned(),
                operation,
            },
        );
    }
}

pub(crate) struct SkillsetRemoval {
    pub(crate) path: PathBuf,
    pub(crate) observed: EntryFingerprint,
    pub(crate) owner: Option<(EntryIdentity, bool)>,
}

impl PreparedPlan {
    pub(crate) fn exclude_direct_removals(&mut self, paths: &std::collections::BTreeSet<PathBuf>) {
        self.plan
            .items
            .retain(|item| item.action != Action::RemoveUnmanaged || !paths.contains(&item.path));
    }

    pub(crate) fn add_skillset_removals(
        &mut self,
        target: &Target,
        removals: Vec<SkillsetRemoval>,
    ) {
        let state_path = target.root().join(crate::config::SKILLSET_STATE_PATH);
        for removal in removals {
            if removal.observed == EntryFingerprint::Missing
                || self.plan.items.iter().any(|item| item.path == removal.path)
            {
                continue;
            }
            let (item, facts) = removal.plan(target, &state_path);
            self.git_facts.insert(item.path.clone(), facts);
            self.git_facts
                .entry(state_path.clone())
                .or_insert_with(|| target_path_facts(target, &state_path));
            self.plan.items.push(item);
        }
    }
}

impl SkillsetRemoval {
    fn plan(self, target: &Target, state_path: &Path) -> (PlanItem, Result<PathFacts, String>) {
        let facts = target_path_facts(target, &self.path);
        let owner = self.owner.filter(|_| {
            facts
                .as_ref()
                .is_ok_and(|facts| !facts.tracked && !facts.staged && !facts.unmerged)
        });
        let (safety, reason) = match owner {
            Some((_, true)) => (
                Safety::Safe,
                "Remove the former Skillset member's unchanged managed entry",
            ),
            Some((_, false)) => (
                Safety::Guarded,
                "The former Skillset member's managed entry has changed",
            ),
            _ => (
                Safety::Blocked,
                "Cannot verify ownership and safety of the former Skillset member",
            ),
        };
        let operation = owner.map_or(Operation::None, |(identity, _)| Operation::Remove {
            expected: self.observed,
            identity: Some(identity),
            skillset_state: Some(state_path.to_owned()),
        });
        let item = PlanItem {
            path: self.path,
            action: Action::RemoveUnmanaged,
            safety,
            reason: reason.to_owned(),
            operation,
        };
        (item, facts)
    }
}
