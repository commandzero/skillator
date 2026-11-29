# Spec Delta

## MODIFIED Requirements

### Requirement: All skill content participates

Delivery SHALL include all skills discovered on the leader regardless of visibility or selection, respect the leader's location exclusions, and transfer complete skill directories including supporting files and executable modes. Acquisition links SHALL deliver their skill content without changing the originating link. Internal links SHALL follow existing self-contained copy rules. Delivery SHALL include the leader's Skillset catalog. Unrelated source files, Git administrative state, host-local configurations, registrations, scope selections, reconciliation state, and materializations SHALL stay on their originating hosts.

#### Scenario: Hidden skill with supporting files
- **WHEN** the main host has a hidden, unselected skill containing templates and executable scripts
- **THEN** the receiver gets its complete directory without enabling the skill or changing the main host

#### Scenario: Acquired skill is linked locally
- **WHEN** an acquisition link exposes a valid skill
- **THEN** the receiver gets usable skill content rather than a link back to the main host, and the original local link remains unchanged

#### Scenario: Equal names from different sources
- **WHEN** two local Sources contain a skill at the same relative path
- **THEN** both are delivered under distinct source groupings without overwriting each other

## ADDED Requirements

### Requirement: The leader distributes authoritative Skillset definitions
Library push and pull SHALL mirror Skillset identifiers, names, and member keys into the owned replica. A follower SHALL expose delivered definitions as read-only for local selection. An unreadable or invalid leader catalog SHALL block delivery before replica changes. A valid catalog with an unresolved member reference SHALL retain that reference and follow ordinary library export rules for skill content.

#### Scenario: Push and pull preserve Skillset identity
- **WHEN** a leader renames a Skillset and pushes to one follower and another follower pulls later
- **THEN** both receive its new name with the existing identifier and member keys
- **AND** each follower retains its own User and Repo selections without initiating their reconciliation

#### Scenario: Delete a definition on the leader
- **WHEN** a complete export no longer includes a previously delivered Skillset
- **THEN** the replica catalog drops that definition and retains the follower's host-local selections

#### Scenario: Invalid leader catalog
- **WHEN** the leader's Skillset catalog is unreadable or fails validation
- **THEN** preview and application report that failure without changing the receiver replica

#### Scenario: Existing replica without a Skillset catalog
- **WHEN** the installed replica predates Skillset delivery
- **THEN** its Skills remain discoverable and the replica supplies no Skillset definitions until a compatible delivery
