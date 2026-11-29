use super::*;

const ORIGINAL: &[u8] = b"version: 1\nagents:\n  path: .agents/skills\n  skills: {}\n";
const SKILL: &str = "test-skill";
const DESTINATION: &str = ".agents/skills/test-skill";

struct Fixture {
    _temp: tempfile::TempDir,
    paths: AppPaths,
    target: PathBuf,
    selector: SkillSelector,
    source: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let home = root.join("home");
        let source = home.join(".skillator/library/test-skill");
        fs::create_dir_all(&source).unwrap();
        fs::write(
            source.join("SKILL.md"),
            "---\nname: test-skill\ndescription: Test publication\n---\n",
        )
        .unwrap();
        let target = root.join("target");
        fs::create_dir(&target).unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "--quiet"])
                .current_dir(&target)
                .status()
                .unwrap()
                .success()
        );
        Self {
            _temp: temp,
            paths: AppPaths::new(home),
            target,
            selector: SkillSelector::parse(&format!("local/library:{SKILL}")).unwrap(),
            source,
        }
    }

    fn guarded_target(&self) -> (PathBuf, PathBuf) {
        let destination = self.target.join(DESTINATION);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(&destination, "keep my file").unwrap();
        let config = self.target.join(LOCAL_TARGET_CONFIG);
        fs::write(&config, ORIGINAL).unwrap();
        (destination, config)
    }

    fn force_target_link(&self) -> CommandReport {
        TargetWorkflow::mutate_enablement(
            &self.paths,
            &self.target,
            &self.selector,
            None,
            Some(MaterializationKind::Linked),
            SyncMode::Apply { force: true },
        )
        .unwrap()
    }
}

#[test]
fn target_cli_rolls_back_a_forced_edit_when_staging_fails() {
    let fixture = Fixture::new();
    let (destination, config) = fixture.guarded_target();
    crate::reconcile::fail_next_staging_at(destination.clone());

    let report = fixture.force_target_link();

    assert_eq!(report.exit_status, 1, "{report:#?}");
    assert_eq!(fs::read(config).unwrap(), ORIGINAL);
    assert_eq!(fs::read_to_string(destination).unwrap(), "keep my file");
    assert!(!fixture.target.join(".agents/.gitignore").exists());
    assert!(!fixture.paths.target_registry().exists());
}

#[test]
fn user_cli_rolls_back_a_first_edit_when_staging_fails() {
    let fixture = Fixture::new();
    let destination = fixture.paths.home().join(DESTINATION);
    crate::reconcile::fail_next_staging_at(destination.clone());

    let report = UserScopeWorkflow::mutate_enablement(
        &fixture.paths,
        &fixture.selector,
        Some(MaterializationKind::Linked),
        SyncMode::Apply { force: false },
    )
    .unwrap();

    assert_eq!(report.exit_status, 1, "{report:#?}");
    assert!(!fixture.paths.user_config().exists());
    assert!(!destination.parent().unwrap().exists());
    assert!(!fixture.paths.home().join(".agents").exists());
}

#[test]
fn user_cli_rolls_back_when_a_link_source_disappears_during_configuration_write() {
    let fixture = Fixture::new();
    let source = fixture.source.clone();
    crate::reconcile::on_next_staging(fixture.paths.user_config(), move || {
        fs::remove_dir_all(source).unwrap();
        false
    });

    let report = UserScopeWorkflow::mutate_enablement(
        &fixture.paths,
        &fixture.selector,
        Some(MaterializationKind::Linked),
        SyncMode::Apply { force: false },
    )
    .unwrap();

    assert_eq!(report.exit_status, 1, "{report:#?}");
    assert!(report.changes.iter().any(|change| {
        change.path == DESTINATION && change.outcome == ReportOutcome::RolledBack
    }));
    assert!(!fixture.paths.home().join(".agents").exists());
}

#[test]
fn target_cli_restores_replaced_content_when_configuration_cannot_be_staged() {
    use std::os::unix::fs::MetadataExt;

    let fixture = Fixture::new();
    let (destination, config) = fixture.guarded_target();
    let original_inode = fs::symlink_metadata(&destination).unwrap().ino();
    crate::reconcile::fail_next_staging_at(config.clone());

    let report = fixture.force_target_link();

    assert_eq!(report.exit_status, 1, "{report:#?}");
    assert!(report.changes.iter().any(|change| {
        change.path == DESTINATION && change.outcome == ReportOutcome::RolledBack
    }));
    assert_eq!(fs::read(&config).unwrap(), ORIGINAL);
    assert_eq!(fs::read_to_string(&destination).unwrap(), "keep my file");
    assert_eq!(
        fs::symlink_metadata(&destination).unwrap().ino(),
        original_inode
    );
    assert_eq!(
        fs::read_dir(destination.parent().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn target_cli_preserves_concurrent_changes_and_reports_the_retained_backup() {
    let fixture = Fixture::new();
    let (destination, config) = fixture.guarded_target();
    let changed = destination.clone();
    crate::reconcile::on_next_staging(config.clone(), move || {
        fs::remove_file(&changed).unwrap();
        fs::write(&changed, "concurrent edit").unwrap();
        false
    });

    let report = fixture.force_target_link();

    assert_eq!(report.exit_status, 1, "{report:#?}");
    assert_eq!(fs::read(&config).unwrap(), ORIGINAL);
    assert_eq!(fs::read_to_string(&destination).unwrap(), "concurrent edit");
    let saved = retained_backup(&destination);
    assert_eq!(fs::read_to_string(&saved).unwrap(), "keep my file");
    assert!(report.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "recovery_required"
            && diagnostic.message.contains(saved.to_str().unwrap())
    }));
}

fn retained_backup(destination: &Path) -> PathBuf {
    fs::read_dir(destination.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with(".skillator-backup-")
        })
        .map(|path| path.join(SKILL))
        .find(|path| path.is_file())
        .expect("original occupant remains in its backup")
}
