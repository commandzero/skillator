# Proposal

## Why

People who use the same combination of skills across repositories or machines have to select the members one by one. A saved Skillset gives that combination a name and makes it possible to turn the group on or off in one action.

## What Changes

- Create, inspect, edit, rename, and delete named Skillsets in the Library. Select members across Sources using their Skill Keys.
- Let users independently toggle multiple Skillsets in each User or Repo Skill Directory. A skill stays enabled while selected individually or contributed by any enabled Skillset in that directory.
- Reconcile active memberships against the current Library definition at the next Save or scope sync. Report unavailable definitions and members, preserve unresolved selections, and apply the existing materialization safeguards.
- Deliver the leader's Skillset definitions with Library push and pull. User and Repo selections remain local to each host.
- Provide TUI controls and scriptable CLI commands for authoring, inspection, and activation. Existing selections load as individual Enablements.

## Capabilities

### New Capabilities

- `skillsets` defines Library membership, stable identity, and the behavior of overlapping and unavailable Skillsets.

### Modified Capabilities

- `target-configuration` adds per-directory Skillset selections and materialization modes.
- `user-scope-onboarding` carries Skillset contributions through User Scope inspection, reconciliation, and inheritance.
- `materialization-reconciliation` resolves live memberships, tracks managed entries, and reconciles membership changes safely.
- `tui-workflows` adds Library editing and staged User and Repo toggles with member provenance.
- `cli-contract` adds Skillset commands and User sync and defines their preview and reporting behavior.
- `library-rsync` delivers the leader's Skillset definitions in the owned replica.

## Impact

Library catalog storage and discovery, replica export and inspection, scope configuration and reconciliation, and the TUI and CLI. The change extends existing configuration documents with optional fields and introduces local reconciliation state for Skillset materializations.
