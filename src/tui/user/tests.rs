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
