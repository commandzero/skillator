# Spec Delta

## MODIFIED Requirements

### Requirement: Repository Configuration has one version 1 schema
Each Git worktree SHALL keep its clone-local Target desired state in `.agents/skillator.yaml`. The document SHALL use numeric `version: 1` followed by zero or more top-level Skill Directory mappings keyed by Skill Directory Key. Each directory mapping SHALL contain required `path`, optional `label`, and `skills`. `skills` SHALL map the materialized Skill name to an entry with required `source`, optional Source-relative `path`, and optional `type` equal to `linked` or `copied`. Omitted `path` defaults to the Skill mapping key and omitted `type` defaults to `linked`. Presence of a Skill entry SHALL mean individually selected. No `enabled` field exists in version 1. A directory mapping SHALL accept the optional Skillset selection and mode fields defined below.

The configuration is local to the checkout and MUST NOT be tracked by Git. The generated `.agents/.gitignore` SHALL ignore both `skillator.yaml` and itself. Skillator MUST NOT edit the repository root `.gitignore` or change the Git index. If the local configuration is already tracked, Skillator SHALL preserve its contents, block configuration writes, and report the exact `git rm --cached -- .agents/skillator.yaml` remediation.

#### Scenario: Minimal empty configuration
- **WHEN** a version 1 document contains no Skill Directory mappings
- **THEN** Skillator treats the document as valid intentional configuration and does not restage defaults

#### Scenario: Default Linked materialization
- **WHEN** the TUI creates a new Enablement without a prior mode choice
- **THEN** it stages `linked` and omits `type` from canonical saved YAML

#### Scenario: Clone-local configuration is ignored
- **WHEN** a worktree saves `.agents/skillator.yaml`
- **THEN** `.agents/.gitignore` leaves the local configuration untracked and available only in that checkout while the root `.gitignore` remains unchanged

#### Scenario: Legacy tracked configuration
- **WHEN** `.agents/skillator.yaml` is already tracked by Git
- **THEN** Skillator preserves it and reports the required index-only remediation command without saving configuration

### Requirement: Individual Target Enablements can be edited without the TUI
`skillator target link <selector> [repository]` and `skillator target copy <selector> [repository]` SHALL add or update one Enablement in a selected Skill Directory and request the named Materialization. `skillator target remove <selector> [repository]` SHALL remove the matching individual selection. The managed Materialization remains enabled while any selected Skillset contributes the same Skill. `--directory <key>` SHALL select a configured Skill Directory. When omitted, Skillator SHALL use `agents` if present, otherwise the sole configured Skill Directory, and SHALL reject an ambiguous choice.

#### Scenario: Link a Skill in the default directory
- **WHEN** the Target has an `agents` Skill Directory and the user links a valid canonical Skill selector without `--directory`
- **THEN** Skillator saves a Linked Enablement in `agents` and reconciles its Expected Entry

#### Scenario: Select one of several directories
- **WHEN** the Target has several Skill Directories and the user supplies a valid `--directory` key
- **THEN** Skillator changes only the Enablement for that Skill Directory

#### Scenario: Ambiguous directory selection
- **WHEN** the Target has several Skill Directories, none is keyed `agents`, and the user omits `--directory`
- **THEN** Skillator lists the available keys and performs no write

#### Scenario: Remove a diverged copy
- **WHEN** removal would delete a Diverged Copy and the user did not authorize Guarded Changes
- **THEN** Skillator preserves the Enablement and copy and reports that force is required

### Requirement: Target Enablements can be inspected without the TUI
`skillator target list [repository]` SHALL list effective Repository Enablements for the selected Target, defaulting the repository to `.`. Results SHALL be grouped by Skill Directory and include its key and path, the canonical Source Key and Skill path, materialized name, requested `linked` or `copied` mode, current resolution state, and observed Materialization state or diagnostics. The command SHALL list only Enablements contributed by Repository Configuration, including enabled Skillsets; it SHALL NOT mix in inherited User Scope Skills or repository-owned physical Skills.

#### Scenario: List a configured Target
- **WHEN** a Target has saved Enablements across one or more Skill Directories
- **THEN** Skillator reports each Enablement under its saved directory in deterministic order

#### Scenario: List unresolved Target state
- **WHEN** a saved Target Enablement no longer resolves through the Library
- **THEN** Skillator includes the declaration and reports it as unresolved

## ADDED Requirements

### Requirement: Skillset selection is saved by identifier in each Skill Directory
User Scope and Repository Configuration SHALL save selected Skillset identifiers in optional `skillsets` fields on their Skill Directory mappings. Identifiers SHALL be unique within each directory. Skillset references SHALL remain valid if their definitions are unavailable. Canonical output SHALL order identifiers deterministically and omit empty fields. Derived membership SHALL stay outside `skills`.

#### Scenario: Load an existing configuration
- **WHEN** a User or Repo configuration has no `skillsets` fields
- **THEN** its existing Skill entries load as individual selections with their original modes and no active Skillsets

#### Scenario: Enable one definition in multiple directories
- **WHEN** a user enables `development` in two Skill Directories and saves
- **THEN** both directory mappings reference its identifier and the other directories retain their selections

### Requirement: Skillset members use a directory-level mode
Skillator SHALL default group-only Enablements to Linked. The optional `skill_modes` field SHALL store per-directory mode choices for Skill Keys without an individual selection. Skillator SHALL preserve the mode when a Skill's individual selection changes and its Skillset contribution remains. The canonical representation SHALL have at most one mode choice for each Skill Key per directory.

#### Scenario: Save a group-only Skill as a copy
- **WHEN** a user changes a group-only Skill to Copied and saves
- **THEN** it reloads as Copied in that directory without gaining an individual selection

#### Scenario: Retain the mode after removing the individual selection
- **WHEN** a Copied Skill is selected individually and through a Skillset and the individual selection is removed
- **THEN** the saved mode remains Copied with the Skillset as the remaining contribution
