//! CLI arguments and output for Library and scoped Skillsets.

use super::*;
use crate::app::{CatalogEdit, ScopeSkillsetEdit, SkillsetList, SkillsetWorkflow};

#[derive(Debug, Subcommand)]
pub(super) enum LibrarySkillsetCommand {
    /// List definitions and member availability.
    List(OutputArgs),
    /// Inspect one definition by name or id:<identifier>.
    Show {
        selector: String,
        #[command(flatten)]
        output: OutputArgs,
    },
    /// Save a named group of Library skills.
    Create {
        name: String,
        /// Member in source-key:relative-path form. Repeat for each Skill.
        #[arg(long = "skill", value_name = "SELECTOR")]
        members: Vec<String>,
        #[command(flatten)]
        output: MutationOutputArgs,
    },
    /// Rename a definition or change its membership.
    Edit {
        selector: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, value_name = "SELECTOR")]
        add: Vec<String>,
        #[arg(long, value_name = "SELECTOR")]
        remove: Vec<String>,
        #[command(flatten)]
        output: MutationOutputArgs,
    },
    /// Delete a definition from the catalog.
    Delete {
        selector: String,
        #[command(flatten)]
        output: MutationOutputArgs,
    },
}

#[derive(Debug, clap::Args)]
pub(super) struct ToggleArgs {
    #[arg(value_name = "SKILLSET")]
    selector: String,
    #[arg(long)]
    directory: Option<String>,
    #[command(flatten)]
    output: GuardedMutationOutputArgs,
}

#[derive(Debug, clap::Args)]
pub(super) struct TargetToggleArgs {
    #[command(flatten)]
    selection: ToggleArgs,
    #[arg(value_name = "REPOSITORY")]
    repository: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub(super) enum TargetSkillsetCommand {
    /// List available and selected Skillsets for the repository.
    List(TargetListArgs),
    /// Enable a Skillset in one Skill Directory.
    Enable(TargetToggleArgs),
    /// Disable a selected Skillset by name or id:<identifier>.
    Disable(TargetToggleArgs),
}

#[derive(Debug, Subcommand)]
pub(super) enum UserSkillsetCommand {
    /// List available and selected Skillsets for User Scope.
    List(OutputArgs),
    /// Enable a Skillset in one User Skill Directory.
    Enable(ToggleArgs),
    /// Disable a selected Skillset by name or id:<identifier>.
    Disable(ToggleArgs),
}

pub(super) fn run_library(paths: &AppPaths, command: LibrarySkillsetCommand) -> ExitCode {
    let (edit, output) = match command {
        LibrarySkillsetCommand::List(output) => {
            return run_list(&output, || SkillsetWorkflow::inspect(paths, None, None));
        }
        LibrarySkillsetCommand::Show { selector, output } => {
            return run_list(&output, || {
                SkillsetWorkflow::inspect(paths, None, Some(&selector))
            });
        }
        LibrarySkillsetCommand::Create {
            name,
            members,
            output,
        } => (CatalogEdit::Create { name, members }, output),
        LibrarySkillsetCommand::Edit {
            selector,
            name,
            add,
            remove,
            output,
        } => (
            CatalogEdit::Update {
                selector,
                name,
                add,
                remove,
            },
            output,
        ),
        LibrarySkillsetCommand::Delete { selector, output } => {
            (CatalogEdit::Delete { selector }, output)
        }
    };
    if let Err(code) = validate_output(&output.output) {
        return code;
    }
    finish_report(
        SkillsetWorkflow::edit(paths, edit, mutation_mode(output.check, false)),
        &output.output,
    )
}

pub(super) fn run_target(paths: &AppPaths, command: TargetSkillsetCommand) -> ExitCode {
    let (arguments, enable) = match command {
        TargetSkillsetCommand::List(arguments) => {
            return run_list(&arguments.output, || {
                let session = TargetWorkflow::load(
                    arguments.repository.unwrap_or_else(|| PathBuf::from(".")),
                )?;
                SkillsetWorkflow::inspect(paths, Some((&session.target, &session.config)), None)
            });
        }
        TargetSkillsetCommand::Enable(arguments) => (arguments, true),
        TargetSkillsetCommand::Disable(arguments) => (arguments, false),
    };
    let repository = arguments.repository.unwrap_or_else(|| PathBuf::from("."));
    run_toggle(arguments.selection, |selector, directory, mode| {
        TargetWorkflow::mutate_skillset(
            paths,
            &repository,
            ScopeSkillsetEdit {
                selector,
                directory,
                enable,
            },
            mode,
        )
    })
}

pub(super) fn run_user(paths: &AppPaths, command: UserSkillsetCommand) -> ExitCode {
    let (arguments, enable) = match command {
        UserSkillsetCommand::List(output) => {
            return run_list(&output, || {
                let session = UserScopeWorkflow::load(paths)?;
                SkillsetWorkflow::inspect(paths, Some((&session.target, &session.config)), None)
            });
        }
        UserSkillsetCommand::Enable(arguments) => (arguments, true),
        UserSkillsetCommand::Disable(arguments) => (arguments, false),
    };
    run_toggle(arguments, |selector, directory, mode| {
        UserScopeWorkflow::mutate_skillset(
            paths,
            ScopeSkillsetEdit {
                selector,
                directory,
                enable,
            },
            mode,
        )
    })
}

fn run_toggle(
    arguments: ToggleArgs,
    workflow: impl FnOnce(
        &str,
        Option<&str>,
        SyncMode,
    ) -> Result<CommandReport, crate::app::WorkflowError>,
) -> ExitCode {
    if let Err(code) = validate_output(&arguments.output.output) {
        return code;
    }
    finish_report(
        workflow(
            &arguments.selector,
            arguments.directory.as_deref(),
            mutation_mode(arguments.output.check, arguments.output.force),
        ),
        &arguments.output.output,
    )
}

fn run_list(
    output: &OutputArgs,
    inspect: impl FnOnce() -> Result<SkillsetList, crate::app::WorkflowError>,
) -> ExitCode {
    if let Err(code) = validate_output(output) {
        return code;
    }
    let report = match inspect() {
        Ok(report) => report,
        Err(error) => return diagnostic(error.exit_status(), &error.to_string()),
    };
    let rendered = match output.format {
        OutputFormat::Json => render_json(&report),
        OutputFormat::Yaml => render_serialized_yaml(&report),
        OutputFormat::Text => Ok(render_list_text(&report)),
    };
    write_rendered(rendered, 0)
}

fn render_list_text(report: &SkillsetList) -> String {
    let mut text = String::new();
    if report.read_only {
        text.push_str("Read-only follower catalog\n");
    }
    for set in &report.skillsets {
        append_definition(set, &mut text);
    }
    text
}

fn append_definition(set: &crate::app::SkillsetListEntry, text: &mut String) {
    let name = set.name.as_deref().unwrap_or("Unavailable Skillset");
    let status = if set.available {
        "available"
    } else {
        "unavailable"
    };
    text.push_str(&format!("{name}\tid:{}\t{status}\n", set.id));
    if !set.enabled_in.is_empty() {
        text.push_str(&format!("  Enabled in {}\n", set.enabled_in.join(", ")));
    }
    for member in &set.members {
        let status = if member.available {
            ""
        } else {
            " (unavailable)"
        };
        text.push_str(&format!(
            "  {}:{}{status}\n",
            member.skill.source(),
            member.skill.path()
        ));
    }
}
