use std::{fs, path::Path};

use serde::Deserialize;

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
        let mut all = vec!["--provider", &self.provider, "--model", &self.slug];
        if let Some(option) = &self.fast_option {
            all.extend(["--option", option]);
        }
        all.into_iter().map(String::from).collect()
    }

    /// Reads the provider list T3 Code keeps on disk, in the `caches` folder of `place::t3_home()`. The t3 command
    /// has no way to list providers yet, and these files are T3 Code's own, so anything unexpected in them is skipped.
    pub fn available(caches: &Path) -> Vec<BrainModel> {
        let mut files: Vec<_> = fs::read_dir(caches).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        files.retain(|file| file.extension().is_some_and(|kind| kind == "json"));
        files.sort();
        files
            .iter()
            .filter_map(|file| serde_json::from_slice::<Provider>(&fs::read(file).ok()?).ok())
            .filter(|provider| provider.enabled && provider.installed && provider.status == "ready")
            .flat_map(|provider| {
                let Provider { instance_id, display_name, models, .. } = provider;
                let provider_name = display_name.unwrap_or_else(|| instance_id.clone());
                models.into_iter().map(move |model| BrainModel {
                    provider: instance_id.clone(),
                    provider_name: provider_name.clone(),
                    fast_option: model.fast_option(),
                    name: model.name.unwrap_or_else(|| model.slug.clone()),
                    slug: model.slug,
                    is_legacy: model.is_legacy.unwrap_or(false),
                })
            })
            .collect()
    }

    /// Sonnet was the quickest in testing, and providers list the newest first. Otherwise take the first current model.
    pub fn preferred<'a>(models: &'a [BrainModel], saved: Option<&str>) -> Option<&'a BrainModel> {
        let first = |fits: &dyn Fn(&BrainModel) -> bool| models.iter().find(|model| fits(model));
        first(&|model| Some(model.id().as_str()) == saved)
            .or_else(|| first(&|model| model.slug.starts_with("claude-sonnet-") && model.provider == "claudeAgent"))
            .or_else(|| first(&|model| !model.is_legacy))
            .or_else(|| models.first())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Provider {
    instance_id: String,
    display_name: Option<String>,
    enabled: bool,
    installed: bool,
    status: String,
    models: Vec<Model>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    slug: String,
    name: Option<String>,
    is_legacy: Option<bool>,
    capabilities: Option<Capabilities>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capabilities {
    option_descriptors: Option<Vec<Descriptor>>,
}

#[derive(Deserialize)]
struct Descriptor {
    id: String,
    options: Option<Vec<Choice>>,
}

#[derive(Deserialize)]
struct Choice {
    id: String,
}

impl Model {
    fn fast_option(&self) -> Option<String> {
        let found = self.capabilities.as_ref()?.option_descriptors.as_ref()?.iter().find(|descriptor| {
            ["effort", "reasoningEffort", "thought_level"].contains(&descriptor.id.as_str())
                && descriptor.options.iter().flatten().any(|choice| choice.id == "low")
        })?;
        Some(format!("{}=low", found.id))
    }
}
