//! Local evidence for materializations that outlive earlier Skillset membership.

use super::{Membership, read_plain_file};
use crate::config::{Fingerprint, RepositoryConfig, SKILLSET_STATE_PATH, parse_yaml, save_bytes};
use crate::domain::{RepositoryRelativePath, SkillDirectoryKey, SkillKey};
use crate::fs_safety::{EntryIdentity, PhysicalDirectory};
use crate::library::LibrarySnapshot;
use crate::materialization::{EntryFingerprint, TreeEntry};
use crate::target::{Target, expected_entry_name};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const STATE_CHANGED: &str =
    "Skillset reconciliation state changed since preview. Review a new plan.";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ManagedEntry {
    pub(crate) directory: SkillDirectoryKey,
    pub(crate) skill: SkillKey,
    path: RepositoryRelativePath,
    device: u64,
    inode: u64,
    created: Option<(u64, u32)>,
    digest: [u8; 32],
}

impl ManagedEntry {
    pub(crate) fn capture(
        target: &Target,
        observation: &crate::target::EnablementObservation,
    ) -> Option<Self> {
        let enablement = observation.enablement();
        let directory = enablement.directory().clone();
        let skill = enablement.skill().clone();
        let path = observation.path()?;
        let observed = observation.fingerprint();
        let relative = path.strip_prefix(target.root()).ok()?.to_str()?;
        let path = RepositoryRelativePath::parse(relative).ok()?;
        let absolute = target.root().join(path.as_str());
        let identity = entry_identity(&absolute).ok()?;
        let created = birth_time(&absolute);
        let digest = content_digest(observed)?;
        if identity != entry_identity(&absolute).ok()?
            || *observed != crate::materialization::fingerprint(&absolute)
        {
            return None;
        }
        Some(Self {
            directory,
            skill,
            path,
            device: identity.device,
            inode: identity.inode,
            created,
            digest,
        })
    }

    pub(crate) fn path(&self, target: &Target) -> PathBuf {
        target.root().join(self.path.as_str())
    }

    pub(crate) fn has_expected_path(
        &self,
        config: &RepositoryConfig,
        library: &LibrarySnapshot,
    ) -> bool {
        let directory = config
            .skill_directories()
            .iter()
            .find(|directory| directory.key() == &self.directory);
        directory
            .zip(expected_entry_name(&self.skill, library))
            .is_some_and(|(directory, name)| {
                Path::new(directory.path().as_str()).join(name) == Path::new(self.path.as_str())
            })
    }

    pub(crate) fn path_is_missing(&self, target: &Target) -> bool {
        entry_identity(&self.path(target))
            .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    }

    pub(crate) fn ownership(
        &self,
        path: &Path,
        observed: &EntryFingerprint,
    ) -> Option<(EntryIdentity, bool)> {
        let identity = entry_identity(path).ok()?;
        check_removal_payload(path).ok()?;
        if identity.device != self.device || identity.inode != self.inode {
            return None;
        }
        if self.created.is_some() && birth_time(path) != self.created {
            return None;
        }
        let unchanged = content_digest(observed)? == self.digest;
        if unchanged || self.created.is_some() {
            Some((identity, unchanged))
        } else {
            None
        }
    }
}

/// Copy equivalence ignores administrative entries. A destructive operation must preserve them.
pub(crate) fn check_removal_payload(path: &Path) -> io::Result<()> {
    if !std::fs::symlink_metadata(path)?.file_type().is_dir() {
        return Ok(());
    }
    let mut directories = vec![path.to_owned()];
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            if entry.file_name() == ".git" {
                return Err(io::Error::other(
                    "the copy contains Git administrative entries",
                ));
            }
            if entry.file_type()?.is_dir() {
                directories.push(entry.path());
            }
        }
    }
    Ok(())
}

fn entry_identity(path: &Path) -> io::Result<EntryIdentity> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing entry parent"))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("missing entry name"))?;
    PhysicalDirectory::open(parent)?.entry_identity(name)
}

fn birth_time(path: &Path) -> Option<(u64, u32)> {
    let creation = std::fs::symlink_metadata(path).ok()?.created().ok()?;
    let duration = creation.duration_since(UNIX_EPOCH).ok()?;
    Some((duration.as_secs(), duration.subsec_nanos()))
}

fn content_digest(observed: &EntryFingerprint) -> Option<[u8; 32]> {
    let mut hash = Sha256::new();
    match observed {
        EntryFingerprint::Symlink(destination) => {
            hash.update(b"link");
            hash_bytes(&mut hash, destination.as_os_str().as_encoded_bytes());
        }
        EntryFingerprint::Directory(tree) => {
            hash.update(b"copy");
            for (path, entry) in &tree.entries {
                hash_bytes(&mut hash, path.as_os_str().as_encoded_bytes());
                match entry {
                    TreeEntry::Directory => hash.update(b"d"),
                    TreeEntry::File { bytes, executable } => {
                        hash.update([b'f', u8::from(*executable)]);
                        hash_bytes(&mut hash, bytes);
                    }
                    TreeEntry::Symlink { target } => {
                        hash.update(b"l");
                        hash_bytes(&mut hash, target.as_os_str().as_encoded_bytes());
                    }
                }
            }
        }
        _ => return None,
    }
    Some(hash.finalize().into())
}

fn hash_bytes(hash: &mut Sha256, bytes: &[u8]) {
    hash.update(bytes.len().to_le_bytes());
    hash.update(bytes);
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ScopeState {
    pub(crate) memberships: Vec<Membership>,
    pub(crate) entries: Vec<ManagedEntry>,
}

#[derive(Deserialize, Serialize)]
struct StateDocument<T> {
    version: u64,
    state: T,
}

pub(crate) struct StateSession {
    path: PathBuf,
    fingerprint: Fingerprint,
    pub(crate) state: ScopeState,
}

impl StateSession {
    /// Read-only views can display selections without ownership evidence.
    /// Reconciliation must use load() so it can report invalid state.
    pub(crate) fn recorded_memberships(target: &Target) -> Vec<Membership> {
        Self::load(target)
            .map(|session| session.state.memberships)
            .unwrap_or_default()
    }

    pub(crate) fn load(target: &Target) -> Result<Self, String> {
        let path = target.root().join(SKILLSET_STATE_PATH);
        let read =
            read_plain_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        if read.is_some() {
            verify_state_path(target, &path, false)?;
        }
        let (state, fingerprint) = match read {
            Some(bytes) => (parse_state(&bytes)?, Fingerprint::for_bytes(&bytes)),
            None => (ScopeState::default(), Fingerprint::Absent),
        };
        Ok(Self {
            path,
            state,
            fingerprint,
        })
    }

    pub(crate) fn revalidate(
        target: &Target,
        previous: &Result<Self, String>,
    ) -> Result<(), String> {
        match previous {
            Ok(session) => session.verify_current(target, false),
            Err(error) if Self::load(target).err().as_ref() == Some(error) => Ok(()),
            Err(_) => Err(STATE_CHANGED.to_owned()),
        }
    }

    fn verify_current(&self, target: &Target, writing: bool) -> Result<(), String> {
        if writing || self.fingerprint != Fingerprint::Absent {
            verify_state_path(target, &self.path, writing)?;
        }
        let current = read_plain_file(&self.path).map_err(|error| error.to_string())?;
        let fingerprint =
            current.map_or(Fingerprint::Absent, |bytes| Fingerprint::for_bytes(&bytes));
        if fingerprint != self.fingerprint {
            return Err(STATE_CHANGED.to_owned());
        }
        Ok(())
    }

    pub(crate) fn save(&self, target: &Target, state: &ScopeState) -> Result<(), String> {
        let changed = state != &self.state;
        self.verify_current(target, changed)?;
        if !changed {
            return Ok(());
        }
        let bytes = serde_saphyr::to_string(&StateDocument { version: 1, state })
            .map_err(|error| error.to_string())?;
        save_bytes(&self.path, bytes.as_bytes(), &self.fingerprint)
            .map_err(|error| error.to_string())?;
        Ok(())
    }
}

fn parse_state(bytes: &[u8]) -> Result<ScopeState, String> {
    let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
    let document: StateDocument<ScopeState> = parse_yaml(text).map_err(|issues| {
        issues
            .into_iter()
            .map(|issue| issue.message)
            .collect::<Vec<_>>()
            .join(", ")
    })?;
    if document.version != 1 {
        return Err(format!(
            "unsupported Skillset state version {}",
            document.version
        ));
    }
    validate_memberships(&document.state.memberships)?;
    validate_entries(&document.state.entries)?;
    Ok(document.state)
}

fn verify_state_path(target: &Target, path: &Path, require_ignore: bool) -> Result<(), String> {
    let Some(repository) = target.git_repository() else {
        return Ok(());
    };
    let facts = repository
        .facts_for(Path::new(SKILLSET_STATE_PATH))
        .map_err(|error| error.to_string())?;
    if facts.blocks_writes() {
        return Err(format!("{} is tracked or staged", path.display()));
    }
    if require_ignore && !facts.ignored {
        return Err(format!("{} must be ignored", path.display()));
    }
    Ok(())
}

fn validate_memberships(entries: &[Membership]) -> Result<(), String> {
    let mut memberships = BTreeSet::new();
    for membership in entries {
        if !memberships.insert((&membership.directory, &membership.id)) {
            return Err("duplicate Skillset state membership".to_owned());
        }
        if !membership.members.is_sorted_by(|left, right| left < right) {
            return Err("duplicate or unordered Skillset state member".to_owned());
        }
    }
    Ok(())
}

fn validate_entries(entries: &[ManagedEntry]) -> Result<(), String> {
    let mut paths = BTreeSet::new();
    for entry in entries {
        let path = entry.path.as_str();
        if !valid_entry_path(path) {
            return Err(format!("invalid Skillset state entry {path}"));
        }
        if !paths.insert(path) {
            return Err(format!("duplicate Skillset state entry {path}"));
        }
    }
    Ok(())
}

fn valid_entry_path(path: &str) -> bool {
    let Some((parent, _)) = path.rsplit_once('/') else {
        return false;
    };
    crate::config::is_valid_managed_path(parent)
        && !path
            .split('/')
            .any(|part| part == ".git" || part.starts_with(".skillator-"))
}
