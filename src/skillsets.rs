//! Library Skillset definitions and their conditional persistence.

mod scope;
pub(crate) use scope::{EffectiveScope, Membership, resolve_scope};
mod state;
pub(crate) use state::{ManagedEntry, ScopeState, StateSession, check_removal_payload};

use crate::config::{Fingerprint, parse_yaml, save_bytes};
use crate::domain::{SkillKey, SkillsetId};
use crate::library::LibrarySnapshot;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub(crate) const CATALOG_NAME: &str = "skillsets.yaml";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Skillset {
    pub(crate) id: SkillsetId,
    pub(crate) name: String,
    pub(crate) members: Vec<SkillKey>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Catalog(BTreeMap<SkillsetId, Skillset>);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CatalogDocument<T> {
    version: u64,
    skillsets: T,
}

impl Catalog {
    pub(crate) fn sets(&self) -> impl Iterator<Item = &Skillset> {
        self.0.values()
    }

    pub(crate) fn get(&self, id: &SkillsetId) -> Option<&Skillset> {
        self.0.get(id)
    }

    pub(crate) fn find(&self, selector: &str) -> Option<&Skillset> {
        if let Some(id) = selector.strip_prefix("id:") {
            return self.get(&SkillsetId::try_from(id.to_owned()).ok()?);
        }
        self.sets().find(|set| set.name == selector)
    }

    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(bytes).map_err(|error| error.to_string())?;
        let document: CatalogDocument<Vec<Skillset>> = parse_yaml(text).map_err(|issues| {
            issues
                .into_iter()
                .map(|issue| issue.message)
                .collect::<Vec<_>>()
                .join(", ")
        })?;
        if document.version != 1 {
            return Err(format!(
                "unsupported Skillset catalog version {}",
                document.version
            ));
        }
        let mut catalog = Self::default();
        for entry in document.skillsets {
            if catalog.get(&entry.id).is_some() {
                return Err(format!("duplicate Skillset identifier `{}`", entry.id));
            }
            catalog.insert(entry)?;
        }
        Ok(catalog)
    }

    pub(crate) fn render(&self) -> Result<String, String> {
        serde_saphyr::to_string(&CatalogDocument {
            version: 1,
            skillsets: self.sets().collect::<Vec<_>>(),
        })
        .map_err(|error| error.to_string())
    }

    pub(crate) fn edit(
        &mut self,
        id: Option<&SkillsetId>,
        name: String,
        members: Vec<SkillKey>,
    ) -> Result<SkillsetId, String> {
        let id = match id {
            Some(id) if self.get(id).is_some() => id.clone(),
            Some(id) => return Err(format!("unknown Skillset identifier `{id}`")),
            None => self.new_id()?,
        };
        self.insert(Skillset {
            id: id.clone(),
            name,
            members,
        })?;
        Ok(id)
    }

    pub(crate) fn delete(&mut self, id: &SkillsetId) -> bool {
        self.0.remove(id).is_some()
    }

    fn new_id(&self) -> Result<SkillsetId, String> {
        let mut random = File::open("/dev/urandom").map_err(|error| error.to_string())?;
        loop {
            let mut bytes = [0; 16];
            random
                .read_exact(&mut bytes)
                .map_err(|error| error.to_string())?;
            let id = SkillsetId::try_from(format!("{:032x}", u128::from_be_bytes(bytes)))
                .expect("hexadecimal random bytes form a valid identifier");
            if self.get(&id).is_none() {
                return Ok(id);
            }
        }
    }

    fn insert(&mut self, mut set: Skillset) -> Result<(), String> {
        validate_name(&set.name)?;
        if self
            .sets()
            .any(|existing| existing.name == set.name && existing.id != set.id)
        {
            return Err(format!("duplicate Skillset name `{}`", set.name));
        }
        set.members.sort();
        if set.members.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(format!("duplicate member in Skillset `{}`", set.name));
        }
        self.0.insert(set.id.clone(), set);
        Ok(())
    }
}

fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("A Skillset name is required".to_owned());
    }
    if name.trim() != name {
        return Err("Skillset names cannot have surrounding spaces".to_owned());
    }
    if name.starts_with("id:") {
        return Err("The `id:` prefix is reserved for Skillset selectors".to_owned());
    }
    if name.chars().any(char::is_control) {
        return Err("Skillset names cannot contain control characters".to_owned());
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CatalogSession {
    pub(crate) catalog: Catalog,
    pub(crate) path: PathBuf,
    pub(crate) read_only: bool,
    fingerprint: Fingerprint,
}

impl CatalogSession {
    pub(crate) fn local(home: &Path) -> Result<Self, String> {
        let home = home.canonicalize().map_err(|error| error.to_string())?;
        Self::load(home.join(".skillator").join(CATALOG_NAME), false)
    }

    pub(crate) fn load(path: PathBuf, read_only: bool) -> Result<Self, String> {
        let (catalog, fingerprint) = match read_plain_file(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?
        {
            Some(bytes) => (
                Catalog::parse(&bytes).map_err(|error| format!("{}: {error}", path.display()))?,
                Fingerprint::for_bytes(&bytes),
            ),
            None => (Catalog::default(), Fingerprint::Absent),
        };
        Ok(Self {
            catalog,
            path,
            read_only,
            fingerprint,
        })
    }

    pub(crate) fn unchanged(&self) -> Result<bool, String> {
        let current = read_plain_file(&self.path)
            .map_err(|error| format!("{}: {error}", self.path.display()))?
            .map_or(Fingerprint::Absent, |bytes| Fingerprint::for_bytes(&bytes));
        Ok(current == self.fingerprint)
    }

    pub(crate) fn validate_edit(
        &self,
        staged: &Catalog,
        library: &LibrarySnapshot,
    ) -> Result<(), String> {
        if self.read_only {
            return Err(
                "Follower Skillset definitions are read-only. Edit the catalog on the leader."
                    .to_owned(),
            );
        }
        if !self.unchanged()? {
            return Err(
                "Skillset catalog changed since it was loaded. Reopen it and retry.".to_owned(),
            );
        }
        validate_members(&self.catalog, staged, library)
    }

    pub(crate) fn save(&self, staged: &Catalog, library: &LibrarySnapshot) -> Result<(), String> {
        self.validate_edit(staged, library)?;
        if &self.catalog != staged {
            save_bytes(&self.path, staged.render()?.as_bytes(), &self.fingerprint)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

fn validate_members(
    original: &Catalog,
    staged: &Catalog,
    library: &LibrarySnapshot,
) -> Result<(), String> {
    for set in staged.sets() {
        let existing = original
            .get(&set.id)
            .map(|entry| entry.members.as_slice())
            .unwrap_or_default();
        if let Some(member) = set.members.iter().find(|member| {
            existing.binary_search(member).is_err() && library.resolve(member).is_none()
        }) {
            return Err(format!(
                "Skill is not registered and valid: {}:{}",
                member.source(),
                member.path()
            ));
        }
    }
    Ok(())
}

pub(crate) fn read_plain_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("missing parent directory"))?;
    let parent = match crate::fs_safety::PhysicalDirectory::open(parent) {
        Ok(parent) => parent,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::other("missing filename"))?;
    let mut file = match parent.read_file(name) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.nlink() != 1 {
        return Err(io::Error::other(
            "expected a regular file without hard links",
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppPaths, LibraryWorkflow, SkillSelector};
    use std::fs;

    #[test]
    fn catalog_preserves_identity_and_canonicalizes_members() {
        let mut catalog = Catalog::default();
        let members = ["z/skills:z", "a/skills:a"]
            .map(|selector| SkillSelector::parse(selector).unwrap().key().clone());
        let id = catalog
            .edit(None, "development".to_owned(), members.to_vec())
            .unwrap();
        assert!(
            catalog
                .edit(None, "development".to_owned(), vec![])
                .is_err()
        );
        assert!(
            catalog
                .edit(None, "duplicate".to_owned(), vec![members[0].clone(); 2])
                .is_err()
        );
        catalog
            .edit(Some(&id), "engineering".to_owned(), members.to_vec())
            .unwrap();
        let bytes = catalog.render().unwrap();
        assert_eq!(
            Catalog::parse(bytes.as_bytes()).unwrap().render().unwrap(),
            bytes
        );
        assert_eq!(catalog.find("engineering").unwrap().id, id);
        assert_eq!(
            catalog.get(&id).unwrap().members,
            [members[1].clone(), members[0].clone()]
        );
        assert!(catalog.delete(&id));
        assert_ne!(
            catalog
                .edit(None, "engineering".to_owned(), vec![])
                .unwrap(),
            id
        );
    }

    #[test]
    fn editing_a_catalog_validates_new_members_without_touching_scope_state() {
        let home = tempfile::tempdir().unwrap();
        let paths = AppPaths::new(home.path().to_owned());
        let skill = home.path().join(".skillator/library/tdd");
        fs::create_dir_all(&skill).unwrap();
        fs::write(
            skill.join("SKILL.md"),
            "---\nname: tdd\ndescription: Test\n---\n",
        )
        .unwrap();
        let library = || {
            let settings = LibraryWorkflow::load(&paths).unwrap();
            LibraryWorkflow::snapshot(&paths, &settings.config)
        };
        let session = CatalogSession::local(paths.home()).unwrap();
        let mut catalog = session.catalog.clone();
        let member = SkillSelector::parse("local/library:tdd")
            .unwrap()
            .key()
            .clone();
        let id = catalog
            .edit(None, "development".to_owned(), vec![member.clone()])
            .unwrap();
        session.validate_edit(&catalog, &library()).unwrap();
        assert!(!session.path.exists());
        session.save(&catalog, &library()).unwrap();
        assert!(session.save(&catalog, &library()).is_err());
        assert!(!home.path().join(".agents").exists());

        fs::remove_dir_all(skill).unwrap();
        let session = CatalogSession::local(paths.home()).unwrap();
        catalog
            .edit(Some(&id), "renamed".to_owned(), vec![member])
            .unwrap();
        session.save(&catalog, &library()).unwrap();
        let session = CatalogSession::local(paths.home()).unwrap();
        catalog
            .edit(Some(&id), "renamed".to_owned(), vec![])
            .unwrap();
        session.save(&catalog, &library()).unwrap();
        assert!(!home.path().join(".agents").exists());
    }
}
