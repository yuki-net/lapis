use std::path::{Path, PathBuf};

use crate::editor_core::ProjectId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    id: ProjectId,
    root: PathBuf,
    display_name: String,
    #[serde(default)]
    additional_sources: Vec<PathBuf>,
}

impl Project {
    pub fn new(id: ProjectId, root: PathBuf) -> Self {
        let display_name = root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Workspace")
            .to_owned();
        Self {
            id,
            root,
            display_name,
            additional_sources: Vec::new(),
        }
    }

    pub fn id(&self) -> &ProjectId {
        &self.id
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn display_name(&self) -> &str {
        &self.display_name
    }

    pub fn sources(&self) -> impl Iterator<Item = &PathBuf> {
        std::iter::once(&self.root).chain(&self.additional_sources)
    }

    pub fn register_source(&mut self, root: PathBuf) {
        if !self.sources().any(|source| source == &root) {
            self.additional_sources.push(root);
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceRole {
    #[default]
    Primary,
    Sub,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_sources_deduplicate_registered_roots() {
        let mut project = Project::new(ProjectId::new("p"), "one".into());
        project.register_source("two".into());
        project.register_source("two".into());
        assert_eq!(project.sources().count(), 2);
    }
}
