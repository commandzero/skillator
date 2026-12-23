# Spec Delta

## ADDED Requirements

### Requirement: Reconciliation compares live Skillset membership with managed state
Save and sync SHALL plan from one validated view of scope configuration, Skillset definitions, Library inventory, and observed managed entries. They SHALL retain enough scope-local reconciliation state to recognize entries contributed by earlier Skillset membership, preserve contributions of unavailable definitions, and retry incomplete changes. A changed planning input SHALL invalidate affected work before mutation.

#### Scenario: Drop a Skillset member and sync
- **WHEN** the current resolved definition removes a member that had no other contribution
- **THEN** check previews removal of its proven managed entry and application uses the existing Safe, Guarded, and Blocked classifications

#### Scenario: Replace a changed plan
- **WHEN** a Skillset definition changes after the user previews a Save but before apply
- **THEN** Skillator reports the stale definition for affected work and requires a new preview before applying that work

#### Scenario: A reconciliation input changes during configuration publication
- **WHEN** the Skillset catalog or scope-local reconciliation state changes while Save publishes the desired configuration
- **THEN** Skillator rejects the stale plan, restores the prior configuration when safe, and preserves any concurrent replacement with recovery instructions

#### Scenario: Catalog origin or reconciliation state availability changes
- **WHEN** a local or delivered catalog becomes the authoritative source after preview, or previously unavailable reconciliation state becomes valid
- **THEN** Skillator rejects the stale plan and requires a new preview

#### Scenario: Scope configuration changes during reconciliation
- **WHEN** the saved scope configuration changes during ordinary sync or the primary configuration changes while a linked worktree saves its projection
- **THEN** Skillator stops remaining affected work and leaves the last verified reconciliation state in place
- **AND** if a publication is still in progress, Skillator restores the prior configuration when safe

#### Scenario: Retry after an interrupted removal
- **WHEN** a Skillset membership change leaves a verified managed entry pending removal after a failed or interrupted reconciliation
- **THEN** a later sync still reports the pending entry and applies the same ownership and content checks before removal

#### Scenario: A former member's entry is already absent
- **WHEN** a former member no longer has a contribution, its entry is absent, and no recovery action remains
- **THEN** reconciliation drops the obsolete ownership record without a removal operation

### Requirement: Skillset removals require verified ownership
Skillator SHALL only remove a former Skillset Materialization when its management and removal preconditions can be verified. Remaining contributions SHALL keep the Skill enabled. Unavailable definitions, untrusted reconciliation state, and missing proof of ownership SHALL never authorize inferred removals. Independent safe work SHALL proceed when possible.

#### Scenario: Edit a copy before removing its last contribution
- **WHEN** an enabled Skillset loses a member whose managed copy diverged
- **THEN** the planned removal requires existing Guarded Change authorization and the copy remains pending if authorization is withheld

#### Scenario: Unrelated occupant at a former member path
- **WHEN** reconciliation cannot prove that an occupant at a former member path is still a managed and recoverable entry
- **THEN** it preserves that occupant and reports the applicable diagnostic

#### Scenario: Recorded path does not match a Skill Directory and Skill
- **WHEN** a state record points to an occupied path outside the configured Skill Directory or names a different Expected Entry
- **THEN** reconciliation blocks removal even when the recorded filesystem identity and content match the occupant

#### Scenario: Git protection changes on the ownership state file
- **WHEN** Git starts tracking or staging the scope-local reconciliation state after a removal is planned
- **THEN** reconciliation blocks the removal even if the state file contents are unchanged

#### Scenario: Direct selection and Skillset claim the same destination
- **WHEN** a direct removal targets a destination still enabled or recorded for a Skillset
- **THEN** reconciliation preserves the destination if it remains enabled and otherwise uses Skillset ownership and payload checks for removal

### Requirement: Skillset reconciliation state stays local to each scope
User and Repo reconciliation state SHALL be independent of Library delivery and desired configuration. Repo reconciliation state SHALL be ignored by Git and confined to the active checkout. User Scope reconciliation state SHALL remain local to the User Scope. Check mode SHALL inspect without persisting changes to this state.

#### Scenario: Sync a linked worktree
- **WHEN** worktree sync projects a primary worktree configuration that includes Skillset selections
- **THEN** the destination resolves those selections against the current Library and uses its own reconciliation state to verify managed entries
