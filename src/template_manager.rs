use crate::config;
use crate::models::MasterTemplate;
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

/// Turns a user-entered template name into a safe file stem: no path
/// separators, no characters Windows rejects, never empty.
pub fn sanitize_template_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.') { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == ' ' || c == '.');
    let cleaned: String = cleaned.chars().take(100).collect();
    if cleaned.is_empty() {
        "UnnamedTemplate".into()
    } else {
        cleaned
    }
}

/// Persists [`MasterTemplate`]s to/from disk as JSON.
#[derive(Debug, Clone)]
pub struct MasterTemplateManager {
    pub storage_dir: PathBuf,
}

impl MasterTemplateManager {
    pub fn new(storage_dir: Option<PathBuf>) -> Result<Self> {
        let storage_dir = storage_dir.unwrap_or_else(config::templates_dir);
        fs::create_dir_all(&storage_dir)
            .with_context(|| format!("creating templates folder {}", storage_dir.display()))?;
        Ok(Self { storage_dir })
    }

    pub fn path_for(&self, name: &str) -> PathBuf {
        self.storage_dir.join(format!("{}.json", sanitize_template_name(name)))
    }

    pub fn save(&self, template: &mut MasterTemplate) -> Result<PathBuf> {
        template.template_name = sanitize_template_name(&template.template_name);
        // Absolute golden path so the template works from any working dir.
        if let Ok(abs) = std::path::absolute(&template.golden_image_path) {
            template.golden_image_path = abs.to_string_lossy().into_owned();
        }
        let out = self.path_for(&template.template_name);
        let tmp = out.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(template)?)?;
        fs::rename(&tmp, &out)?; // atomic: never leaves a half-written template
        Ok(out)
    }

    pub fn load(&self, name: &str) -> Result<MasterTemplate> {
        let path = self.path_for(name);
        let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
        let mut t: MasterTemplate =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        let golden = Path::new(&t.golden_image_path);
        if golden.is_relative() {
            let candidate = config::base_dir().join(golden);
            if candidate.exists() {
                t.golden_image_path = candidate.to_string_lossy().into_owned();
            }
        }
        Ok(t)
    }

    /// Template names, most recently saved first.
    pub fn list_templates(&self) -> Vec<String> {
        let mut items: Vec<(std::time::SystemTime, String)> = fs::read_dir(&self.storage_dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension()?.to_str()? != "json" {
                    return None;
                }
                let stem = p.file_stem()?.to_str()?.to_string();
                let m = e.metadata().ok()?.modified().ok()?;
                Some((m, stem))
            })
            .collect();
        items.sort_by(|a, b| b.0.cmp(&a.0));
        items.into_iter().map(|(_, n)| n).collect()
    }

    pub fn latest_template(&self) -> Option<String> {
        self.list_templates().into_iter().next()
    }
}
