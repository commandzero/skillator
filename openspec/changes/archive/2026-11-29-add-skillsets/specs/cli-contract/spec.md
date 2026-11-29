# Spec Delta

## ADDED Requirements

### Requirement: Skillset definitions can be managed without the TUI
`skillator library skillset` SHALL expose `list`, `show`, `create`, `edit`, and `delete` subcommands. `edit` SHALL support renaming, adding members, and removing members. Member selectors SHALL use the canonical Skill selector form. Reports SHALL include the stable Skillset identifier, display name, member Skill Keys, and resolution state where applicable. Delivered follower definitions SHALL be read-only.

#### Scenario: Delete a Skillset with an unknown identifier
- **WHEN** deletion targets a well-formed identifier that has no current definition
- **THEN** Skillator reports an unknown Skillset and leaves the catalog unchanged

#### Scenario: Author a Skillset from a script
- **WHEN** the user previews and applies creation of a named Skillset with canonical Skill selectors
- **THEN** preview performs no writes and application publishes the definition in the Library catalog

### Requirement: Skillset selections can be changed without the TUI
`skillator target skillset` and `skillator user skillset` SHALL expose `list`, `enable`, and `disable`. Mutations SHALL use the scope's existing Skill Directory selection rules, preview and force options, and report formats. A saved unavailable selection SHALL be addressable by its identifier for disable. Repeating a satisfied selection SHALL leave configuration unchanged and report pending reconciliation if any.

#### Scenario: Preview a Repo Skillset toggle
- **WHEN** the user previews enabling `development` in a Repo Skill Directory
- **THEN** the report identifies the directory, Skillset, member actions, and unresolved members without writing

#### Scenario: Enable available members while one member is unavailable
- **WHEN** the user enables a resolvable Skillset whose members include an unavailable Skill and independently Safe work
- **THEN** Skillator saves the selection, applies the Safe work, identifies the unresolved member, and reports non-convergence until it resolves

#### Scenario: Repeat a satisfied activation
- **WHEN** the same Skillset is already enabled and its Materializations conform
- **THEN** the command reports unchanged and performs no writes

### Requirement: Scope reports explain why a Skill is enabled
Skillset inspection SHALL distinguish available definitions, enabled selections, and unavailable selections. `target list` and `user list` SHALL report effective Enablements with their individual selection and contributing Skillset identifiers, using one entry per Skill Key in each directory. Output SHALL follow the existing deterministic report contract.

#### Scenario: Inspect a shared Skill
- **WHEN** a Skill is enabled individually and through two Skillsets in one directory
- **THEN** the scope report includes one effective Skill row with all three contributions

## MODIFIED Requirements

### Requirement: The CLI exposes interactive defaults and explicit command groups
Skillator SHALL expose top-level `init`, `library`, `target`, `targets`, `user`, `sync`, and `hook` commands. It SHALL NOT expose a top-level `worktree` command. Unqualified `skillator [DIRECTORY]` SHALL launch the Target TUI, and unqualified `skillator library` SHALL launch the Library TUI. `init`, `library add`, `library remove`, `library prune`, `library locations`, `library list`, `library rsync`, `library update`, `target list`, `target link`, `target copy`, `target remove`, `targets list`, `targets remove`, `targets prune`, `user list`, `user link`, `user copy`, and `user remove` SHALL run without an interactive terminal. `skillator sync target [directory]` SHALL run ordinary Target reconciliation. `skillator sync worktree [directory]` SHALL project primary-worktree Target state into a linked worktree. Both repository sync forms SHALL default the directory to `.`. `skillator sync user` SHALL reconcile the current User Scope without requiring Git or a terminal. Explicit Library and scope Skillset subcommands SHALL also run without a terminal. The non-interactive `skillator hook install`, `skillator hook status`, and `skillator hook uninstall` commands SHALL manage the repository-local Git integration. The MVP MUST NOT expose aliases or command-line registration CRUD.

#### Scenario: Default root invocation

- **WHEN** the user runs `skillator` in a Git worktree with interactive input and output
- **THEN** Skillator launches the Target TUI in Repo for the current worktree root without requiring Library Configuration; startup in the physical home directory selects User even when home is a Git worktree, and Library onboarding appears only when Library is explicitly opened

#### Scenario: Bare Library invocation
- **WHEN** the user runs `skillator library` with interactive input and output
- **THEN** Skillator launches the Library TUI without requiring a Target Repository

#### Scenario: Library invocation outside Git
- **WHEN** the user runs `skillator library` from a non-Git directory with interactive input and output
- **THEN** Skillator launches the Library workspace without requiring a Target

#### Scenario: Library subcommand without a terminal
- **WHEN** the user runs `skillator library list elastic` without interactive input or output
- **THEN** Skillator lists matching live Library inventory without opening the TUI

#### Scenario: Explicit synchronization commands
- **WHEN** the user runs `skillator sync target` or `skillator sync worktree`
- **THEN** Skillator runs only the requested workflow against `.` and emits the selected report format

#### Scenario: Explicit User synchronization
- **WHEN** the user runs `skillator sync user` outside Git
- **THEN** Skillator reconciles the current User Scope and emits the selected report format

#### Scenario: Bare sync discovers a linked worktree
- **WHEN** the user runs `skillator sync` from a linked worktree
- **THEN** Skillator runs worktree synchronization

#### Scenario: Bare sync discovers a Target
- **WHEN** the user runs `skillator sync` from a primary worktree or ordinary Git checkout
- **THEN** Skillator runs Target synchronization

#### Scenario: Hook commands do not require a terminal
- **WHEN** the user runs any `skillator hook` command with redirected input or output
- **THEN** Skillator performs the requested inspection or mutation without launching a TUI

### Requirement: Sync has a bounded option set
`skillator sync` and its explicit `target` and `worktree` modes SHALL support only `--check`, `--force`, `--format <text|json|yaml>`, and `--color <auto|always|never>` in addition to one optional Target directory. `skillator sync user` SHALL accept the same options and SHALL reject a positional Target directory. Format SHALL default to `text`. `--check --force` SHALL be invalid, and explicit color SHALL conflict with JSON or YAML.

#### Scenario: Equals and separated format syntax
- **WHEN** the user supplies either `--format=json` or `--format json`
- **THEN** Skillator selects the same JSON renderer

#### Scenario: Conflicting sync options
- **WHEN** the user supplies `--check --force` or requests color with a machine format
- **THEN** command parsing fails with exit status `2`

### Requirement: Sync does not create or edit desired state
Sync SHALL load current scope configuration and reconcile filesystem state, including managed Skillset state. It MUST NOT create or change User Scope or Repository Configuration or register Sources or Skills. `sync worktree` is the sole exception: it MAY replace the current linked worktree's local Target configuration with the validated primary worktree configuration. Missing Repository Configuration for ordinary sync SHALL direct the user to the TUI. Missing Library configuration SHALL use read-only discovery of the implicit `~/.skillator/library` Location; unavailable Source references SHALL remain Unresolved. Discovery and sync MUST NOT persist Library configuration or Skillset definitions.

#### Scenario: Missing Repository Configuration
- **WHEN** sync targets a repository without `.agents/skillator.yaml`
- **THEN** it performs no reconciliation writes and directs the user to run the Target TUI

#### Scenario: Missing Library configuration
- **WHEN** valid Repository Configuration exists but Library configuration is absent
- **THEN** sync discovers the implicit default Library, preserves desired state, and reports unavailable references as unresolved without creating Library configuration

#### Scenario: Worktree command is not ordinary sync
- **WHEN** `skillator sync worktree` has a valid primary worktree configuration and the current linked worktree has none
- **THEN** it copies the primary configuration before reconciling the current worktree

#### Scenario: Apply updated Skillset membership
- **WHEN** `sync user` or `sync target` reconciles a scope with an enabled Skillset whose definition changed
- **THEN** Skillator reconciles effective membership and updates only its scope-local reconciliation state and eligible filesystem entries, preserving the saved desired configuration
