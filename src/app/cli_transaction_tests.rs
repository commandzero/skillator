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

    fn link(&self, scope: Scope) -> CommandReport {
        self.materialize(scope, MaterializationKind::Linked)
    }

    fn materialize(&self, scope: Scope, kind: MaterializationKind) -> CommandReport {
        let materialization = Some(kind);
        match scope {
            Scope::Target => TargetWorkflow::mutate_enablement(
                &self.paths,
                &self.target,
                &self.selector,
                None,
                materialization,
                SyncMode::Apply { force: true },
            ),
            Scope::User => UserScopeWorkflow::mutate_enablement(
                &self.paths,
                &self.selector,
                materialization,
                SyncMode::Apply { force: false },
            ),
        }
        .unwrap()
    }
}

enum Scope {
    Target,
    User,
}

fn assert_aborted(report: &CommandReport) {
    assert_eq!(report.exit_status, 1, "{report:#?}");
    assert_eq!(report.status, ReportStatus::NotConverged, "{report:#?}");
}

fn assert_original_target(destination: &Path, config: &Path) {
    assert_eq!(fs::read(config).unwrap(), ORIGINAL);
    assert_eq!(fs::read_to_string(destination).unwrap(), "keep my file");
}

fn assert_link_rolled_back(report: &CommandReport) {
    assert!(
        report.changes.iter().any(|change| {
            change.path == DESTINATION && change.outcome == ReportOutcome::RolledBack
        }),
        "{report:#?}"
    );
}

fn assert_recovery_at(report: &CommandReport, path: &Path) {
    assert!(
        report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "recovery_required"
                && diagnostic.message.contains(path.to_str().unwrap())
        }),
        "{report:#?}"
    );
}

#[test]
fn target_cli_keeps_displaced_content_outside_the_managed_skills() {
    let fixture = Fixture::new();
    let (destination, config) = fixture.guarded_target();

    let report = fixture.link(Scope::Target);

    assert_eq!(report.exit_status, 0, "{report:#?}");
    assert_eq!(fs::read_link(&destination).unwrap(), fixture.source);
    assert_eq!(
        fs::read_dir(destination.parent().unwrap()).unwrap().count(),
        1
    );
    let retained = fixture.target.join(".git");
    assert_retained(
        &report,
        &retained,
        destination.file_name().unwrap(),
        b"keep my file",
    );
    assert_retained(&report, &retained, config.file_name().unwrap(), ORIGINAL);
    let repeated = fixture.link(Scope::Target);
    assert_eq!(repeated.exit_status, 0, "{repeated:#?}");
    assert!(
        repeated
            .diagnostics
            .iter()
            .all(|item| item.code != "transaction_files_retained")
    );
}

fn assert_retained(report: &CommandReport, root: &Path, name: &std::ffi::OsStr, bytes: &[u8]) {
    let path = fs::read_dir(root)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".skillator-retained-")
        })
        .map(|path| path.join(name))
        .find(|path| fs::read(path).is_ok_and(|current| current == bytes))
        .expect("the old content was archived");
    assert!(
        report.diagnostics.iter().any(|diagnostic| {
            diagnostic.code == "transaction_files_retained"
                && diagnostic.message.contains(path.to_str().unwrap())
        }),
        "{report:#?}"
    );
}

#[test]
fn user_cli_copy_stages_nested_files_and_links() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let fixture = Fixture::new();
    let file = Path::new("scripts/helpers/run");
    fs::create_dir_all(fixture.source.join(file.parent().unwrap())).unwrap();
    fs::write(fixture.source.join(file), "run").unwrap();
    fs::set_permissions(fixture.source.join(file), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(fixture.source.join("scripts.env"), "ready").unwrap();
    symlink(file, fixture.source.join("run")).unwrap();

    let report = fixture.materialize(Scope::User, MaterializationKind::Copied);

    assert_eq!(report.exit_status, 0, "{report:#?}");
    let destination = fixture.paths.home().join(DESTINATION);
    assert_eq!(fs::read_link(destination.join("run")).unwrap(), file);
    assert_eq!(fs::read_to_string(destination.join("run")).unwrap(), "run");
    assert_eq!(
        fs::read_to_string(destination.join("scripts.env")).unwrap(),
        "ready"
    );
    assert_eq!(
        fs::metadata(destination.join(file))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
}

#[test]
fn target_cli_rolls_back_a_forced_edit_when_staging_fails() {
    let fixture = Fixture::new();
    let (destination, config) = fixture.guarded_target();
    crate::reconcile::fail_next_staging_at(destination.clone());

    let report = fixture.link(Scope::Target);

    assert_aborted(&report);
    assert_original_target(&destination, &config);
    assert!(!fixture.target.join(".agents/.gitignore").exists());
    assert!(!fixture.paths.target_registry().exists());
}

#[test]
fn user_cli_rolls_back_a_first_edit_when_staging_fails() {
    let fixture = Fixture::new();
    let destination = fixture.paths.home().join(DESTINATION);
    crate::reconcile::fail_next_staging_at(destination.clone());

    let report = fixture.link(Scope::User);

    assert_aborted(&report);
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

    let report = fixture.link(Scope::User);

    assert_aborted(&report);
    assert_link_rolled_back(&report);
    assert!(!fixture.paths.home().join(".agents").exists());
}

#[test]
fn target_cli_restores_replaced_content_when_configuration_cannot_be_staged() {
    use std::os::unix::fs::MetadataExt;

    let fixture = Fixture::new();
    let (destination, config) = fixture.guarded_target();
    let original_inode = fs::symlink_metadata(&destination).unwrap().ino();
    crate::reconcile::fail_next_staging_at(config.clone());

    let report = fixture.link(Scope::Target);

    assert_aborted(&report);
    assert_link_rolled_back(&report);
    assert_original_target(&destination, &config);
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

    let report = fixture.link(Scope::Target);

    assert_aborted(&report);
    assert_eq!(fs::read(&config).unwrap(), ORIGINAL);
    assert_eq!(fs::read_to_string(&destination).unwrap(), "concurrent edit");
    let saved = retained_backup(&destination);
    assert_eq!(fs::read_to_string(&saved).unwrap(), "keep my file");
    assert_recovery_at(&report, &saved);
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

#[test]
fn repair_rolls_back_if_its_unchanged_configuration_is_edited_before_commit() {
    use crate::reconcile::{Checkpoint, on_next_checkpoint};

    let fixture = Fixture::new();
    assert_eq!(fixture.link(Scope::User).exit_status, 0);
    let destination = fixture.paths.home().join(DESTINATION);
    fs::remove_file(&destination).unwrap();
    on_next_checkpoint(Checkpoint::ConfigurationPublished, |config| {
        fs::write(config, ORIGINAL).unwrap();
    });

    let report = fixture.link(Scope::User);

    assert_aborted(&report);
    assert!(destination.symlink_metadata().is_err());
    assert_eq!(fs::read(fixture.paths.user_config()).unwrap(), ORIGINAL);
}

#[test]
fn configuration_exchange_keeps_unverified_content_in_staging_for_recovery() {
    use crate::reconcile::{Checkpoint, on_next_checkpoint};

    let fixture = Fixture::new();
    let (destination, config) = fixture.guarded_target();
    let relocated = fixture.target.join("externally-moved-configuration");
    let prior = relocated.clone();
    let (send, receive) = std::sync::mpsc::channel();
    on_next_checkpoint(Checkpoint::ConfigurationExchanged, move |stage| {
        fs::rename(stage, prior).unwrap();
        fs::write(stage, "unverified configuration").unwrap();
        send.send(stage.to_owned()).unwrap();
    });

    let report = fixture.link(Scope::Target);
    let staged = receive.try_recv().expect("configuration was exchanged");

    assert_aborted(&report);
    assert_unverified_content_remains_staged(&staged, &config);
    assert_eq!(fs::read(relocated).unwrap(), ORIGINAL);
    assert_eq!(fs::read_to_string(destination).unwrap(), "keep my file");
    assert!(report.diagnostics.iter().any(|diagnostic| {
        diagnostic.code == "recovery_required"
            && diagnostic
                .message
                .contains(staged.parent().unwrap().to_str().unwrap())
    }));
}

fn assert_unverified_content_remains_staged(staged: &Path, config: &Path) {
    assert!(staged.exists(), "unverified content should remain staged");
    assert_eq!(
        fs::read_to_string(staged).unwrap(),
        "unverified configuration"
    );
    assert_ne!(
        fs::read_to_string(config).unwrap(),
        "unverified configuration"
    );
}

#[test]
fn transaction_artifact_creation_stays_inside_the_target_after_a_parent_swap() {
    use crate::reconcile::{Checkpoint, on_next_checkpoint};

    let fixture = Fixture::new();
    let (_, config) = fixture.guarded_target();
    let outside = fixture.paths.home().join("outside");
    fs::create_dir(&outside).unwrap();
    let displaced = fixture.target.join("displaced-parent");
    let swap = (outside.clone(), displaced.clone());
    on_next_checkpoint(Checkpoint::ArtifactParentChecked, move |parent| {
        fs::rename(parent, &swap.1).unwrap();
        std::os::unix::fs::symlink(&swap.0, parent).unwrap();
    });

    let report = fixture.link(Scope::Target);

    assert_aborted(&report);
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
    assert_eq!(
        fs::read(displaced.join(config.file_name().unwrap())).unwrap(),
        ORIGINAL
    );
}

#[test]
fn rollback_retains_a_replacement_at_a_verified_cleanup_path() {
    use crate::reconcile::{Checkpoint, on_next_checkpoint};

    let fixture = Fixture::new();
    let (destination, config) = fixture.guarded_target();
    let (send, receive) = std::sync::mpsc::channel();
    crate::reconcile::fail_next_staging_at(config.clone());
    on_next_checkpoint(Checkpoint::ArtifactPayloadVerified, move |payload| {
        fs::remove_file(payload).unwrap();
        fs::write(payload, "concurrent replacement").unwrap();
        send.send(payload.to_owned()).unwrap();
    });

    let report = fixture.link(Scope::Target);
    let replacement = receive.try_recv().expect("the cleanup verified a payload");

    assert_aborted(&report);
    assert_original_target(&destination, &config);
    assert_eq!(
        fs::read_to_string(&replacement).unwrap(),
        "concurrent replacement"
    );
    assert_recovery_at(&report, replacement.parent().unwrap());
}
