# Spec Delta

## ADDED Requirements

### Requirement: The Library provides a Skillset editor
The Library workspace SHALL provide a discoverable Skillset editor that supports searching and selecting members across Sources. It SHALL show source identity and explain unavailable members. Catalog edits SHALL remain staged until Save. Follower definitions SHALL be inspectable and read-only.

#### Scenario: Create a Skillset across Sources
- **WHEN** a user stages a new Skillset with members from several Sources and saves
- **THEN** the Library lists the saved definition with those members and leaves scope selections unchanged

#### Scenario: Discard membership edits
- **WHEN** a user edits the membership and discards the staged changes
- **THEN** the saved definition remains unchanged

### Requirement: User and Repo show Skillset choices for the selected directory
Each User and Repo Skill Directory SHALL expose a list of Skillsets with staged toggle state, membership details, and availability. Saved unavailable selections SHALL remain visible and can be disabled. Skill rows SHALL show their individual selection and contributing Skillsets. Existing Save review and discard behavior SHALL apply to all toggles and mode edits.

#### Scenario: Inspect an enabled member
- **WHEN** a Skill is selected individually and contributed by two enabled Skillsets in the current directory
- **THEN** the row distinguishes the individual selection and its details identify both Skillsets

#### Scenario: Toggle a Skillset from Repo while a member is active in User
- **WHEN** the user enables a Repo Skillset containing a Skill active through User Scope
- **THEN** Skillator stages a Repo Enablement and shows that the member is also active in User Scope
- **AND** disabling the Repo Skillset restores the inherited display for members without another Repo contribution

## MODIFIED Requirements

### Requirement: User Scope inheritance is explicit and read-only in Repository tabs

On a User Scope tab, desired Enablements SHALL remain editable and display ordinary `[✓] link` or `[✓] copy` state.
On a Repository tab, a Skill active only through User Scope SHALL display `[u] user` and SHALL not persist a Repository Enablement until the user explicitly stages and saves one.
User Scope itself SHALL remain read-only from Repository tabs.

Pressing `m` on an inherited row whose Skill is valid, Registered, and available through the Library SHALL stage a Linked Repository Enablement in the selected Skill Directory using the same Source Key and Skill path.
The row SHALL display `[✓] link` and a pending Enable action.
Save SHALL use ordinary repository link resolution and reconciliation, without changing User Scope configuration or materializations.
If the Skill cannot resolve to a valid, Registered, available Library Skill, `m` SHALL leave the row unchanged and explain why the link cannot be staged.

When the same Skill also has an explicit Repository Enablement, the explicit `[✓] link` or `[✓] copy` state SHALL remain visible with an `also active in User Scope` warning.
Ordinary repository mode changes SHALL remain available on that explicit Enablement.
Space on an individually selected Skill SHALL stage removal of its individual Repo contribution. The row SHALL restore `[u] user` when User Scope still enables the Skill and no Repo contribution remains.
Removing a saved override SHALL retain a pending Disable action until save; canceling a newly staged override SHALL clear its pending Enable action.
Space on an inherited-only row SHALL leave it unchanged and direct the user to its User tab for User Scope edits or to `m` for a repository link.
All edits SHALL remain staged until save and SHALL obey existing reconciliation safeguards.

#### Scenario: Inherited User Skill

- **WHEN** a Skill is enabled in User Scope but has no Enablement in the selected Repository Skill Directory
- **THEN** its Repository row displays `[u] user` without a pending action or saved Repository Enablement

#### Scenario: Explicit and inherited Skill

- **WHEN** the same Skill is enabled in User Scope and explicitly enabled in the selected Repository Skill Directory
- **THEN** its Repository row displays the explicit Repository mode and warns that the Skill is also active in User Scope

#### Scenario: Stage and save a repository link

- **WHEN** the user presses `m` on an available inherited Skill and saves
- **THEN** Skillator saves a Linked Enablement only in the selected Repository Skill Directory and links the Library Skill there
- **AND** reloading shows `[✓] link` with the User Scope warning and leaves User Scope configuration and materializations unchanged

#### Scenario: Discard a staged override

- **WHEN** the user stages a link from an inherited row and discards the edit
- **THEN** the row returns to `[u] user` and no configuration or materialization changes occur

#### Scenario: Remove an override

- **WHEN** the user presses Space on a saved repository override while User Scope still enables the Skill
- **THEN** the row displays `[u] user` with a pending Disable action
- **AND** saving removes only the Repository Enablement and its managed materialization under existing removal safeguards

#### Scenario: Cancel a new override

- **WHEN** the user presses `m` on an inherited row and then presses Space before saving
- **THEN** the row returns to `[u] user` with no pending action and saving performs no work for that Skill

#### Scenario: Unavailable inherited Skill

- **WHEN** the user presses `m` on an inherited Skill that cannot resolve to a valid, Registered, available Library Skill
- **THEN** Skillator explains the resolution problem and stages no Repository Enablement

#### Scenario: Occupied repository destination

- **WHEN** saving an override encounters unmanaged content at the expected repository entry
- **THEN** existing reconciliation rules require explicit confirmation before replacing recoverable conflicting content and preserve it if confirmation is declined
- **AND** Blocked conflicts remain blocked even with confirmation, and User Scope stays unchanged

### Requirement: Target bulk actions preserve intended modes
Source rows SHALL show tri-state rollups and counts for individual selections. Toggling a mixed or disabled Source SHALL select all available eligible children individually, including filtered or collapsed children, keeping existing modes and defaulting new ones to `link`. Toggling an all-selected Source SHALL remove its individual selections, including Unresolved Enablements. Skillset contributions SHALL remain active.

#### Scenario: Bulk enable mixed Source
- **WHEN** a Source contains enabled, disabled, filtered, and collapsed valid Skills
- **THEN** toggling its divider selects all available eligible children individually, preserves existing modes, and assigns `link` only to newly enabled children

### Requirement: All interactive edits remain staged until save
Checking, unchecking, changing modes, registration changes, follower additions, directory edits, and Skillset edits SHALL remain in memory until an explicit save. Quitting or discarding SHALL leave configuration and Materializations unchanged. Local Library save SHALL persist Library inventory edits and Skillset definition edits in their respective catalog or configuration. Follower-registration save SHALL write only `~/.skillator/config.yaml`. These SHALL be distinct save plans, and a combined save request SHALL report each outcome without claiming cross-file atomicity. Remote inventory and delivered Skillset definitions SHALL remain read-only. User Scope and Repository saves SHALL persist their respective desired configuration and apply reconciliation with scope-local managed state.

#### Scenario: Quit after staging Target changes
- **WHEN** a user stages Enablement edits and quits without saving
- **THEN** Repository Configuration and filesystem Materializations remain unchanged

#### Scenario: Save a directory's Skillset toggles
- **WHEN** a user stages Skillset toggles on a User or Repo tab and saves
- **THEN** the selected scope persists the toggles and shows the result of reconciliation
