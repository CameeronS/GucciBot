use std::path::Path;

/// Sets up the folder the brain lives in so it wakes quickly. Claude loads every plugin and connector
/// each time it wakes, which more than doubled the wait, and a voice bot only needs T3 Code's own tools.
pub fn prepare(_folder: &Path, _home: &Path) -> std::io::Result<()> {
    todo!()
}
