//! Stage a CLI candidate through the artifact's open directory handle.
use super::*;
use crate::materialization::TreeEntry;
use rustix::fs::Mode;
use std::ffi::OsStr;
use std::io;
use std::os::unix::fs::PermissionsExt;

pub(in crate::reconcile::transaction) enum Stage<'a> {
    Bytes(&'a [u8]),
    Link(&'a Path),
    Copy(&'a TreeSnapshot),
}

impl Stage<'_> {
    pub(super) fn write(&self, directory: &PhysicalDirectory, name: &OsStr) -> io::Result<()> {
        match self {
            Self::Bytes(bytes) => {
                let mut file = directory.create_file(name, Mode::from_bits_truncate(0o666))?;
                file.write_all(bytes)?;
                file.sync_all()
            }
            Self::Link(target) => directory.link(target, name),
            Self::Copy(tree) => write_tree(directory, name, tree),
        }
    }

    pub(super) fn matches(&self, candidate: &EntryFingerprint) -> bool {
        match (self, candidate) {
            (Self::Bytes(bytes), EntryFingerprint::File(current)) => *bytes == current,
            (Self::Link(target), EntryFingerprint::Symlink(current)) => *target == current,
            (Self::Copy(tree), EntryFingerprint::Directory(current)) => *tree == current,
            _ => false,
        }
    }
}

fn write_tree(parent: &PhysicalDirectory, name: &OsStr, tree: &TreeSnapshot) -> io::Result<()> {
    parent.create(name, Mode::from_bits_truncate(0o777))?;
    write_children(
        &parent.child(name)?,
        &mut tree.entries.iter().peekable(),
        Path::new(""),
    )
}

type Entries<'a> = std::iter::Peekable<std::collections::btree_map::Iter<'a, PathBuf, TreeEntry>>;

fn write_children(
    directory: &PhysicalDirectory,
    entries: &mut Entries<'_>,
    prefix: &Path,
) -> io::Result<()> {
    while entries
        .peek()
        .is_some_and(|(path, _)| path.parent() == Some(prefix))
    {
        let (path, entry) = entries.next().expect("a child entry was checked");
        let name = path.file_name().expect("snapshot child has a basename");
        match entry {
            TreeEntry::Directory => {
                directory.create(name, Mode::from_bits_truncate(0o777))?;
                write_children(&directory.child(name)?, entries, path)?;
            }
            TreeEntry::Symlink { target } => directory.link(target, name)?,
            TreeEntry::File { bytes, executable } => {
                write_file(directory, name, bytes, *executable)?
            }
        }
    }
    Ok(())
}

fn write_file(
    directory: &PhysicalDirectory,
    name: &OsStr,
    bytes: &[u8],
    executable: bool,
) -> io::Result<()> {
    let mut file = directory.create_file(name, Mode::RUSR | Mode::WUSR)?;
    file.write_all(bytes)?;
    let mode = if executable { 0o755 } else { 0o644 };
    file.set_permissions(fs::Permissions::from_mode(mode))
}
