use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::backends::{BackendKind, PermissionMode};

/// Top-level configuration loaded from `agentmux.toml` or `agents.toml`.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AppConfig {
    pub defaults: DefaultsConfig,
    pub agents: BTreeMap<String, AgentRoleConfig>,
    #[serde(skip)]
    pub base_dir: Option<PathBuf>,
    #[serde(skip)]
    pub loaded_from: Option<PathBuf>,
}

/// Global defaults applied when an agent role or request omits optional fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DefaultsConfig {
    pub permission: PermissionMode,
    pub timeout_sec: u64,
    pub isolate_state: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<BackendKind>,
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            permission: PermissionMode::ReadOnly,
            timeout_sec: 180,
            isolate_state: true,
            fallback: Vec::new(),
        }
    }
}

/// Definition of a reusable named agent role.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRoleConfig {
    pub description: Option<String>,
    pub backend: BackendKind,
    pub model: Option<String>,
    pub cli_agent: Option<String>,
    pub variant: Option<String>,
    pub permission: Option<PermissionMode>,
    pub prompt_file: Option<PathBuf>,
    pub system_prompt: Option<String>,
    pub timeout_sec: Option<u64>,
    pub isolate_state: Option<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fallback: Vec<BackendKind>,
}

impl AppConfig {
    /// Load configuration from an explicit path, `AGENTMUX_CONFIG`, local working
    /// directory (`agentmux.toml` / `agents.toml`), or user config directory.
    /// Returns default empty config when no implicit config file exists.
    pub fn load(explicit_path: Option<&Path>) -> Result<Self> {
        if let Some(path) = explicit_path {
            return Self::load_from_file(path);
        }

        if let Ok(env_path) = std::env::var("AGENTMUX_CONFIG") {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                return Self::load_from_file(Path::new(trimmed));
            }
        }

        for candidate in Self::candidate_paths() {
            if candidate.is_file() {
                return Self::load_from_file(&candidate);
            }
        }

        Ok(Self::default())
    }

    fn load_from_file(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file: {}", path.display()))?;
        let mut cfg: AppConfig = toml::from_str(&raw)
            .with_context(|| format!("Failed to parse TOML config: {}", path.display()))?;
        let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        cfg.base_dir = abs.parent().map(Path::to_path_buf);
        cfg.loaded_from = Some(abs);
        Ok(cfg)
    }

    fn candidate_paths() -> Vec<PathBuf> {
        let mut candidates = Vec::new();
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("agentmux.toml"));
            candidates.push(cwd.join("agents.toml"));
        }
        if let Some(cfg_dir) = user_config_dir() {
            candidates.push(cfg_dir.join("agentmux").join("agentmux.toml"));
            candidates.push(cfg_dir.join("agentmux").join("agents.toml"));
        }
        candidates
    }

    /// Resolve the system prompt for an agent role from `prompt_file` or inline `system_prompt`.
    pub fn resolve_role_prompt(&self, role: &AgentRoleConfig) -> Result<Option<String>> {
        if let Some(prompt_path) = &role.prompt_file {
            let resolved = if prompt_path.is_absolute() {
                prompt_path.clone()
            } else if let Some(base) = &self.base_dir {
                base.join(prompt_path)
            } else {
                prompt_path.clone()
            };
            let content = std::fs::read_to_string(&resolved).with_context(|| {
                format!(
                    "Failed to read agent prompt_file: {}",
                    resolved.display()
                )
            })?;
            return Ok(Some(content));
        }
        Ok(role.system_prompt.clone())
    }
}

fn user_config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return Some(PathBuf::from(appdata));
        }
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|h| h.join(".config")))
}

/// Cross-platform user home directory helper.
pub fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_example_config_and_resolves_prompt_file() {
        let dir = tempfile::tempdir().unwrap();
        let agents_dir = dir.path().join("agents");
        std::fs::create_dir_all(&agents_dir).unwrap();
        std::fs::write(agents_dir.join("reviewer.md"), "# Reviewer\nCheck bugs.").unwrap();

        let toml_path = dir.path().join("agentmux.toml");
        std::fs::write(
            &toml_path,
            r#"
[defaults]
permission = "read-only"
timeout_sec = 90

[agents.reviewer]
description = "Code reviewer"
backend = "opencode"
model = "opencode/big-pickle"
prompt_file = "agents/reviewer.md"
"#,
        )
        .unwrap();

        let cfg = AppConfig::load(Some(&toml_path)).unwrap();
        assert_eq!(cfg.defaults.timeout_sec, 90);
        let role = cfg.agents.get("reviewer").unwrap();
        assert_eq!(role.backend, BackendKind::Opencode);
        assert_eq!(role.model.as_deref(), Some("opencode/big-pickle"));
        let prompt = cfg.resolve_role_prompt(role).unwrap().unwrap();
        assert!(prompt.contains("# Reviewer"));
    }
}
