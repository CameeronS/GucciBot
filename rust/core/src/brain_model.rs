use std::path::Path;

/// One model from a provider that is set up in T3 Code.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BrainModel {
    pub provider: String,
    pub provider_name: String,
    pub slug: String,
    pub name: String,
    pub is_legacy: bool,
    /// The setting that makes it think least, so it answers fastest.
    pub fast_option: Option<String>,
}

impl BrainModel {
    pub fn id(&self) -> String {
        format!("{}/{}", self.provider, self.slug)
    }

    /// How the `t3` command is told to use it.
    pub fn arguments(&self) -> Vec<String> {
        todo!()
    }

    /// Reads the provider list T3 Code keeps on disk, in the `caches` folder of `place::t3_home()`. The t3 command
    /// has no way to list providers yet, and these files are T3 Code's own, so anything unexpected in them is skipped.
    pub fn available(_caches: &Path) -> Vec<BrainModel> {
        todo!()
    }

    /// Sonnet was the quickest in testing. Otherwise take the first current model.
    pub fn preferred<'a>(_models: &'a [BrainModel], _saved: Option<&str>) -> Option<&'a BrainModel> {
        todo!()
    }
}
