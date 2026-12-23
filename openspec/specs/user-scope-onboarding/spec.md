# user-scope-onboarding Specification

## Purpose
Defines machine-local User Scope desired state inherited by repository views. User Scope is a Target scope; it is not Library inventory and is never an automatic first-run workflow.
## Requirements
### Requirement: User Scope Configuration is strict and machine-local
Skillator SHALL read and write User Scope Configuration at `~/.agents/skillator.yaml` using the same version 1 desired-state shape and strict YAML rules as Repository Configuration. User Scope Skill Directory paths SHALL be relative to the user's home directory. The primary first-run directory SHALL use key `agents`, label `User`, and path `.agents/skills`. User Scope Configuration SHALL not be treated as Repository Configuration, tracked by Git, or subject to Repository control-file rules.

#### Scenario: First User Scope configuration
- **WHEN** a user opens the User tab and saves its implicit default directory without an existing User Scope Configuration
- **THEN** Skillator writes canonical `~/.agents/skillator.yaml` with the primary `.agents/skills` directory and the User Scope Enablements selected by the user
### Requirement: Existing user-scoped entries remain Target observations
Skillator SHALL observe existing immediate children of `~/.agents/skills` when rendering the User tab. It SHALL not automatically import, move, copy, or link them into a Library. A user chooses Library Locations in Library management and chooses User Scope Enablements in the User Target tab through the same explicit staged-save workflow as Repository targets.

#### Scenario: Existing physical and linked Skills
- **WHEN** `~/.agents/skills` contains a valid physical Skill, a valid Skill symlink, and an unrelated file
- **THEN** the User tab surfaces their observed state without changing any entry until the user explicitly stages and saves a supported User Scope action
### Requirement: User Scope reconciliation is not Git reconciliation
User Scope Save and sync SHALL reconcile links and copies in configured home-relative Skill Directories using existing containment, staging, confirmation, rollback, and recovery rules. They SHALL operate without Git inspection, `.gitignore` control files, or Git index changes. Repo tabs SHALL derive inherited User Enablements from effective saved User Scope selections and User Scope observation.

#### Scenario: Saving a User Enablement
- **WHEN** the user enables a registered Skill from the User tab and confirms save
- **THEN** Skillator writes User Scope desired state and materializes the selected mode without creating a Skill Directory control file

#### Scenario: Inherit a Skill from a User Skillset
- **WHEN** User Scope has an active member of a Skillset and the selected Repo directory has no contribution for that Skill
- **THEN** the Repo tab displays that Skill as inherited from User Scope

#### Scenario: Inherit a recorded User Skillset member without a materialization
- **WHEN** a selected User Skillset member recorded at User Save or sync is unresolved or its materialization is missing or damaged
- **THEN** the Repo tab still displays its inherited selection and uses the current Library availability to determine whether the link action is available
- **AND** later catalog edits affect inherited membership after User Save or sync
### Requirement: Individual User Scope Enablements can be edited without the TUI
`skillator user link <selector>` and `skillator user copy <selector>` SHALL add or update one individual selection and reconcile the requested Materialization. `skillator user remove <selector>` SHALL remove the matching individual selection. When User Scope Configuration is absent, the first link, copy, or Skillset activation SHALL prepare version 1 configuration with the `agents` directory at `.agents/skills`. User Scope commands SHALL use existing home-relative containment and reconciliation rules without Git inspection or control-file changes.

#### Scenario: First User Scope link
- **WHEN** User Scope Configuration is absent and the user links a valid Skill
- **THEN** Skillator creates the default User Scope Configuration, adds the Linked Enablement, and reconciles it under `~/.agents/skills`

#### Scenario: Remove a User Scope Enablement
- **WHEN** the selected User Scope Enablement is individually selected only and its conforming Materialization exists
- **THEN** Skillator removes the declaration and managed Materialization without changing repository files

#### Scenario: Remove an individual User contribution
- **WHEN** a Skill enabled individually and through a User Skillset is removed with `user remove`
- **THEN** the Skillset contribution and its Materialization remain active

#### Scenario: Existing unmanaged User Scope entry
- **WHEN** the Expected Entry is occupied by content that Skillator cannot prove it manages
- **THEN** Skillator preserves the entry and blocks the mutation
### Requirement: User Scope Enablements can be inspected without the TUI
`skillator user list` SHALL list effective User Scope Enablements grouped by Skill Directory. Results SHALL include directory key and path, canonical Source Key and Skill path, materialized name, requested `linked` or `copied` mode, current resolution state, contributions, and observed Materialization state or diagnostics. An absent User Scope Configuration SHALL produce a successful empty result without creating configuration.

#### Scenario: List User Scope state
- **WHEN** User Scope Configuration contains saved Enablements
- **THEN** Skillator reports them in deterministic Skill Directory and Enablement order

#### Scenario: User Scope is not initialized
- **WHEN** User Scope Configuration is absent
- **THEN** `user list` succeeds with an empty result and performs no write
