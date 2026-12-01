//! Command-line parsing, dispatch, and report rendering.

mod skillsets;
use skillsets::{LibrarySkillsetCommand, TargetSkillsetCommand, UserSkillsetCommand};

use crate::app::{
    AppPaths, CommandReport, LibraryInventoryReport, LibraryLocationsReport, LibraryWorkflow,
    ReportStatus, ScopeEnablementsReport, SkillSelector, SyncMode, SyncWorkflow,
    TargetRegistryReport, TargetRegistryWorkflow, TargetWorkflow, UserScopeWorkflow,
    WorktreeSyncWorkflow,
};
use crate::domain::MaterializationKind;
use crate::git::GitRepository;
use crate::hooks::{HookReport, HookState, HookWorkflow};
use clap::{CommandFactory, Parser, Subcommand, ValueEnum, error::ErrorKind};
use crossterm::style::Stylize;
use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "skillator",
    version,
    about = "Manage agent skills in your library, user account, and Git repositories",
    after_help = "Examples:\n  skillator\n  skillator library\n  skillator init\n  skillator sync\n  skillator sync target --check --format=json\n  skillator hook install"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
    #[arg(value_name = "DIRECTORY")]
    directory: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Choose which skills are available in your library.
    Library {
        #[command(subcommand)]
        command: Option<LibraryCommand>,
    },
    /// Create .agents/skillator.yaml with no skills enabled.
    Init(InitArgs),
    /// Link, copy, or remove skills in a Git repository.
    Target {
        #[command(subcommand)]
        command: TargetCommand,
    },
    /// Inspect or clean registered Target worktrees.
    Targets {
        #[command(subcommand)]
        command: TargetsCommand,
    },
    /// Link, copy, or remove skills for the current user.
    User {
        #[command(subcommand)]
        command: UserCommand,
    },
    /// Install or inspect the optional Git worktree sync hook.
    Hook {
        #[command(subcommand)]
        command: HookCommand,
    },
    /// Update installed skills to match saved configuration.
    ///
    /// With no subcommand, Skillator uses worktree sync in a linked worktree
    /// and target sync everywhere else.
    Sync(SyncCommandArgs),
}

#[derive(Debug, Subcommand)]
enum LibraryCommand {
    /// Manage named groups of Library skills.
    #[command(subcommand)]
    Skillset(LibrarySkillsetCommand),
    /// Push leader skills to followers, or pull from this follower's leader.
    #[command(
        long_about = "Deliver the leader's current skills using rsync over SSH. On the leader, push to configured followers; on a follower, pull from its configured leader. Leader content replaces follower edits and removes stale files only inside ~/.skillator/library/replica. User selections and materializations stay host-local."
    )]
    Rsync(RsyncArgs),
    /// Add a directory of skills to the Library.
    Add {
        location: String,
        #[arg(long)]
        allow_overlap: bool,
        #[command(flatten)]
        output: MutationOutputArgs,
    },
    /// Remove a directory from the Library without deleting it.
    Remove {
        location: String,
        #[command(flatten)]
        output: MutationOutputArgs,
    },
    /// Remove registered directories that no longer exist.
    Prune(MutationOutputArgs),
    /// Fast-forward clean Library repositories; skip submodules and preserve copies.
    Update(LibraryUpdateArgs),
    /// List directories registered with the Library.
    Locations(OutputArgs),
    /// List available skills, optionally filtered by source.
    List {
        filter: Option<String>,
        #[command(flatten)]
        output: OutputArgs,
    },
}

#[derive(Debug, clap::Args)]
struct LibraryUpdateArgs {
    /// Limit each pull, including transports and hooks, to this many seconds.
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range(1..))]
    timeout: u32,
    #[command(flatten)]
    output: MutationOutputArgs,
}

#[derive(Debug, Subcommand)]
enum TargetCommand {
    /// Toggle Skillsets in a repository Skill Directory.
    #[command(subcommand)]
    Skillset(TargetSkillsetCommand),
    /// List saved skills and their observed state.
    List(TargetListArgs),
    /// Link one Library skill into a Git repository.
    Link(TargetMutationArgs),
    /// Copy one Library skill into a Git repository.
    Copy(TargetMutationArgs),
    /// Remove one managed skill from a Git repository.
    Remove(TargetMutationArgs),
}

#[derive(Debug, clap::Args)]
struct InitArgs {
    #[arg(value_name = "DIRECTORY")]
    directory: Option<PathBuf>,
    #[command(flatten)]
    output: MutationOutputArgs,
}

#[derive(Debug, Subcommand)]
enum UserCommand {
    /// Toggle Skillsets in a User Skill Directory.
    #[command(subcommand)]
    Skillset(UserSkillsetCommand),
    /// List saved user skills and their observed state.
    List(OutputArgs),
    /// Link one Library skill for the current user.
    Link(UserMutationArgs),
    /// Copy one Library skill for the current user.
    Copy(UserMutationArgs),
    /// Remove one managed skill for the current user.
    Remove(UserMutationArgs),
}

#[derive(Debug, Subcommand)]
enum HookCommand {
    /// Install the repository-local post-checkout hook.
    Install(HookInstallArgs),
    /// Inspect the repository-local post-checkout hook.
    Status(HookStatusArgs),
    /// Remove an unchanged Skillator-managed post-checkout hook.
    Uninstall(HookUninstallArgs),
}

#[derive(Debug, clap::Args)]
struct HookInstallArgs {
    #[arg(value_name = "REPOSITORY")]
    repository: Option<PathBuf>,
    #[command(flatten)]
    output: GuardedMutationOutputArgs,
}

#[derive(Debug, clap::Args)]
struct HookStatusArgs {
    #[arg(value_name = "REPOSITORY")]
    repository: Option<PathBuf>,
    #[command(flatten)]
    output: OutputArgs,
}

#[derive(Debug, clap::Args)]
struct HookUninstallArgs {
    #[arg(value_name = "REPOSITORY")]
    repository: Option<PathBuf>,
    #[command(flatten)]
    output: MutationOutputArgs,
}

#[derive(Debug, Subcommand)]
enum TargetsCommand {
    /// List registered Target worktrees and their status.
    List(OutputArgs),
    /// Forget one Target without deleting its worktree or skills.
    Remove {
        directory: PathBuf,
        #[command(flatten)]
        output: MutationOutputArgs,
    },
    /// Forget registered Targets that are no longer configured worktrees.
    Prune(MutationOutputArgs),
}

#[derive(Debug, clap::Args)]
struct TargetListArgs {
    #[arg(value_name = "REPOSITORY")]
    repository: Option<PathBuf>,
    #[command(flatten)]
    output: OutputArgs,
}

#[derive(Debug, clap::Args)]
struct TargetMutationArgs {
    #[arg(value_name = "SOURCE:SKILL")]
    selector: String,
    #[arg(long)]
    directory: Option<String>,
    #[arg(value_name = "REPOSITORY")]
    repository: Option<PathBuf>,
    #[command(flatten)]
    output: GuardedMutationOutputArgs,
}

#[derive(Debug, clap::Args)]
struct UserMutationArgs {
    #[arg(value_name = "SOURCE:SKILL")]
    selector: String,
    #[command(flatten)]
    output: GuardedMutationOutputArgs,
}

#[derive(Debug, clap::Args)]
struct OutputArgs {
    /// Choose text, JSON, or YAML output.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
    /// Choose when to use color in text output.
    #[arg(long, value_enum)]
    color: Option<ColorPolicy>,
}

#[derive(Debug, clap::Args)]
struct RsyncArgs {
    /// On the leader, select follower aliases. Defaults to all configured followers.
    #[arg(long, value_name = "ALIAS,...")]
    hosts: Option<String>,
    /// Preview delivery without changing the follower replica.
    #[arg(long)]
    check: bool,
    #[arg(long, hide = true, conflicts_with_all = ["hosts", "check", "format", "color"])]
    prepare_export: bool,
    #[command(flatten)]
    output: OutputArgs,
}

#[derive(Debug, clap::Args)]
struct MutationOutputArgs {
    /// Show what would change without writing files.
    #[arg(long)]
    check: bool,
    #[command(flatten)]
    output: OutputArgs,
}

#[derive(Debug, clap::Args)]
struct GuardedMutationOutputArgs {
    /// Show what would change without writing files.
    #[arg(long, conflicts_with = "force")]
    check: bool,
    /// Allow replacing or removing existing files. Review with --check first.
    #[arg(long)]
    force: bool,
    #[command(flatten)]
    output: OutputArgs,
}

#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
struct SyncCommandArgs {
    #[command(subcommand)]
    command: Option<SyncCommand>,
    #[command(flatten)]
    output: SyncOutputArgs,
}

#[derive(Debug, Subcommand)]
enum SyncCommand {
    /// Synchronize saved User Scope selections.
    User(SyncOutputArgs),
    /// Update skills from this checkout's Target configuration.
    Target(SyncArgs),
    /// Copy Target configuration from the primary worktree, then update skills.
    Worktree(SyncArgs),
}

#[derive(Debug, clap::Args)]
struct SyncArgs {
    #[arg(value_name = "DIRECTORY")]
    directory: Option<PathBuf>,
    #[command(flatten)]
    output: SyncOutputArgs,
}

#[derive(Debug, clap::Args)]
struct SyncOutputArgs {
    /// Show what would change without writing files.
    #[arg(long, conflicts_with = "force")]
    check: bool,
    /// Allow replacing or removing existing files. Review with --check first.
    #[arg(long)]
    force: bool,
    /// Choose text, JSON, or YAML output.
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
    /// Choose when to use color in text output.
    #[arg(long, value_enum)]
    color: Option<ColorPolicy>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
    Yaml,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorPolicy {
    Auto,
    Always,
    Never,
}

pub fn run() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let code = error.exit_code() as u8;
            let _ = error.print();
            return ExitCode::from(code);
        }
    };
    if cli.command.is_some()
        && let Some(directory) = cli.directory.as_ref()
    {
        let mut command = Cli::command();
        let error = command.error(
            ErrorKind::UnknownArgument,
            format!(
                "unexpected directory before command: {}",
                directory.display()
            ),
        );
        let code = error.exit_code() as u8;
        let _ = error.print();
        return ExitCode::from(code);
    }
    run_cli(cli)
}

fn run_cli(cli: Cli) -> ExitCode {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return diagnostic(
            5,
            "HOME is not set; cannot locate ~/.skillator/library.yaml",
        );
    };
    let paths = AppPaths::new(home);
    match cli.command {
        Some(Commands::Init(arguments)) => run_init(&paths, arguments),
        Some(Commands::Sync(arguments)) => run_sync_command(&paths, arguments),
        Some(Commands::Library { command: None }) => {
            if !interactive_terminal() {
                return diagnostic(3, "skillator library requires an interactive terminal");
            }
            match crate::tui::library::run(&paths) {
                Ok(status) => ExitCode::from(status),
                Err(error) => diagnostic(error.exit_status(), &error.to_string()),
            }
        }
        Some(Commands::Library {
            command: Some(command),
        }) => run_library_command(&paths, command),
        Some(Commands::Target { command }) => run_target_command(&paths, command),
        Some(Commands::Targets { command }) => run_targets_command(&paths, command),
        Some(Commands::User { command }) => run_user_command(&paths, command),
        Some(Commands::Hook { command }) => run_hook_command(command),
        None => {
            if !interactive_terminal() {
                return diagnostic(
                    3,
                    "Open skillator in an interactive terminal, or use `skillator sync`",
                );
            }
            let directory = cli.directory.unwrap_or_else(|| PathBuf::from("."));
            match crate::tui::run_target(&paths, &directory) {
                Ok(status) => ExitCode::from(status),
                Err(error) => diagnostic(error.exit_status(), &error.to_string()),
            }
        }
    }
}

fn mutation_mode(check: bool, force: bool) -> SyncMode {
    if check {
        SyncMode::Check
    } else {
        SyncMode::Apply { force }
    }
}

fn validate_output(output: &OutputArgs) -> Result<(), ExitCode> {
    if output.format != OutputFormat::Text && output.color.is_some() {
        let mut command = Cli::command();
        let error = command.error(
            ErrorKind::ArgumentConflict,
            "--color cannot be used with --format=json or --format=yaml",
        );
        let _ = error.print();
        return Err(ExitCode::from(2));
    }
    Ok(())
}

fn run_library_command(paths: &AppPaths, command: LibraryCommand) -> ExitCode {
    match command {
        LibraryCommand::Skillset(command) => skillsets::run_library(paths, command),
        LibraryCommand::Rsync(arguments) => run_library_rsync(paths, arguments),
        LibraryCommand::Update(arguments) => run_library_update(paths, arguments),
        LibraryCommand::Add {
            location,
            allow_overlap,
            output,
        } => {
            if let Err(code) = validate_output(&output.output) {
                return code;
            }
            finish_report(
                LibraryWorkflow::add_location(
                    paths,
                    location,
                    allow_overlap,
                    mutation_mode(output.check, false),
                ),
                &output.output,
            )
        }
        LibraryCommand::Remove { location, output } => {
            if let Err(code) = validate_output(&output.output) {
                return code;
            }
            finish_report(
                LibraryWorkflow::remove_location(
                    paths,
                    &location,
                    mutation_mode(output.check, false),
                ),
                &output.output,
            )
        }
        LibraryCommand::Prune(output) => {
            if let Err(code) = validate_output(&output.output) {
                return code;
            }
            finish_report(
                LibraryWorkflow::prune_locations(paths, mutation_mode(output.check, false)),
                &output.output,
            )
        }
        LibraryCommand::Locations(output) => {
            if let Err(code) = validate_output(&output) {
                return code;
            }
            match LibraryWorkflow::locations(paths) {
                Ok(report) => render_locations(report, &output),
                Err(error) => diagnostic(error.exit_status(), &error.to_string()),
            }
        }
        LibraryCommand::List { filter, output } => {
            if let Err(code) = validate_output(&output) {
                return code;
            }
            match LibraryWorkflow::inventory(paths, filter.as_deref()) {
                Ok(report) => render_inventory(report, &output),
                Err(error) => diagnostic(error.exit_status(), &error.to_string()),
            }
        }
    }
}

fn run_library_rsync(paths: &AppPaths, arguments: RsyncArgs) -> ExitCode {
    if arguments.prepare_export {
        let mut stdout = std::io::stdout().lock();
        return match crate::remote::prepare_export(paths, &mut stdout) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => diagnostic(error.code, &error.to_string()),
        };
    }
    if let Err(code) = validate_output(&arguments.output) {
        return code;
    }
    let options = crate::remote::Options {
        hosts: arguments.hosts,
        check: arguments.check,
    };
    match crate::remote::run(paths, options) {
        Ok(report) => {
            let rendered = match arguments.output.format {
                OutputFormat::Text => Ok(report.text_with_color(color_enabled(
                    arguments.output.color.unwrap_or(ColorPolicy::Auto),
                ))),
                OutputFormat::Json => render_json(&report),
                OutputFormat::Yaml => render_serialized_yaml(&report),
            };
            write_rendered(rendered, report.exit_status)
        }
        Err(error) => diagnostic(error.code, &error.to_string()),
    }
}

fn run_library_update(paths: &AppPaths, arguments: LibraryUpdateArgs) -> ExitCode {
    if let Err(code) = validate_output(&arguments.output.output) {
        return code;
    }
    finish_report(
        crate::library_update::run(
            paths,
            arguments.output.check,
            std::time::Duration::from_secs(u64::from(arguments.timeout)),
        ),
        &arguments.output.output,
    )
}

fn run_target_command(paths: &AppPaths, command: TargetCommand) -> ExitCode {
    match command {
        TargetCommand::Skillset(command) => skillsets::run_target(paths, command),
        TargetCommand::List(arguments) => {
            if let Err(code) = validate_output(&arguments.output) {
                return code;
            }
            match TargetWorkflow::inspect(
                paths,
                arguments.repository.unwrap_or_else(|| PathBuf::from(".")),
            ) {
                Ok(report) => render_scope_enablements(report, &arguments.output),
                Err(error) => diagnostic(error.exit_status(), &error.to_string()),
            }
        }
        TargetCommand::Link(arguments) => {
            run_target_mutation(paths, arguments, Some(MaterializationKind::Linked))
        }
        TargetCommand::Copy(arguments) => {
            run_target_mutation(paths, arguments, Some(MaterializationKind::Copied))
        }
        TargetCommand::Remove(arguments) => run_target_mutation(paths, arguments, None),
    }
}

fn run_targets_command(paths: &AppPaths, command: TargetsCommand) -> ExitCode {
    match command {
        TargetsCommand::List(output) => {
            if let Err(code) = validate_output(&output) {
                return code;
            }
            match TargetRegistryWorkflow::list(paths) {
                Ok(report) => render_target_registry(report, &output),
                Err(error) => diagnostic(error.exit_status(), &error.to_string()),
            }
        }
        TargetsCommand::Remove { directory, output } => {
            if let Err(code) = validate_output(&output.output) {
                return code;
            }
            finish_report(
                TargetRegistryWorkflow::remove(
                    paths,
                    &directory,
                    mutation_mode(output.check, false),
                ),
                &output.output,
            )
        }
        TargetsCommand::Prune(output) => {
            if let Err(code) = validate_output(&output.output) {
                return code;
            }
            finish_report(
                TargetRegistryWorkflow::prune(paths, mutation_mode(output.check, false)),
                &output.output,
            )
        }
    }
}

fn run_init(paths: &AppPaths, arguments: InitArgs) -> ExitCode {
    if let Err(code) = validate_output(&arguments.output.output) {
        return code;
    }
    finish_report(
        TargetWorkflow::init(
            paths,
            arguments.directory.unwrap_or_else(|| PathBuf::from(".")),
            mutation_mode(arguments.output.check, false),
        ),
        &arguments.output.output,
    )
}

fn run_target_mutation(
    paths: &AppPaths,
    arguments: TargetMutationArgs,
    materialization: Option<MaterializationKind>,
) -> ExitCode {
    if let Err(code) = validate_output(&arguments.output.output) {
        return code;
    }
    let selector = match SkillSelector::parse(&arguments.selector) {
        Ok(selector) => selector,
        Err(error) => return diagnostic(error.exit_status(), &error.to_string()),
    };
    finish_report(
        TargetWorkflow::mutate_enablement(
            paths,
            arguments.repository.unwrap_or_else(|| PathBuf::from(".")),
            &selector,
            arguments.directory.as_deref(),
            materialization,
            mutation_mode(arguments.output.check, arguments.output.force),
        ),
        &arguments.output.output,
    )
}

fn run_user_command(paths: &AppPaths, command: UserCommand) -> ExitCode {
    if let UserCommand::List(output) = command {
        if let Err(code) = validate_output(&output) {
            return code;
        }
        return match UserScopeWorkflow::inspect(paths) {
            Ok(report) => render_scope_enablements(report, &output),
            Err(error) => diagnostic(error.exit_status(), &error.to_string()),
        };
    }
    let (arguments, materialization) = match command {
        UserCommand::Skillset(command) => return skillsets::run_user(paths, command),
        UserCommand::List(_) => unreachable!("handled above"),
        UserCommand::Link(arguments) => (arguments, Some(MaterializationKind::Linked)),
        UserCommand::Copy(arguments) => (arguments, Some(MaterializationKind::Copied)),
        UserCommand::Remove(arguments) => (arguments, None),
    };
    if let Err(code) = validate_output(&arguments.output.output) {
        return code;
    }
    let selector = match SkillSelector::parse(&arguments.selector) {
        Ok(selector) => selector,
        Err(error) => return diagnostic(error.exit_status(), &error.to_string()),
    };
    finish_report(
        UserScopeWorkflow::mutate_enablement(
            paths,
            &selector,
            materialization,
            mutation_mode(arguments.output.check, arguments.output.force),
        ),
        &arguments.output.output,
    )
}

fn run_hook_command(command: HookCommand) -> ExitCode {
    match command {
        HookCommand::Install(arguments) => {
            if let Err(code) = validate_output(&arguments.output.output) {
                return code;
            }
            finish_hook_report(
                HookWorkflow::install(
                    arguments.repository.unwrap_or_else(|| PathBuf::from(".")),
                    mutation_mode(arguments.output.check, arguments.output.force),
                ),
                &arguments.output.output,
            )
        }
        HookCommand::Status(arguments) => {
            if let Err(code) = validate_output(&arguments.output) {
                return code;
            }
            match HookWorkflow::status(arguments.repository.unwrap_or_else(|| PathBuf::from("."))) {
                Ok(report) => render_hook_report(report, &arguments.output),
                Err(error) => diagnostic(error.exit_status(), &error.to_string()),
            }
        }
        HookCommand::Uninstall(arguments) => {
            if let Err(code) = validate_output(&arguments.output.output) {
                return code;
            }
            finish_hook_report(
                HookWorkflow::uninstall(
                    arguments.repository.unwrap_or_else(|| PathBuf::from(".")),
                    mutation_mode(arguments.output.check, false),
                ),
                &arguments.output.output,
            )
        }
    }
}

fn finish_hook_report(
    report: Result<HookReport, crate::hooks::HookError>,
    output: &OutputArgs,
) -> ExitCode {
    match report {
        Ok(report) => render_hook_report(report, output),
        Err(error) => diagnostic(error.exit_status(), &error.to_string()),
    }
}

fn render_hook_report(report: HookReport, arguments: &OutputArgs) -> ExitCode {
    let rendered = match arguments.format {
        OutputFormat::Text => {
            let mut text = format!("{}\t{}\n", hook_state_name(report.state), report.hook_path);
            for change in &report.changes {
                text.push_str(&format!(
                    "{}\t{}\t{}\n",
                    hook_outcome_name(change.outcome),
                    change.path,
                    change.action
                ));
            }
            for diagnostic in &report.diagnostics {
                text.push_str(&format!(
                    "{}\t{}\n",
                    diagnostic.severity, diagnostic.message
                ));
            }
            Ok(text)
        }
        OutputFormat::Json => render_json(&report),
        OutputFormat::Yaml => render_serialized_yaml(&report),
    };
    write_rendered(rendered, report.exit_status)
}

fn hook_state_name(state: HookState) -> &'static str {
    match state {
        HookState::Absent => "absent",
        HookState::Installed => "installed",
        HookState::Modified => "modified",
        HookState::Conflict => "conflict",
        HookState::Blocked => "blocked",
    }
}

fn hook_outcome_name(outcome: crate::app::ReportOutcome) -> &'static str {
    match outcome {
        crate::app::ReportOutcome::Unchanged => "unchanged",
        crate::app::ReportOutcome::WouldApply => "would_apply",
        crate::app::ReportOutcome::WouldRequireForce => "would_require_force",
        crate::app::ReportOutcome::Applied => "applied",
        crate::app::ReportOutcome::NotAuthorized => "not_authorized",
        crate::app::ReportOutcome::Blocked => "blocked",
        crate::app::ReportOutcome::Failed => "failed",
        crate::app::ReportOutcome::RolledBack => "rolled_back",
        crate::app::ReportOutcome::RecoveryRequired => "recovery_required",
    }
}

fn finish_report(
    report: Result<CommandReport, crate::app::WorkflowError>,
    output: &OutputArgs,
) -> ExitCode {
    match report {
        Ok(report) => render_command_report(report, output),
        Err(error) => diagnostic(error.exit_status(), &error.to_string()),
    }
}

fn run_sync_command(paths: &AppPaths, arguments: SyncCommandArgs) -> ExitCode {
    match arguments.command {
        Some(SyncCommand::User(output)) => run_sync_workflow(
            paths,
            SyncArgs {
                directory: None,
                output,
            },
            |paths, _, mode| UserScopeWorkflow::sync(paths, mode),
        ),
        Some(SyncCommand::Target(arguments)) => run_target_sync(paths, arguments),
        Some(SyncCommand::Worktree(arguments)) => run_worktree_sync(paths, arguments),
        None => {
            let arguments = SyncArgs {
                directory: None,
                output: arguments.output,
            };
            if GitRepository::discover(std::path::Path::new("."))
                .and_then(|repository| repository.linked_worktree_pair())
                .is_ok()
            {
                run_worktree_sync(paths, arguments)
            } else {
                run_target_sync(paths, arguments)
            }
        }
    }
}

fn run_target_sync(paths: &AppPaths, arguments: SyncArgs) -> ExitCode {
    run_sync_workflow(paths, arguments, |paths, directory, mode| {
        SyncWorkflow::run(paths, directory, mode)
    })
}

fn run_worktree_sync(paths: &AppPaths, arguments: SyncArgs) -> ExitCode {
    run_sync_workflow(paths, arguments, |paths, directory, mode| {
        WorktreeSyncWorkflow::run(paths, directory, mode)
    })
}

fn run_sync_workflow(
    paths: &AppPaths,
    arguments: SyncArgs,
    workflow: fn(
        &AppPaths,
        &std::path::Path,
        SyncMode,
    ) -> Result<CommandReport, crate::app::WorkflowError>,
) -> ExitCode {
    if arguments.output.format != OutputFormat::Text && arguments.output.color.is_some() {
        let mut command = Cli::command();
        let error = command.error(
            ErrorKind::ArgumentConflict,
            "--color cannot be used with --format=json or --format=yaml",
        );
        let _ = error.print();
        return ExitCode::from(2);
    }
    let directory = arguments
        .directory
        .clone()
        .unwrap_or_else(|| PathBuf::from("."));
    let mode = if arguments.output.check {
        SyncMode::Check
    } else {
        SyncMode::Apply {
            force: arguments.output.force,
        }
    };
    let report = match workflow(paths, &directory, mode) {
        Ok(report) => report,
        Err(error) => return diagnostic(error.exit_status(), &error.to_string()),
    };
    render_report(arguments, report)
}

fn render_report(arguments: SyncArgs, report: CommandReport) -> ExitCode {
    render_command_report(
        report,
        &OutputArgs {
            format: arguments.output.format,
            color: arguments.output.color,
        },
    )
}

fn render_command_report(report: CommandReport, arguments: &OutputArgs) -> ExitCode {
    let rendered = match arguments.format {
        OutputFormat::Text => Ok(render_text(
            &report,
            arguments.color.unwrap_or(ColorPolicy::Auto),
        )),
        OutputFormat::Json => render_json(&report),
        OutputFormat::Yaml => render_serialized_yaml(&report),
    };
    let output = match rendered {
        Ok(output) => output,
        Err(error) => return diagnostic(5, &format!("cannot render report: {error}")),
    };
    if let Err(error) = std::io::stdout().lock().write_all(output.as_bytes()) {
        return diagnostic(5, &format!("cannot write report: {error}"));
    }
    ExitCode::from(report.exit_status)
}

fn render_inventory(report: LibraryInventoryReport, arguments: &OutputArgs) -> ExitCode {
    let rendered = match arguments.format {
        OutputFormat::Text => {
            let mut text = String::new();
            append_inventory_text(&report, &mut text);
            Ok(text)
        }
        OutputFormat::Json => render_json(&report),
        OutputFormat::Yaml => render_serialized_yaml(&report),
    };
    write_rendered(rendered, 0)
}

fn append_inventory_text(report: &LibraryInventoryReport, text: &mut String) {
    for source in &report.sources {
        text.push_str(&source.key);
        text.push('\n');
        for skill in &source.skills {
            text.push_str("  ");
            text.push_str(&skill.path);
            if let Some(name) = &skill.name {
                text.push_str("  ");
                text.push_str(name);
            }
            if !skill.valid {
                text.push_str("  invalid");
            }
            text.push('\n');
        }
    }
}

fn render_locations(report: LibraryLocationsReport, arguments: &OutputArgs) -> ExitCode {
    let rendered = match arguments.format {
        OutputFormat::Text => Ok(report
            .locations
            .iter()
            .map(|location| {
                format!(
                    "{}\t{}\t{}\n",
                    location.expression,
                    location.resolved.as_deref().unwrap_or("unresolved"),
                    if location.available {
                        "available"
                    } else {
                        "unavailable"
                    }
                )
            })
            .collect()),
        OutputFormat::Json => render_json(&report),
        OutputFormat::Yaml => render_serialized_yaml(&report),
    };
    write_rendered(rendered, 0)
}

fn render_scope_enablements(report: ScopeEnablementsReport, arguments: &OutputArgs) -> ExitCode {
    let rendered = match arguments.format {
        OutputFormat::Text => {
            let mut text = String::new();
            for directory in &report.directories {
                text.push_str(&format!("{}\t{}\n", directory.key, directory.path));
                for enablement in &directory.enablements {
                    text.push_str(&format!(
                        "  {}:{}\t{}\t{}\t{}\n",
                        enablement.source,
                        enablement.skill,
                        enablement.materialization,
                        enablement.resolution,
                        enablement.observed_state
                    ));
                    append_skillset_contributions(enablement, &mut text);
                }
                for diagnostic in &directory.diagnostics {
                    text.push_str(&format!("  warning\t{diagnostic}\n"));
                }
            }
            for diagnostic in &report.diagnostics {
                text.push_str(&format!(
                    "{}\t{}\n",
                    diagnostic.severity, diagnostic.message
                ));
            }
            Ok(text)
        }
        OutputFormat::Json => render_json(&report),
        OutputFormat::Yaml => render_serialized_yaml(&report),
    };
    write_rendered(rendered, 0)
}

fn append_skillset_contributions(
    enablement: &crate::app::ScopeEnablementReport,
    text: &mut String,
) {
    if enablement.skillsets.is_empty() {
        return;
    }
    let direct = if enablement.individually_selected {
        "individual + "
    } else {
        ""
    };
    text.push_str(&format!(
        "    {direct}via {}\n",
        enablement.skillsets.join(", ")
    ));
}

fn render_target_registry(report: TargetRegistryReport, arguments: &OutputArgs) -> ExitCode {
    let rendered = match arguments.format {
        OutputFormat::Text => {
            let mut text = String::new();
            for target in &report.targets {
                text.push_str(&format!("{}\t{}\n", target.status, target.path));
                for diagnostic in &target.diagnostics {
                    text.push_str(&format!("  warning\t{diagnostic}\n"));
                }
            }
            for diagnostic in &report.diagnostics {
                text.push_str(&format!(
                    "{}\t{}\n",
                    diagnostic.severity, diagnostic.message
                ));
            }
            Ok(text)
        }
        OutputFormat::Json => render_json(&report),
        OutputFormat::Yaml => render_serialized_yaml(&report),
    };
    write_rendered(rendered, 0)
}

fn render_json(value: &impl serde::Serialize) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map(|mut value| {
            value.push('\n');
            value
        })
        .map_err(|error| error.to_string())
}

fn render_serialized_yaml(value: &impl serde::Serialize) -> Result<String, String> {
    let value = serde_json::to_value(value).map_err(|error| error.to_string())?;
    render_yaml_value(&value)
}

fn write_rendered(rendered: Result<String, String>, status: u8) -> ExitCode {
    let output = match rendered {
        Ok(output) => output,
        Err(error) => return diagnostic(5, &format!("cannot render report: {error}")),
    };
    if let Err(error) = std::io::stdout().lock().write_all(output.as_bytes()) {
        return diagnostic(5, &format!("cannot write report: {error}"));
    }
    ExitCode::from(status)
}

fn interactive_terminal() -> bool {
    is_terminal::is_terminal(std::io::stdin()) && is_terminal::is_terminal(std::io::stdout())
}

fn diagnostic(code: u8, message: &str) -> ExitCode {
    let _ = writeln!(std::io::stderr().lock(), "skillator: {message}");
    ExitCode::from(code)
}

fn color_enabled(color: ColorPolicy) -> bool {
    match color {
        ColorPolicy::Always => true,
        ColorPolicy::Never => false,
        ColorPolicy::Auto => {
            is_terminal::is_terminal(std::io::stdout())
                && std::env::var_os("TERM").is_none_or(|term| term != "dumb")
                && std::env::var_os("NO_COLOR").is_none()
        }
    }
}

pub fn render_text(report: &CommandReport, color: ColorPolicy) -> String {
    if report.mode == "library_update" || report.mode == "library_update_check" {
        return crate::library_update::render_text(
            report,
            is_terminal::is_terminal(std::io::stdout()),
        );
    }
    let color = color_enabled(color);
    if report.status == ReportStatus::InSync
        && report.changes.is_empty()
        && report.diagnostics.is_empty()
    {
        return "In sync.\n".to_owned();
    }
    let mut output = String::new();
    if report.status == ReportStatus::InSync {
        output.push_str("In sync.\n");
    }
    append_text_changes(report, color, &mut output);
    append_text_diagnostics(report, color, &mut output);
    output
}

fn append_text_changes(report: &CommandReport, color: bool, output: &mut String) {
    for change in &report.changes {
        let marker = match change.outcome {
            crate::app::ReportOutcome::Unchanged => "Unchanged",
            crate::app::ReportOutcome::WouldApply => "Would change",
            crate::app::ReportOutcome::WouldRequireForce => "Needs --force",
            crate::app::ReportOutcome::Applied => "Saved",
            crate::app::ReportOutcome::NotAuthorized => "Skipped: needs confirmation",
            crate::app::ReportOutcome::Blocked => "Cannot change",
            crate::app::ReportOutcome::Failed => "Failed",
            crate::app::ReportOutcome::RolledBack => "Failed; original restored",
            crate::app::ReportOutcome::RecoveryRequired => "Manual recovery needed",
        };
        let action = match change.action.as_str() {
            "create_directory" => "create folder",
            "write_control_file" => "write .gitignore",
            "link" => "create link",
            "copy" => "copy skill",
            "replace" => "replace existing file or folder",
            "remove_unmanaged" => "remove disabled skill",
            "track_control_file" => "check .gitignore tracking",
            "recover" => "recover interrupted save",
            "write_target_configuration" => "save skill settings",
            "write_root_ignore" => "update root .gitignore",
            other => other,
        };
        if color {
            output.push_str(&format!(
                "{}: {} ({})\n",
                marker.cyan(),
                change.path,
                action
            ));
        } else {
            output.push_str(&format!("{marker}: {} ({action})\n", change.path));
        }
    }
}

fn append_text_diagnostics(report: &CommandReport, color: bool, output: &mut String) {
    for diagnostic in &report.diagnostics {
        if color {
            output.push_str(&format!(
                "{}: {}\n",
                diagnostic.severity.as_str().yellow(),
                diagnostic.message
            ));
        } else {
            output.push_str(&format!(
                "{}: {}\n",
                diagnostic.severity, diagnostic.message
            ));
        }
    }
}

pub fn render_yaml(report: &CommandReport) -> Result<String, String> {
    let value = serde_json::to_value(report).map_err(|error| error.to_string())?;
    render_yaml_value(&value)
}

fn render_yaml_value(value: &Value) -> Result<String, String> {
    let mut output = String::from("---\n");
    emit_yaml(value, 0, &mut output)?;
    if !output.ends_with('\n') {
        output.push('\n');
    }
    Ok(output)
}

fn emit_yaml(value: &Value, indent: usize, output: &mut String) -> Result<(), String> {
    match value {
        Value::Object(values) => emit_yaml_object(values, indent, output)?,
        Value::Array(values) => emit_yaml_array(values, indent, output)?,
        _ => {
            output.push_str(&" ".repeat(indent));
            emit_scalar(value, output)?;
            output.push('\n');
        }
    }
    Ok(())
}

fn emit_yaml_object(
    values: &serde_json::Map<String, Value>,
    indent: usize,
    output: &mut String,
) -> Result<(), String> {
    if values.is_empty() {
        output.push_str(&" ".repeat(indent));
        output.push_str("{}\n");
    } else {
        for (key, value) in values {
            output.push_str(&" ".repeat(indent));
            output.push_str(&serde_json::to_string(key).map_err(|error| error.to_string())?);
            output.push(':');
            if scalar(value) || empty_collection(value) {
                output.push(' ');
                emit_scalar(value, output)?;
                output.push('\n');
            } else {
                output.push('\n');
                emit_yaml(value, indent + 2, output)?;
            }
        }
    }
    Ok(())
}

fn emit_yaml_array(values: &[Value], indent: usize, output: &mut String) -> Result<(), String> {
    if values.is_empty() {
        output.push_str(&" ".repeat(indent));
        output.push_str("[]\n");
    } else {
        for value in values {
            output.push_str(&" ".repeat(indent));
            output.push('-');
            if scalar(value) || empty_collection(value) {
                output.push(' ');
                emit_scalar(value, output)?;
                output.push('\n');
            } else {
                output.push('\n');
                emit_yaml(value, indent + 2, output)?;
            }
        }
    }
    Ok(())
}

fn scalar(value: &Value) -> bool {
    matches!(
        value,
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)
    )
}

fn empty_collection(value: &Value) -> bool {
    matches!(value, Value::Array(values) if values.is_empty())
        || matches!(value, Value::Object(values) if values.is_empty())
}

fn emit_scalar(value: &Value, output: &mut String) -> Result<(), String> {
    match value {
        Value::Null => output.push_str("null"),
        Value::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
        Value::Number(value) => output.push_str(&value.to_string()),
        Value::String(value) => {
            output.push_str(&serde_json::to_string(value).map_err(|error| error.to_string())?)
        }
        Value::Array(values) if values.is_empty() => output.push_str("[]"),
        Value::Object(values) if values.is_empty() => output.push_str("{}"),
        _ => return Err("non-scalar value reached scalar emitter".to_owned()),
    }
    Ok(())
}
