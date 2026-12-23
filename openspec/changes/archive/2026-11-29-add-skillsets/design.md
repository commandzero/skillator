# Design

## Context

`RepositoryConfig` represents direct Enablements and is also used for User Scope. The existing reconciliation planner finds removed entries by comparing the original and staged configurations. Ordinary sync observes one saved configuration, so reading the latest Skillset definition alone cannot establish what an earlier membership installed. The Library exporter already gives followers the same Source Keys and Skill paths as the leader.

## Goals / Non-Goals

**Goals**

- Share effective Enablement resolution across TUI, CLI, inspection, and sync.
- Keep persisted scope intent portable within the user's worktrees and verify ownership locally for reconciliation.
- Preserve existing configuration, preview, containment, and recovery contracts.

**Non-Goals**

- Nested Skillsets, per-member exclusions from an enabled Skillset, and follower authoring.
- Background reconciliation or activation by Library delivery.

## Decisions

### Store definitions with the Library and distribute a catalog snapshot

Store the writable catalog in `~/.skillator/skillsets.yaml` with a version, generated stable identifiers, unique display names, and canonical member Skill Keys. Store Source Key and path separately. Validate schema, duplicate identities, names, and keys, and use the existing stale-write and canonical serialization conventions. Names can change without rewriting scope files. Using a name as identity would break that property and allow name reuse to bind old selections.

Export a validated `skillsets.yaml` at the root of the owned Library replica alongside the existing `<SourceKey>/_skills` trees. The existing push and pull mirror replaces this file and applies its stale-content deletion rules. The receiving host reads the catalog inside the verified replica and exposes it read-only. An explicit leader or a standalone host without a replica uses the writable local catalog. A configured follower or a receive-only host with a verified replica uses the delivered catalog. A missing catalog on a previously supported replica means it supplies no definitions. Invalid input produces a diagnostic and cannot stand in for an empty export. Reusing ordinary rsync keeps transfer authorization, preview, and remote dependencies the same.

### Resolve contributions once per directory

Extend each directory record with `skillsets`, a sorted list of stable identifiers, and optional `skill_modes`, a sorted list of mode overrides keyed by `(source, path)` for group-only Skills. Keep `skills` as the direct selections and their modes. Transfer a mode between these fields as a direct contribution changes while the Skill stays enabled. Keep a directory's explicit group-only mode preference through a membership change so a returning member can use that preference. Existing version 1 files load without migration or new fields.

Resolve one effective map keyed by directory and Skill Key. Track the direct contribution and every enabled Skillset that includes the key. An unavailable definition contributes its last known membership while it is enabled. That membership applies to the scope with earlier managed state. A fresh linked worktree resolves the copied references against the current catalog. The Repo map is independent of User Scope inheritance. Inheritance is applied to the presentation after computing effective Repo Enablements.

### Reconcile against the last known membership and verified entries

Persist scope-local reconciliation state in a protected, versioned file beside the scope configuration. Record the last known memberships for enabled Skillsets, and the Skill Key, directory, expected entry, and ownership evidence for each managed entry involved in a Skillset transition. Use existing path validation, locking, staging, and filesystem verification. Protect the state path from Skill Directory overlap and tracked or unsafe occupants. A managed Repo state file is ignored through the local control-file mechanism.

Use the prior state and the current effective map to identify entries whose last contribution disappeared. Preserve prior ownership records until removal is verified and retain pending changes after partial saves. Stage and recover state updates with their affected operations so a retry can distinguish confirmed entries, pending intents, and ambiguous occupants. Changed copies with verified ownership follow the existing Guarded Change path. Missing or invalid records cannot turn an observed entry into a managed removal. A resolved definition with a removed member and an unavailable definition have different effects on the effective map.

Freeze the catalog and relevant prior state when preparing a plan. Include their identities in stale checks, and revalidate input and filesystem facts before affected operations. Check mode reports the same plan without writes. Worktree sync copies desired configuration and verifies entries against the destination's own state. `sync target` and `sync user` can update reconciliation state without rewriting desired configuration. This preserves the current sync contract while allowing live membership removals to converge.

### Share planning between CLI and TUI

Use existing Library and scope workflows for creating previewable mutations and deterministic reports. A missing member of an otherwise available Skillset is an unresolved result for that member. It can produce a non-converged result after eligible work is applied. Keep ordinary authorization for Guarded Changes, Blocked outcomes, and rollback for recoverable CLI application failures. `skillator sync user` makes the same reconciliation available outside Git using existing User Scope containment and no Git control files.

Add Library catalog commands under `library skillset` and scope commands under `target skillset` and `user skillset`. Use exact display names or an explicit `id:<identifier>` selector for operations on a specific Skillset. Reserve the `id:` prefix in display names so selectors stay unambiguous. Use canonical Skill selectors for member edits. Keep scope inspection able to report effective entries, their contributing identifiers, and unresolved members.

Use a Library catalog editor with a searchable cross-source member picker and a Skillsets chooser in User and Repo. The existing skill table keeps the individual checkbox and mode controls. Show active Skillset names in skill details and indicate when a skill is enabled through a Skillset. Repo toggles stage only Repo contributions. A catalog edit and a scope edit use their respective Save flows. Discard and guard semantics remain those of the active workspace.

## Risks / Trade-offs

- A partial replica delivery can expose different catalog and skill content. Report missing members, preserve unresolved selections and managed entries, and let the next complete Library delivery and scope sync converge.
- Existing files at a former managed path can be unrelated or manually replaced. Verify ownership and file facts before removal. Preserve uncertain entries with diagnostics.
- Different Skill Keys can claim the same expected entry name. Apply the existing collision rules before publication even when the keys came from different Skillsets.
- Older binaries reject the new optional scope keys. Existing files without those keys continue to work with either version. Downgrade is safe after disabling Skillsets and clearing group-only mode choices with a compatible build, or restoring a prior desired configuration.

## Migration Plan

Load current scope configurations as direct selections with their existing materialization modes. Create the catalog and scope reconciliation state when needed. Existing replicas remain usable until the next compatible delivery provides the catalog. Existing User Scope activation and bare repository sync retain their entry points.
