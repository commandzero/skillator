# Tasks

## 1. Library catalog

- [ ] 1.1 Add the versioned Skillset catalog and shared load and save workflow. Verify canonical output, stale-write checks, duplicate validation, cross-source membership, rename stability, and distinct identity on name reuse.
- [ ] 1.2 Resolve newly added members against the existing Library inventory and keep unresolved saved members editable. Verify a catalog edit leaves User and Repo selections and materializations untouched.

## 2. Scope selections and effective Enablements

- [ ] 2.1 Extend the shared scope configuration with optional selection identifiers and mode overrides. Verify existing User and Repo configurations round-trip with their original direct selections and modes, and distinct Skill Directories round-trip independent Skillset selections.
- [ ] 2.2 Resolve effective Enablements and their contributions for scope inspection, planning, and User inheritance. Verify overlapping Skillsets and direct selections produce one entry, and turning off one contribution preserves a remaining member and its mode.

## 3. Save, sync, and recovery

- [ ] 3.1 Persist verified scope-local membership and ownership state under existing locking and recovery rules. Verify stale catalog plans, corrupt or missing state, and unsafe or tracked state paths preserve existing entries.
- [ ] 3.2 Plan and apply live membership changes through User, Repo, and worktree workflows. Verify additions, last-contribution removals, guarded diverged copies, same-name collisions, interrupted removals, and write-free check mode.
- [ ] 3.3 Handle unavailable definitions and members. Verify an absent definition preserves the saved activation and managed entries, allows explicit disable, and never binds a replacement with the same name. Verify an unavailable member reports independently while available members reconcile and the returning member is picked up at the next save or sync.

## 4. Follower delivery

- [ ] 4.1 Add the validated catalog to the existing Library export and read it from the owned follower replica. Verify push, pull, dry-run, rename, deletion, invalid catalog input, and older replicas without a catalog. Assert that delivery never mutates scope configuration or materializations.
- [ ] 4.2 Document the follower catalog and activation boundaries in the Library sync guide. Verify the documented push and pull examples deliver a usable read-only catalog.

## 5. CLI workflows

- [ ] 5.1 Expose catalog authoring and inspection commands and document their selectors. Verify read-only inspection, deterministic reports, follower mutation rejection, and write-free previews.
- [ ] 5.2 Expose User and Repo Skillset list, enable, and disable, plus `sync user`, and document the workflow. Verify directory targeting, explicit disable by identifier, exit status for unresolved members, repeat activation, and the existing standalone per-skill commands.

## 6. TUI workflows

- [ ] 6.1 Add a searchable cross-source Library editor and read-only follower inspection. Verify staged create, edit, rename, delete, discard, and save with keyboard and existing mouse controls.
- [ ] 6.2 Add per-directory toggles, member contribution details, and mode editing in User and Repo. Verify staging, scope switching, inherited User warnings, overlap, missing definitions, and save results. Add the interactive path to the README and verify it in a terminal.

## 7. End-to-end verification

- [ ] 7.1 Exercise the full flow from a leader Library through delivery to a follower, independent User and Repo activation, overlapping membership, a definition edit, and explicit sync. Verify untouched scopes and unrelated entries retain their state.
- [ ] 7.2 Run the repository test suite, formatting and lint checks, OpenSpec validation, and the required Code Health reviews and pre-commit safeguard.
