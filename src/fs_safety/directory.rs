//! Descriptor-relative operations on physical directories.
use rustix::fs::{self, AtFlags, Dir, Mode, OFlags, RenameFlags, Stat};
use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

pub(crate) struct PhysicalDirectory(std::fs::File);

impl PhysicalDirectory {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let mut components = path.components();
        if components.next() != Some(Component::RootDir) {
            return Err(io::Error::other("expected an absolute directory path"));
        }
        let root = fs::open("/", directory_flags(), Mode::empty())?;
        let mut dir = Self(root.into());
        for component in components {
            let Component::Normal(name) = component else {
                return Err(io::Error::other("directory path is not canonical"));
            };
            dir = dir.child(name)?;
        }
        Ok(dir)
    }

    pub(crate) fn child(&self, name: &OsStr) -> io::Result<Self> {
        let fd = fs::openat(&self.0, name, directory_flags(), Mode::empty())?;
        Ok(Self(fd.into()))
    }

    pub(crate) fn create(&self, name: &OsStr, mode: Mode) -> io::Result<()> {
        fs::mkdirat(&self.0, name, mode)?;
        Ok(())
    }

    pub(crate) fn identity(&self) -> io::Result<EntryIdentity> {
        self.0
            .metadata()
            .map(|metadata| EntryIdentity::from_metadata(&metadata))
    }

    pub(crate) fn is_at(&self, path: &Path) -> bool {
        self.identity().is_ok_and(|expected| {
            Self::open(path)
                .and_then(|dir| dir.identity())
                .is_ok_and(|current| current == expected)
        })
    }

    pub(crate) fn move_child(
        &self,
        source: &OsStr,
        destination: &Self,
        name: &OsStr,
    ) -> io::Result<()> {
        fs::renameat_with(
            &self.0,
            source,
            &destination.0,
            name,
            RenameFlags::NOREPLACE,
        )?;
        Ok(())
    }

    pub(crate) fn remove_verified(&self, name: &OsStr, expected: EntryIdentity) -> io::Result<()> {
        self.require_child(name, expected)?;
        if expected.is_directory() {
            self.clear_directory(name, expected)?;
            self.require_child(name, expected)?;
            fs::unlinkat(&self.0, name, AtFlags::REMOVEDIR)?;
        } else {
            fs::unlinkat(&self.0, name, AtFlags::empty())?;
        }
        Ok(())
    }

    pub(crate) fn remove_empty(&self, name: &OsStr, expected: EntryIdentity) -> io::Result<()> {
        self.require_child(name, expected)?;
        fs::unlinkat(&self.0, name, AtFlags::REMOVEDIR)?;
        Ok(())
    }

    fn require_child(&self, name: &OsStr, expected: EntryIdentity) -> io::Result<()> {
        if self.entry_identity(name)? != expected {
            return Err(io::Error::other("entry identity changed"));
        }
        Ok(())
    }

    fn entry_identity(&self, name: &OsStr) -> io::Result<EntryIdentity> {
        let stat = fs::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
        Ok(EntryIdentity::from_stat(stat))
    }

    fn clear_directory(&self, name: &OsStr, expected: EntryIdentity) -> io::Result<()> {
        let child = self.child(name)?;
        if child.identity()? != expected {
            return Err(io::Error::other("directory changed before cleanup"));
        }
        for entry in Dir::read_from(&child.0)? {
            let entry = entry?;
            let name = OsStr::from_bytes(entry.file_name().to_bytes());
            if name != "." && name != ".." {
                child.remove_verified(name, child.entry_identity(name)?)?;
            }
        }
        Ok(())
    }
}

fn directory_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntryIdentity {
    pub(crate) device: u64,
    pub(crate) inode: u64,
    mode: u32,
    directory: bool,
}

impl EntryIdentity {
    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        std::fs::symlink_metadata(path).map(|metadata| Self::from_metadata(&metadata))
    }

    fn from_metadata(metadata: &std::fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            mode: metadata.mode(),
            directory: metadata.is_dir(),
        }
    }

    // Unix targets differ in the sizes of these fields. Match MetadataExt.
    #[allow(clippy::unnecessary_cast)]
    fn from_stat(stat: Stat) -> Self {
        Self {
            device: stat.st_dev as u64,
            inode: stat.st_ino as u64,
            mode: stat.st_mode as u32,
            directory: fs::FileType::from_raw_mode(stat.st_mode) == fs::FileType::Directory,
        }
    }

    fn is_directory(self) -> bool {
        self.directory
    }
}
