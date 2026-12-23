use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

struct Fixture {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            home: tempfile::tempdir().unwrap(),
            repo: tempfile::tempdir().unwrap(),
        };
        assert!(
            Command::new("git")
                .args(["init", "--quiet"])
                .current_dir(fixture.repo.path())
                .status()
                .unwrap()
                .success()
        );
        for name in ["tdd", "diagnose", "spec"] {
            let dir = fixture.member(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(
                dir.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: Example\n---\n"),
            )
            .unwrap();
        }
        fixture
    }

    fn member(&self, name: &str) -> std::path::PathBuf {
        self.home.path().join(".skillator/library").join(name)
    }

    fn command(&self, args: &[&str], status: i32) -> Value {
        let output = self
            .command_process()
            .args(args)
            .arg("--format=json")
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(status),
            "{args:?}\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn command_process(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_skillator"));
        command
            .current_dir(self.repo.path())
            .env("HOME", self.home.path());
        command
    }

    fn create(&self, name: &str, members: &[&str]) -> String {
        let mut args = vec!["library", "skillset", "create", name];
        for member in members {
            args.extend(["--skill", member]);
        }
        let report = self.command(&args, 0);
        report["diagnostics"][0]["data"]["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

fn entry(root: &Path, name: &str) -> std::path::PathBuf {
    root.join(".agents/skills").join(name)
}

#[test]
fn overlapping_sets_and_direct_modes_survive_independent_toggles() {
    let fixture = Fixture::new();
    fixture.create(
        "development",
        &["local/library:tdd", "local/library:diagnose"],
    );
    fixture.create("review", &["local/library:tdd"]);
    fixture.command(&["target", "copy", "local/library:tdd"], 0);
    fixture.command(
        &["target", "skillset", "enable", "development", "--check"],
        1,
    );
    assert!(!entry(fixture.repo.path(), "diagnose").exists());
    assert!(
        !fixture
            .repo
            .path()
            .join(".agents/skillator-state.yaml")
            .exists()
    );
    fixture.command(&["target", "skillset", "enable", "development"], 0);
    fixture.command(&["target", "skillset", "enable", "review"], 0);
    fixture.command(&["target", "remove", "local/library:tdd"], 0);
    fixture.command(&["target", "skillset", "disable", "development"], 0);
    assert!(!entry(fixture.repo.path(), "diagnose").is_symlink());
    assert!(entry(fixture.repo.path(), "tdd").is_dir());
    assert!(!entry(fixture.repo.path(), "tdd").is_symlink());
    let rows = fixture.command(&["target", "list"], 0);
    let tdd = &rows["directories"][0]["enablements"][0];
    assert_eq!(tdd["individually_selected"], false);
    assert_eq!(tdd["materialization"], "copied");
    assert_eq!(tdd["skillsets"].as_array().unwrap().len(), 1);
    fixture.command(&["target", "skillset", "disable", "review"], 0);
    assert!(!entry(fixture.repo.path(), "tdd").exists());
}

#[test]
fn live_membership_and_unavailable_definitions_reconcile_explicitly() {
    let fixture = Fixture::new();
    let id = fixture.create(
        "development",
        &["local/library:tdd", "local/library:diagnose"],
    );
    fs::rename(fixture.member("diagnose"), fixture.member("../unavailable")).unwrap();
    let partial = fixture.command(&["user", "skillset", "enable", "development"], 1);
    assert!(
        partial["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["code"] == "unavailable_skillset_member")
    );
    assert!(entry(fixture.home.path(), "tdd").is_symlink());
    assert!(!entry(fixture.repo.path(), "tdd").exists());
    fs::rename(fixture.member("../unavailable"), fixture.member("diagnose")).unwrap();
    fixture.command(&["sync", "user"], 0);
    assert!(entry(fixture.home.path(), "diagnose").is_symlink());
    fixture.command(
        &[
            "library",
            "skillset",
            "edit",
            "development",
            "--remove",
            "local/library:tdd",
            "--add",
            "local/library:spec",
        ],
        0,
    );
    assert!(entry(fixture.home.path(), "tdd").is_symlink());
    let config = fixture.home.path().join(".agents/skillator.yaml");
    let before = fs::read(&config).unwrap();
    fixture.command(&["sync", "user", "--check"], 1);
    assert!(entry(fixture.home.path(), "tdd").is_symlink());
    fixture.command(&["sync", "user"], 0);
    assert!(!entry(fixture.home.path(), "tdd").exists());
    assert!(entry(fixture.home.path(), "spec").is_symlink());
    assert_eq!(fs::read(&config).unwrap(), before);
    fixture.command(&["library", "skillset", "delete", "development"], 0);
    fixture.create("development", &["local/library:tdd"]);
    fixture.command(&["sync", "user"], 1);
    assert!(entry(fixture.home.path(), "diagnose").is_symlink());
    assert!(entry(fixture.home.path(), "spec").is_symlink());
    assert!(!entry(fixture.home.path(), "tdd").exists());
    fixture.command(&["user", "skillset", "disable", &format!("id:{id}")], 0);
    assert!(!entry(fixture.home.path(), "diagnose").exists());
    assert!(!entry(fixture.home.path(), "spec").exists());
}

#[test]
fn unavailable_definition_preserves_only_its_contributions() {
    let fixture = Fixture::new();
    fixture.create("development", &["local/library:tdd"]);
    fixture.create("review", &["local/library:tdd", "local/library:diagnose"]);
    fixture.command(&["user", "skillset", "enable", "development"], 0);
    fixture.command(&["user", "skillset", "enable", "review"], 0);
    fixture.command(&["library", "skillset", "delete", "development"], 0);
    fixture.command(
        &[
            "library",
            "skillset",
            "edit",
            "review",
            "--remove",
            "local/library:tdd",
            "--remove",
            "local/library:diagnose",
        ],
        0,
    );
    fixture.command(&["sync", "user"], 1);
    assert!(entry(fixture.home.path(), "tdd").is_symlink());
    assert!(!entry(fixture.home.path(), "diagnose").is_symlink());
}

#[test]
fn delete_rejects_a_well_formed_but_unknown_skillset_id() {
    let fixture = Fixture::new();
    let id = format!("id:{}", fixture.create("review", &[]));
    fixture.command(&["library", "skillset", "delete", &id], 0);
    let catalog = fixture.home.path().join(".skillator/skillsets.yaml");
    let before = fs::read(&catalog).unwrap();
    let report = fixture
        .command_process()
        .args(["library", "skillset", "delete", &id])
        .output()
        .unwrap();
    assert_eq!(report.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&report.stderr).contains("Unknown Skillset"));
    assert_eq!(fs::read(catalog).unwrap(), before);
}

#[test]
fn missing_definition_keeps_edited_copy_and_nested_git_blocks_removal() {
    let fixture = Fixture::new();
    let id = fixture.create("development", &["local/library:tdd"]);
    fixture.command(&["user", "copy", "local/library:tdd"], 0);
    fixture.command(&["user", "skillset", "enable", "development"], 0);
    fixture.command(&["user", "remove", "local/library:tdd"], 0);
    let copy = entry(fixture.home.path(), "tdd");
    fs::write(copy.join("notes"), "local edit").unwrap();
    fixture.command(&["library", "skillset", "delete", "development"], 0);
    fixture.command(&["sync", "user", "--force"], 1);
    assert_eq!(
        fs::read_to_string(copy.join("notes")).unwrap(),
        "local edit"
    );
    fs::remove_file(copy.join("notes")).unwrap();
    fs::create_dir(copy.join(".git")).unwrap();
    fs::write(copy.join(".git/keep"), "keep").unwrap();
    fixture.command(
        &[
            "user",
            "skillset",
            "disable",
            &format!("id:{id}"),
            "--force",
        ],
        1,
    );
    assert_eq!(fs::read_to_string(copy.join(".git/keep")).unwrap(), "keep");
}

#[test]
fn unresolved_member_still_participates_in_collision_detection() {
    let fixture = Fixture::new();
    for path in ["first/tdd", "second/tdd"] {
        let skill = fixture.member(path);
        fs::create_dir_all(&skill).unwrap();
        fs::write(
            skill.join("SKILL.md"),
            "---\nname: tdd\ndescription: Testing\n---\n",
        )
        .unwrap();
    }
    fixture.create(
        "overlap",
        &["local/library:first/tdd", "local/library:second/tdd"],
    );
    fs::remove_dir_all(fixture.member("second/tdd")).unwrap();
    fixture.command(&["user", "skillset", "enable", "overlap", "--force"], 1);
    assert!(!entry(fixture.home.path(), "tdd").exists());
}

#[test]
fn create_preview_is_identical_and_write_free() {
    let fixture = Fixture::new();
    let command = ["library", "skillset", "create", "development", "--check"];
    assert_eq!(fixture.command(&command, 1), fixture.command(&command, 1));
    assert!(
        !fixture
            .home
            .path()
            .join(".skillator/skillsets.yaml")
            .exists()
    );
}

#[test]
fn recovery_retains_ownership_until_a_disabled_entry_can_be_removed() {
    let fixture = Fixture::new();
    fixture.create("development", &["local/library:tdd"]);
    fixture.command(&["user", "skillset", "enable", "development"], 0);
    fixture.command(
        &[
            "library",
            "skillset",
            "edit",
            "development",
            "--remove",
            "local/library:tdd",
        ],
        0,
    );
    let entry = entry(fixture.home.path(), "tdd");
    let first = entry.with_file_name(".skillator-backup-1-1-746464");
    let second = entry.with_file_name(".skillator-backup-1-2-746464");
    fs::rename(&entry, &first).unwrap();
    std::os::unix::fs::symlink(fixture.member("tdd"), &second).unwrap();
    fixture.command(&["sync", "user"], 1);
    fs::remove_file(&second).unwrap();
    fixture.command(&["sync", "user"], 1);
    assert!(entry.is_symlink());
    fixture.command(&["sync", "user"], 0);
    assert!(!entry.exists());
}

#[test]
fn sync_forgets_ownership_of_an_absent_retired_entry() {
    let fixture = Fixture::new();
    fixture.create("development", &["local/library:tdd"]);
    fixture.command(&["user", "skillset", "enable", "development"], 0);
    let metadata = fixture.home.path().join(".agents/skillator-state.yaml");
    assert!(
        fs::read_to_string(&metadata)
            .unwrap()
            .contains(".agents/skills/tdd")
    );
    fs::remove_file(entry(fixture.home.path(), "tdd")).unwrap();
    fixture.command(
        &[
            "library",
            "skillset",
            "edit",
            "development",
            "--remove",
            "local/library:tdd",
        ],
        0,
    );

    fixture.command(&["sync", "user"], 0);
    assert!(
        !fs::read_to_string(&metadata)
            .unwrap()
            .contains(".agents/skills/tdd")
    );
}

#[test]
fn invalid_or_tracked_ownership_state_cannot_authorize_removal() {
    let fixture = Fixture::new();
    fixture.create("development", &["local/library:tdd"]);
    fixture.command(&["target", "skillset", "enable", "development"], 0);
    let metadata = fixture.repo.path().join(".agents/skillator-state.yaml");
    let original = fs::read(&metadata).unwrap();
    fixture.command(
        &[
            "library",
            "skillset",
            "edit",
            "development",
            "--remove",
            "local/library:tdd",
        ],
        0,
    );
    fs::write(&metadata, "invalid state").unwrap();
    fixture.command(&["sync", "target", "--force"], 1);
    let tdd = entry(fixture.repo.path(), "tdd");
    assert!(tdd.is_symlink());
    fs::write(&metadata, &original).unwrap();
    assert!(
        Command::new("git")
            .args(["add", "-f", ".agents/skillator-state.yaml"])
            .current_dir(fixture.repo.path())
            .status()
            .unwrap()
            .success()
    );
    fixture.command(&["sync", "target", "--force"], 1);
    assert!(tdd.is_symlink());
    assert_eq!(fs::read(&metadata).unwrap(), original);
}

#[test]
fn managed_entry_must_match_the_configured_directory_and_skill() {
    for destination in ["unmanaged/skills/tdd", ".agents/skills/manual"] {
        let fixture = Fixture::new();
        fixture.create("development", &["local/library:tdd"]);
        fixture.command(&["target", "skillset", "enable", "development"], 0);
        let root = fixture.repo.path();
        let moved = root.join(destination);
        fs::create_dir_all(moved.parent().unwrap()).unwrap();
        fs::rename(entry(root, "tdd"), &moved).unwrap();
        let path = root.join(".agents/skillator-state.yaml");
        let state = fs::read_to_string(&path).unwrap();
        let modified = state.replace(".agents/skills/tdd", destination);
        assert_ne!(modified, state);
        fs::write(path, modified).unwrap();

        fixture.command(
            &[
                "library",
                "skillset",
                "edit",
                "development",
                "--remove",
                "local/library:tdd",
            ],
            0,
        );
        let report = fixture.command(&["sync", "target", "--force"], 1);
        assert!(
            report["changes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|change| { change["path"] == destination && change["outcome"] == "blocked" }),
            "{report}"
        );
        assert!(moved.is_symlink(), "preserve {destination}");
    }
}

#[test]
fn worktree_sync_projects_sets_and_resolves_live_membership_in_each_checkout() {
    let fixture = Fixture::new();
    let worktree_root = tempfile::tempdir().unwrap();
    let worktree = worktree_root.path().join("topic");
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.test",
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "Initial"
            ])
            .current_dir(fixture.repo.path())
            .status()
            .unwrap()
            .success()
    );
    fixture.create("development", &["local/library:tdd"]);
    fixture.command(&["target", "skillset", "enable", "development"], 0);
    assert!(
        Command::new("git")
            .args(["worktree", "add", "--quiet", "-b", "topic"])
            .arg(&worktree)
            .current_dir(fixture.repo.path())
            .status()
            .unwrap()
            .success()
    );
    fixture.command(&["sync", "worktree", worktree.to_str().unwrap()], 0);
    assert!(entry(&worktree, "tdd").is_symlink());
    fixture.command(
        &[
            "library",
            "skillset",
            "edit",
            "development",
            "--remove",
            "local/library:tdd",
            "--add",
            "local/library:spec",
        ],
        0,
    );
    fixture.command(&["sync", "worktree", worktree.to_str().unwrap()], 0);
    assert!(entry(&worktree, "spec").is_symlink());
    assert!(!entry(&worktree, "tdd").exists());
    assert!(entry(fixture.repo.path(), "tdd").is_symlink());
    assert!(!entry(fixture.repo.path(), "spec").exists());
}

#[test]
fn cross_source_skillset_toggles_independently_in_two_directories() {
    let fixture = Fixture::new();
    let home = fixture.home.path();
    for (source, name) in [("openspec", "propose"), ("engineering", "review")] {
        let skill = home.join(source).join("tools").join(name);
        fs::create_dir_all(&skill).unwrap();
        fs::write(
            skill.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: Example\n---\n"),
        )
        .unwrap();
    }
    fs::write(
        home.join(".skillator/library.yaml"),
        "version: 1\nlocations:\n  - path: '~/.skillator/library'\n  - path: '~/openspec'\n  - path: '~/engineering'\n",
    ).unwrap();
    let id = fixture.create(
        "development",
        &[
            "local/library:tdd",
            "local/openspec:tools/propose",
            "local/engineering:tools/review",
        ],
    );
    let root = fixture.repo.path();
    fs::create_dir(root.join(".agents")).unwrap();
    fs::write(
        root.join(".agents/skillator.yaml"),
        "version: 1\nagents:\n  path: '.agents/skills'\n  skills: {}\nclaude:\n  path: '.claude/skills'\n  skills: {}\n",
    ).unwrap();
    let toggle = |action, directory| {
        fixture.command(
            &[
                "target",
                "skillset",
                action,
                &format!("id:{id}"),
                "--directory",
                directory,
            ],
            0,
        );
    };
    toggle("enable", "claude");
    assert_directory_members(root, false, true);
    toggle("enable", "agents");
    assert_directory_members(root, true, true);
    toggle("disable", "claude");
    assert_directory_members(root, true, false);
    fixture.command(&["sync", "target", "--check"], 0);
}

fn assert_directory_members(root: &Path, agents: bool, claude: bool) {
    for (directory, enabled) in [(".agents/skills", agents), (".claude/skills", claude)] {
        for member in ["tdd", "propose", "review"] {
            let path = root.join(directory).join(member);
            if enabled {
                assert!(
                    path.is_symlink() && path.join("SKILL.md").is_file(),
                    "{path:?}"
                );
            } else {
                assert!(
                    path.symlink_metadata()
                        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound),
                    "{path:?}"
                );
            }
        }
    }
}
