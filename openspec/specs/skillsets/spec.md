# skillsets Specification

## Purpose

Lets users define reusable groups of Library Skills and independently enable any combination of those groups in each Skill Directory.

## Requirements

### Requirement: Skillsets group Skills by stable identity
The Library SHALL support creating, inspecting, editing, renaming, and deleting named Skillsets. Each Skillset SHALL have a stable identifier and a unique display name within its catalog. Membership SHALL contain distinct Skill Keys from any Library Sources. Newly added members SHALL resolve to eligible valid Library Skills. Existing unresolved members SHALL remain visible and removable.

#### Scenario: Select members from different Sources
- **WHEN** a user saves `development` with OpenSpec, Matt Pocock, and personal Skills
- **THEN** the definition retains each selected Source Key and relative Skill path independent of its display name

#### Scenario: Rename a definition with active selections
- **WHEN** the user renames an enabled `development` Skillset to `engineering`
- **THEN** each existing selection retains its identity and displays the new name when the Library refreshes

#### Scenario: Reuse the display name of a deleted definition
- **WHEN** the original `development` Skillset is deleted and a new one is created with that name
- **THEN** the new Skillset has a distinct identifier and the old selections remain unresolved

### Requirement: Skillset selections compose per Skill Directory
Each User or Repo Skill Directory SHALL support independently enabling and disabling multiple Skillsets. The effective Enablements in that directory SHALL be the union of individually selected Skills and members of enabled Skillsets, with one Materialization per Skill Key. Individual selection controls SHALL affect only the individual contribution. A directory's selected materialization mode SHALL survive changes in contributing selections while the Skill stays enabled.

#### Scenario: Disable one of two overlapping Skillsets
- **WHEN** `development` and `review` share `tdd` and the user disables `development`
- **THEN** `tdd` stays enabled through `review` and Skills contributed only by `development` become eligible for managed removal

#### Scenario: Remove an individual contribution
- **WHEN** a Skill is individually selected and also contributed by a Skillset and the user unchecks the individual selection
- **THEN** the Skill stays enabled through the Skillset and retains its link or copy mode

#### Scenario: Enable an existing copy through another selection
- **WHEN** a copied Skill is already enabled and the user enables a Skillset containing it
- **THEN** the existing copy remains in that directory and the additional selection creates no duplicate

### Requirement: Enabled Skillsets follow current membership
Saving or synchronizing a scope SHALL reconcile each enabled Skillset against its current Library definition. Saving definitions and delivering Library replicas SHALL update the catalog without changing any scope selections or initiating scope reconciliation.

#### Scenario: Add and remove a member of an enabled Skillset
- **WHEN** an active definition gains one Skill and loses another
- **THEN** the next Save or scope sync adds the new member and plans removal of the old member only if its last contribution is gone

### Requirement: Missing definitions and members remain visible
An unavailable Skillset SHALL retain its selection and existing managed entries until it resolves or is explicitly disabled. An unavailable member of a resolvable Skillset SHALL remain in the definition and be reported during reconciliation. Independent eligible members SHALL proceed under the ordinary reconciliation rules.

#### Scenario: Missing definition
- **WHEN** the definition of an enabled Skillset cannot be resolved
- **THEN** the scope shows it as unavailable, preserves its existing managed entries, and allows its saved selection to be disabled explicitly

#### Scenario: Missing member returns
- **WHEN** a Skillset is activated with one unavailable member and other eligible members
- **THEN** the available members are reconciled and the missing member is identified in the result
- **AND** the next Save or scope sync after the member returns can materialize it without a second toggle
