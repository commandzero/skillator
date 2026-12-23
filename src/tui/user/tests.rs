use super::*;
use crate::app::{CatalogEdit, ScopeSkillsetEdit, SkillsetWorkflow, SyncMode};
use crate::tui::model::CheckState;
use crate::tui::target::load_target_data;

#[test]
fn repository_inherits_recorded_user_skillset_members_without_materializations() {
    let home = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(home.path().to_owned());
    let library = home.path().join(".skillator/library");
    write_skill(&library, "alpha");
    write_skill(&library, "beta");
    let repository = home.path().join("target");
    let git = std::process::Command::new("git")
        .args(["init", "--quiet"])
        .arg(&repository)
        .status()
        .unwrap();
    assert!(git.success());
    let mode = SyncMode::Apply { force: false };
    let edit = |edit| SkillsetWorkflow::edit(&paths, edit, mode).unwrap();
    edit(CatalogEdit::Create {
        name: "development".to_owned(),
        members: vec!["local/library:alpha".to_owned()],
    });
    assert_eq!(
        UserScopeWorkflow::mutate_skillset(
            &paths,
            ScopeSkillsetEdit {
                selector: "development",
                directory: None,
                enable: true,
            },
            mode,
        )
        .unwrap()
        .exit_status,
        0
    );
    edit(CatalogEdit::Update {
        selector: "development".to_owned(),
        name: None,
        add: vec!["local/library:beta".to_owned()],
        remove: vec![],
    });

    let inherited = || {
        let target = load_target_data(&paths, &repository).unwrap();
        target
            .state
            .tabs
            .into_iter()
            .filter(|tab| tab.scope == TargetTabScope::Repository)
            .flat_map(|tab| tab.rows)
            .filter(|row| row.is_skill() && row.check == Some(CheckState::User))
            .map(|row| (row.name, row.available))
            .collect::<Vec<_>>()
    };
    std::fs::remove_file(home.path().join(".agents/skills/alpha")).unwrap();
    assert_eq!(inherited(), vec![("alpha".to_owned(), true)]);
    std::fs::remove_dir_all(library.join("beta")).unwrap();
    assert_eq!(
        UserScopeWorkflow::sync(&paths, mode).unwrap().exit_status,
        1
    );
    assert_eq!(
        inherited(),
        vec![("alpha".to_owned(), true), ("beta".to_owned(), false)]
    );
}

fn write_skill(location: &std::path::Path, name: &str) {
    let skill = location.join(name);
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: Example\n---\n"),
    )
    .unwrap();
}

#[test]
fn skillset_only_selections_round_trip_in_user_and_repo_without_becoming_individual() {
    let home = tempfile::tempdir().unwrap();
    let paths = AppPaths::new(home.path().to_owned());
    let repo = home.path().join("repo");
    assert!(
        std::process::Command::new("git")
            .args(["init", "--quiet"])
            .arg(&repo)
            .status()
            .unwrap()
            .success()
    );
    write_skill(&home.path().join(".skillator/library"), "alpha");
    SkillsetWorkflow::edit(
        &paths,
        CatalogEdit::Create {
            name: "development".to_owned(),
            members: vec!["local/library:alpha".to_owned()],
        },
        SyncMode::Apply { force: false },
    )
    .unwrap();

    for scope in [TargetTabScope::User, TargetTabScope::Repository] {
        save_group(&paths, &repo, scope, true);
        let state = load_target_data(&paths, &repo).unwrap().state;
        let saved = target::scope_config(&state.tabs, scope).unwrap();
        assert!(saved.has_skillsets());
        assert!(saved.enablements().is_empty());
        let plan = target::prepare_scope_save(&paths, &state, &state.tabs, scope).unwrap();
        assert!(plan.plan().items().is_empty(), "{:?}", plan.plan());
        assert_eq!(plan.commit(&paths).unwrap().exit_status, 0);
    }

    save_group(&paths, &repo, TargetTabScope::Repository, false);
    assert!(!repo.join(".agents/skills/alpha").exists());
    assert!(home.path().join(".agents/skills/alpha/SKILL.md").is_file());
    save_group(&paths, &repo, TargetTabScope::User, false);
    assert!(!home.path().join(".agents/skills/alpha").exists());
}

fn save_group(paths: &AppPaths, repo: &std::path::Path, scope: TargetTabScope, enable: bool) {
    use crate::tui::model::{Action, Model, RowKind, Workspace};
    use crate::tui::reducer::reduce;

    let mut state = load_target_data(paths, repo).unwrap().state;
    let tab = state
        .tabs
        .iter_mut()
        .find(|tab| tab.scope == scope)
        .unwrap();
    let mut model = Model::new(Workspace::Target, tab.rows.clone());
    model.selected = model
        .rows
        .iter()
        .position(|row| row.kind == RowKind::Skillset)
        .unwrap();
    reduce(&mut model, Action::Toggle);
    model.selected = model.rows.iter().position(Row::is_skill).unwrap();
    let member = &model.rows[model.selected];
    if enable {
        assert_eq!(member.check, Some(CheckState::Unchecked));
        assert_eq!(member.via_skillsets, ["development"]);
        reduce(&mut model, Action::SwitchMode);
    } else if scope == TargetTabScope::Repository {
        assert_eq!(member.check, Some(CheckState::User));
    }
    tab.rows = model.rows;
    let plan = target::prepare_scope_save(paths, &state, &state.tabs, scope).unwrap();
    let report = plan.commit(paths).unwrap();
    assert_eq!(report.exit_status, 0, "{report:?}");
    if enable {
        let root = if scope == TargetTabScope::User {
            paths.home()
        } else {
            repo
        };
        let entry = root.join(".agents/skills/alpha");
        assert!(entry.is_dir() && !entry.is_symlink());
    }
}
