use super::*;
use crate::reconcile::{Checkpoint, on_next_checkpoint, on_next_staging};

const SKILL_ENTRY: &str = ".agents/skills/tdd";

struct Fixture {
    temp: tempfile::TempDir,
    paths: AppPaths,
    catalog: PathBuf,
    id: SkillsetId,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let skill = home.join(".skillator/library/tdd");
        fs::create_dir_all(&skill).unwrap();
        fs::write(
            skill.join("SKILL.md"),
            "---\nname: tdd\ndescription: Testing\n---\n",
        )
        .unwrap();
        let paths = AppPaths::new(home);
        let (library, _) = load_library_snapshot(&paths).unwrap();
        let catalog = CatalogSession::local(paths.home()).unwrap();
        let mut staged = catalog.catalog.clone();
        let member = SkillSelector::parse("local/library:tdd").unwrap().key;
        let id = staged
            .edit(None, "development".to_owned(), vec![member])
            .unwrap();
        catalog.save(&staged, &library).unwrap();
        Self {
            temp,
            paths,
            catalog: catalog.path,
            id,
        }
    }

    fn with_skillset(&self, config: &RepositoryConfig, enabled: bool) -> RepositoryConfig {
        let mut directories = config.skill_directories().to_vec();
        directories[0].set_skillset(self.id.clone(), enabled);
        config.with_skill_directories(directories).unwrap()
    }

    fn prepare_user_save(&self) -> PreparedUserScopeSave {
        let session = UserScopeWorkflow::load(&self.paths).unwrap();
        let desired = self.with_skillset(&session.config, true);
        UserScopeWorkflow::prepare_save(&self.paths, &session, desired).unwrap()
    }

    fn init_repo(&self) -> PathBuf {
        let root = self.temp.path().join("repo");
        assert!(
            std::process::Command::new("git")
                .args(["init", "--quiet"])
                .arg(&root)
                .status()
                .unwrap()
                .success()
        );
        root
    }

    fn repo_with_skillset(&self) -> TargetSession {
        let root = self.init_repo();
        let report = TargetWorkflow::mutate_skillset(
            &self.paths,
            &root,
            ScopeSkillsetEdit {
                selector: "development",
                directory: None,
                enable: true,
            },
            SyncMode::Apply { force: false },
        )
        .unwrap();
        assert_eq!(report.exit_status, 0, "{report:?}");
        TargetWorkflow::load(&root).unwrap()
    }

    fn repo_with_colliding_direct_selection(&self) -> TargetSession {
        let session = self.repo_with_skillset();
        let root = session.target.root();
        let alias = SkillSelector::parse("local/library:nested/tdd")
            .unwrap()
            .key;
        let directory = session.config.skill_directories()[0].key().clone();
        let config = session
            .config
            .with_enablements(vec![Enablement::new(
                directory,
                alias,
                MaterializationKind::Linked,
            )])
            .unwrap();
        save_repository(
            &root.join(LOCAL_TARGET_CONFIG),
            &config,
            &session.fingerprint,
        )
        .unwrap();
        TargetWorkflow::load(root).unwrap()
    }
}

fn assert_user_selection_absent(paths: &AppPaths) {
    assert!(!paths.user_config().exists());
    assert!(
        fs::symlink_metadata(paths.home().join(SKILL_ENTRY))
            .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    );
    assert!(!paths.home().join(SKILLSET_STATE_PATH).exists());
}

fn assert_repository_restored(root: &Path, original: &[u8], concurrent_state: &[u8]) {
    assert_eq!(fs::read(root.join(LOCAL_TARGET_CONFIG)).unwrap(), original);
    assert_eq!(
        fs::read(root.join(SKILLSET_STATE_PATH)).unwrap(),
        concurrent_state
    );
    let generated = [SKILL_ENTRY, ".agents/.gitignore"];
    for path in generated {
        assert!(
            fs::symlink_metadata(root.join(path))
                .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
            "{path}"
        );
    }
}

#[test]
fn prepared_user_save_refuses_a_catalog_changed_before_commit() {
    let fixture = Fixture::new();
    let prepared = fixture.prepare_user_save();
    fs::write(&fixture.catalog, b"changed catalog").unwrap();
    let result = UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("catalog changed since preview")
    );
    assert!(!fixture.paths.user_config().exists());
}

#[test]
fn user_save_rejects_a_catalog_origin_change_with_the_previous_file_untouched() {
    let fixture = Fixture::new();
    let prepared = fixture.prepare_user_save();
    let previous = fs::read(&fixture.catalog).unwrap();
    fs::write(
        fixture.paths.home().join(".skillator/config.yaml"),
        b"version: 1\nleader: {destination: leader.internal}\n",
    )
    .unwrap();
    assert!(
        crate::remote::load_skillset_catalog(fixture.paths.home())
            .unwrap()
            .read_only
    );

    let result = UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("catalog changed since preview")
    );
    assert_eq!(fs::read(&fixture.catalog).unwrap(), previous);
    assert!(!fixture.paths.user_config().exists());
}

#[test]
fn user_save_rejects_reconciliation_state_that_becomes_available_after_preview() {
    let fixture = Fixture::new();
    let state = fixture.paths.home().join(SKILLSET_STATE_PATH);
    fs::create_dir_all(state.parent().unwrap()).unwrap();
    fs::write(&state, b"unreadable state").unwrap();
    let prepared = fixture.prepare_user_save();
    fs::remove_file(&state).unwrap();

    let result = UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("state changed since preview")
    );
    assert!(!fixture.paths.user_config().exists());
}

enum ChangeDuring {
    Publication,
    MemberStaging,
}

impl ChangeDuring {
    fn inject(self, root: &Path, change: impl FnOnce() + 'static) {
        let config = root.join(LOCAL_TARGET_CONFIG);
        let fault = move || {
            assert!(fs::read_to_string(config).unwrap().contains("skillsets:"));
            change();
        };
        match self {
            Self::Publication => {
                on_next_checkpoint(Checkpoint::ConfigurationPublished, move |_| fault())
            }
            Self::MemberStaging => on_next_staging(root.join(SKILL_ENTRY), move || {
                fault();
                false
            }),
        }
    }
}

fn assert_user_save_rejects_catalog_change(timing: ChangeDuring) {
    let fixture = Fixture::new();
    let prepared = fixture.prepare_user_save();
    let home = fixture.paths.home().canonicalize().unwrap();
    timing.inject(&home, move || {
        fs::write(fixture.catalog, b"changed catalog").unwrap()
    });
    let result = UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("catalog changed since preview")
    );
    assert_user_selection_absent(&fixture.paths);
}

#[test]
fn user_save_rolls_back_new_configuration_when_catalog_changes_after_publication() {
    assert_user_save_rejects_catalog_change(ChangeDuring::Publication);
}

#[test]
fn user_save_reverses_publication_and_link_when_catalog_changes_during_staging() {
    assert_user_save_rejects_catalog_change(ChangeDuring::MemberStaging);
}

fn assert_repo_save_rejects_state_change(timing: ChangeDuring) {
    let fixture = Fixture::new();
    let root = fixture.init_repo().canonicalize().unwrap();
    let initial = TargetWorkflow::load(&root).unwrap();
    let config = root.join(LOCAL_TARGET_CONFIG);
    save_repository(&config, &initial.config, &Fingerprint::Absent).unwrap();
    let original = fs::read(&config).unwrap();
    let session = TargetWorkflow::load(&root).unwrap();
    let desired = fixture.with_skillset(&session.config, true);
    let prepared = TargetWorkflow::prepare_save(&fixture.paths, &session, desired).unwrap();
    let state = root.join(SKILLSET_STATE_PATH);
    timing.inject(&root, move || fs::write(state, b"newer state").unwrap());
    let result = TargetWorkflow::commit_save(prepared, Authorization::SafeOnly);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("state changed since preview")
    );
    assert_repository_restored(&root, &original, b"newer state");
}

#[test]
fn repository_save_restores_original_configuration_when_state_changes_after_publication() {
    assert_repo_save_rejects_state_change(ChangeDuring::Publication);
}

#[test]
fn repo_save_restores_configuration_and_control_files_on_late_state_change() {
    assert_repo_save_rejects_state_change(ChangeDuring::MemberStaging);
}

#[test]
fn user_save_keeps_external_configuration_and_reverses_its_own_link() {
    let fixture = Fixture::new();
    let prepared = fixture.prepare_user_save();
    let home = fixture.paths.home().canonicalize().unwrap();
    let config = fixture.paths.user_config();
    ChangeDuring::MemberStaging.inject(&home, move || fs::write(config, b"external").unwrap());

    let result = UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly);
    assert!(result.unwrap_err().to_string().contains("Cannot restore"));
    assert_eq!(fs::read(fixture.paths.user_config()).unwrap(), b"external");
    let entry = home.join(SKILL_ENTRY);
    assert!(!entry.is_symlink());
    assert!(!home.join(SKILLSET_STATE_PATH).exists());
}

#[test]
fn repository_save_rejects_byte_identical_state_staged_during_publication() {
    let fixture = Fixture::new();
    let session = fixture.repo_with_skillset();
    let root = session.target.root();
    let config = root.join(LOCAL_TARGET_CONFIG);
    let state = root.join(SKILLSET_STATE_PATH);
    let previous_config = fs::read(&config).unwrap();
    let previous_state = fs::read(&state).unwrap();
    let desired = fixture.with_skillset(&session.config, false);
    let plan = TargetWorkflow::prepare_save(&fixture.paths, &session, desired).unwrap();

    let repository = root.to_owned();
    on_next_checkpoint(Checkpoint::ConfigurationPublished, move |path| {
        assert!(!fs::read_to_string(path).unwrap().contains("skillsets:"));
        stage_state(&repository);
    });
    let result = TargetWorkflow::commit_save(plan, Authorization::SafeOnly);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("is tracked or staged")
    );
    let preserved_files = (fs::read(config).unwrap(), fs::read(state).unwrap());
    assert_eq!(preserved_files, (previous_config, previous_state));
    assert!(root.join(SKILL_ENTRY).is_symlink());
}

#[test]
fn skillset_removal_rechecks_git_protection_of_its_ownership_state() {
    let fixture = Fixture::new();
    let session = fixture.repo_with_skillset();
    let target = &session.target;
    let desired = fixture.with_skillset(&session.config, false);
    let (library, _) = load_library_snapshot(&fixture.paths).unwrap();
    let locks = TargetLocks::acquire(&[target]).unwrap();
    let scope = SkillsetScopePlan::prepare(
        &fixture.paths,
        target,
        (&session.config, &desired),
        &library,
    )
    .unwrap();
    let mut plan = scope
        .reconciliation(target, (&library, &RepositorySkillExceptions::new()), locks)
        .unwrap();

    let state = StateSession::load(target).unwrap();
    stage_state(target.root());
    let result = execute_locked(
        &mut plan,
        Authorization::AllGuarded,
        (target, scope.config(), &library),
        || Ok(()),
    );
    assert!(result.outcomes().iter().any(|outcome| {
        outcome.action == Action::RemoveUnmanaged && outcome.outcome == Outcome::Blocked
    }));
    assert!(target.root().join(SKILL_ENTRY).is_symlink());
    assert!(
        state
            .save(target, &state.state)
            .unwrap_err()
            .contains("is tracked or staged")
    );
}

#[test]
fn colliding_direct_removal_cannot_bypass_skillset_ownership_checks() {
    let fixture = Fixture::new();
    let session = fixture.repo_with_colliding_direct_selection();
    let root = session.target.root();
    let entry = root.join(SKILL_ENTRY);
    fs::rename(&entry, root.join("original-link")).unwrap();
    fs::create_dir_all(entry.join(".git")).unwrap();
    let marker = entry.join(".git/keep");
    fs::write(&marker, b"keep").unwrap();

    let desired = fixture
        .with_skillset(&session.config, false)
        .with_enablements(vec![])
        .unwrap();
    let plan = TargetWorkflow::prepare_save(&fixture.paths, &session, desired).unwrap();
    let result = TargetWorkflow::commit_save(plan, Authorization::AllGuarded).unwrap();
    assert!(
        result
            .changes
            .iter()
            .any(|change| change.path == SKILL_ENTRY && change.outcome == ReportOutcome::Blocked)
    );
    assert_eq!(fs::read(&marker).unwrap(), b"keep");
}

#[test]
fn removing_a_colliding_direct_selection_preserves_the_active_skillset_entry() {
    let fixture = Fixture::new();
    let session = fixture.repo_with_colliding_direct_selection();
    let entry = session.target.root().join(SKILL_ENTRY);
    let destination = fs::read_link(&entry).unwrap();
    let desired = session.config.with_enablements(vec![]).unwrap();
    let plan = TargetWorkflow::prepare_save(&fixture.paths, &session, desired).unwrap();
    let result = TargetWorkflow::commit_save(plan, Authorization::AllGuarded).unwrap();
    assert_eq!(result.exit_status, 0, "{result:?}");
    assert_eq!(fs::read_link(entry).unwrap(), destination);
}

#[test]
fn sync_stops_removals_and_preserves_state_when_configuration_changes_mid_apply() {
    let fixture = Fixture::new();
    let prepared = fixture.prepare_user_save();
    UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly).unwrap();
    let home = fixture.paths.home().canonicalize().unwrap();
    let state = home.join(SKILLSET_STATE_PATH);
    let previous_state = fs::read(&state).unwrap();
    let source = home.join(".skillator/library/new-skill");
    fs::create_dir_all(&source).unwrap();
    fs::write(
        source.join("SKILL.md"),
        "---\nname: new-skill\ndescription: Testing\n---\n",
    )
    .unwrap();
    SkillsetWorkflow::edit(
        &fixture.paths,
        CatalogEdit::Update {
            selector: "development".to_owned(),
            name: None,
            add: vec!["local/library:new-skill".to_owned()],
            remove: vec!["local/library:tdd".to_owned()],
        },
        SyncMode::Apply { force: false },
    )
    .unwrap();

    let config = fixture.paths.user_config();
    on_next_staging(home.join(".agents/skills/new-skill"), move || {
        fs::write(config, b"changed scope configuration").unwrap();
        false
    });
    let report = UserScopeWorkflow::sync(&fixture.paths, SyncMode::Apply { force: true }).unwrap();
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.code == "skillset_plan_stale")
    );
    assert!(home.join(SKILL_ENTRY).is_symlink());
    assert_eq!(fs::read(state).unwrap(), previous_state);
}

#[test]
fn worktree_sync_rolls_back_when_primary_configuration_changes_during_publication() {
    let fixture = Fixture::new();
    let session = fixture.repo_with_skillset();
    let primary = session.target.root();
    git(
        primary,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "initial",
        ],
    );
    let worktree = primary.with_file_name("linked");
    git(
        primary,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            worktree.to_str().unwrap(),
        ],
    );
    let primary_config = primary.join(LOCAL_TARGET_CONFIG);
    on_next_checkpoint(Checkpoint::ConfigurationPublished, move |destination| {
        assert!(destination.is_file());
        fs::write(primary_config, b"newer primary configuration").unwrap();
    });
    let result =
        WorktreeSyncWorkflow::run(&fixture.paths, &worktree, SyncMode::Apply { force: false });
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("configuration changed since preview")
    );
    assert!(!worktree.join(LOCAL_TARGET_CONFIG).exists());
    assert!(!worktree.join(SKILL_ENTRY).exists());
}

fn stage_state(repository: &Path) {
    git(repository, &["add", "-f", "--", SKILLSET_STATE_PATH]);
}

fn git(repository: &Path, args: &[&str]) {
    assert!(
        std::process::Command::new("git")
            .current_dir(repository)
            .args(args)
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn user_save_preserves_a_configuration_changed_during_stale_plan_rollback() {
    let fixture = Fixture::new();
    let prepared = fixture.prepare_user_save();
    on_next_checkpoint(Checkpoint::ConfigurationPublished, move |path| {
        fs::write(path, b"external configuration").unwrap();
        fs::write(fixture.catalog, b"changed catalog").unwrap();
    });
    let result = UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly);
    assert!(result.unwrap_err().to_string().contains("Cannot restore"));
    assert_eq!(
        fs::read(fixture.paths.user_config()).unwrap(),
        b"external configuration"
    );
    assert!(!fixture.paths.home().join(SKILL_ENTRY).exists());
}

#[test]
fn cli_skillset_save_rolls_back_materializations_when_the_published_plan_becomes_stale() {
    let fixture = Fixture::new();
    let skill = fixture.paths.home().join(SKILL_ENTRY);
    let applied_skill = skill.clone();
    on_next_checkpoint(Checkpoint::ConfigurationPublished, move |path| {
        assert!(path.is_file());
        assert!(applied_skill.is_symlink());
        fs::write(fixture.catalog, b"changed catalog").unwrap();
    });
    let report = UserScopeWorkflow::mutate_skillset(
        &fixture.paths,
        ScopeSkillsetEdit {
            selector: "development",
            directory: None,
            enable: true,
        },
        SyncMode::Apply { force: false },
    )
    .unwrap();
    assert_eq!(report.exit_status, 1);
    assert!(
        report
            .diagnostics
            .iter()
            .any(|item| item.message.contains("catalog changed since preview"))
    );
    assert_user_selection_absent(&fixture.paths);
}

#[test]
fn user_save_keeps_desired_selection_after_ordinary_io_failure_and_sync_retries() {
    let fixture = Fixture::new();
    let prepared = fixture.prepare_user_save();
    let skill = fixture
        .paths
        .home()
        .canonicalize()
        .unwrap()
        .join(SKILL_ENTRY);
    crate::reconcile::fail_next_staging_at(skill.clone());
    let report =
        UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly).unwrap();
    assert_eq!(report.exit_status, 1);
    assert!(
        report
            .changes
            .iter()
            .any(|change| change.outcome == ReportOutcome::Failed)
    );
    let saved = UserScopeWorkflow::load(&fixture.paths).unwrap();
    assert!(saved.config.has_skillsets());
    assert!(!skill.is_symlink());
    let retry = UserScopeWorkflow::sync(&fixture.paths, SyncMode::Apply { force: false }).unwrap();
    assert_eq!(retry.exit_status, 0, "{retry:?}");
    assert!(skill.is_symlink());
}
