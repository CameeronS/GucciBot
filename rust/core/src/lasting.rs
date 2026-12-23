//! Files that are still there after the power went out, for what nobody has a second copy of.

use std::{
    fs::{self, File},
    io,
    path::Path,
};

use uuid::Uuid;

/// Moved into place at once, like any file here, but only once the disk has all of it.
pub fn write(file: &Path, data: &[u8]) -> io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let new = file.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let write = || {
        fs::write(&new, data)?;
        settle(&new)?;
        fs::rename(&new, file)
    };
    write().inspect_err(|_| _ = fs::remove_file(&new))?;
    settle_name(file);
    Ok(())
}

/// Waits until the disk has this file.
pub fn settle(file: &Path) -> io::Result<()> {
    // Windows only does it for a file that's open for writing.
    File::options().write(true).open(file)?.sync_all()
}

/// The same for its name in the folder. The file is in place already, so nothing has failed when this does.
pub fn settle_name(file: &Path) {
    if cfg!(unix)
        && let Some(folder) = file.parent()
        && let Err(error) = File::open(folder).and_then(|folder| folder.sync_all())
    {
        log::warn!("The disk may not have {} yet: {error}", file.display());
    }
}
