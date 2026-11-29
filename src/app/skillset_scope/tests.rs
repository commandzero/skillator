use super::*;
use crate::reconcile::{Checkpoint, on_next_checkpoint};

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

    fn select_skillset(&self, config: &RepositoryConfig) -> RepositoryConfig {
        let mut directories = config.skill_directories().to_vec();
        directories[0].set_skillset(self.id.clone(), true);
        config.with_skill_directories(directories).unwrap()
    }

    fn prepare_user_save(&self) -> PreparedUserScopeSave {
        let session = UserScopeWorkflow::load(&self.paths).unwrap();
        let desired = self.select_skillset(&session.config);
        UserScopeWorkflow::prepare_save(&self.paths, &session, desired).unwrap()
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
fn user_save_rolls_back_new_configuration_when_catalog_changes_after_publication() {
    let fixture = Fixture::new();
    let prepared = fixture.prepare_user_save();
    on_next_checkpoint(Checkpoint::ConfigurationPublished, move |path| {
        assert!(fs::read_to_string(path).unwrap().contains("skillsets:"));
        fs::write(fixture.catalog, b"changed catalog").unwrap();
    });
    let result = UserScopeWorkflow::commit_save(&fixture.paths, prepared, Authorization::SafeOnly);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("catalog changed since preview")
    );
    assert!(!fixture.paths.user_config().exists());
    assert!(!fixture.paths.home().join(SKILL_ENTRY).exists());
    assert!(!fixture.paths.home().join(SKILLSET_STATE_PATH).exists());
}

#[test]
fn repository_save_restores_original_configuration_when_state_changes_after_publication() {
    let fixture = Fixture::new();
    let root = fixture.temp.path().join("repo");
    assert!(
        std::process::Command::new("git")
            .args(["init", "--quiet"])
            .arg(&root)
            .status()
            .unwrap()
            .success()
    );
    let initial = TargetWorkflow::load(&root).unwrap();
    let config = root.join(LOCAL_TARGET_CONFIG);
    save_repository(&config, &initial.config, &Fingerprint::Absent).unwrap();
    let original = fs::read(&config).unwrap();
    let session = TargetWorkflow::load(&root).unwrap();
    let desired = fixture.select_skillset(&session.config);
    let prepared = TargetWorkflow::prepare_save(&fixture.paths, &session, desired).unwrap();
    let concurrent_state = root.join(SKILLSET_STATE_PATH);
    let state_to_change = concurrent_state.clone();
    on_next_checkpoint(Checkpoint::ConfigurationPublished, move |path| {
        assert!(fs::read_to_string(path).unwrap().contains("skillsets:"));
        fs::write(state_to_change, b"newer state").unwrap();
    });
    let result = TargetWorkflow::commit_save(prepared, Authorization::SafeOnly);
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("state changed since preview")
    );
    assert_eq!(fs::read(config).unwrap(), original);
    assert_eq!(fs::read(concurrent_state).unwrap(), b"newer state");
    assert!(!root.join(SKILL_ENTRY).exists());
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
    assert!(!fixture.paths.user_config().exists());
    assert!(!skill.exists());
}
