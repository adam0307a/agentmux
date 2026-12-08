//! Curated true-color TUI themes with persistent selection.
//!
//! Themes are switched live via `F7` / `Shift+F7` / `Ctrl+T` and saved to
//! `~/.agentmux/theme` (or `$AGENTMUX_HOME/theme`).

use std::path::{Path, PathBuf};

use ratatui::style::Color;

/// Available TUI color themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeKind {
    #[default]
    TokyoNight,
    CatppuccinMocha,
    GruvboxWarm,
    NordFrost,
    CyberpunkObsidian,
    RosePineMoon,
}

impl ThemeKind {
    /// Ordered list of all selectable themes.
    pub const ALL: [ThemeKind; 6] = [
        ThemeKind::TokyoNight,
        ThemeKind::CatppuccinMocha,
        ThemeKind::GruvboxWarm,
        ThemeKind::NordFrost,
        ThemeKind::CyberpunkObsidian,
        ThemeKind::RosePineMoon,
    ];

    /// Short human-readable label displayed in the header and status bar.
    pub fn display_name(self) -> &'static str {
        match self {
            ThemeKind::TokyoNight => "Tokyo Night",
            ThemeKind::CatppuccinMocha => "Catppuccin Mocha",
            ThemeKind::GruvboxWarm => "Gruvbox Warm",
            ThemeKind::NordFrost => "Nord Frost",
            ThemeKind::CyberpunkObsidian => "Cyberpunk Obsidian",
            ThemeKind::RosePineMoon => "Rose Pine Moon",
        }
    }

    /// Stable lowercase identifier persisted in `~/.agentmux/theme`.
    pub fn slug(self) -> &'static str {
        match self {
            ThemeKind::TokyoNight => "tokyo-night",
            ThemeKind::CatppuccinMocha => "catppuccin-mocha",
            ThemeKind::GruvboxWarm => "gruvbox-warm",
            ThemeKind::NordFrost => "nord-frost",
            ThemeKind::CyberpunkObsidian => "cyberpunk-obsidian",
            ThemeKind::RosePineMoon => "rose-pine-moon",
        }
    }

    /// Parses a slug or display name (case-insensitive), returning `None` if unknown.
    pub fn from_slug(s: &str) -> Option<Self> {
        let normalized = s.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|t| t.slug() == normalized || t.display_name().to_ascii_lowercase() == normalized)
    }

    /// 1-based position in `ThemeKind::ALL`.
    pub fn index_1_based(self) -> usize {
        Self::ALL
            .iter()
            .position(|&t| t == self)
            .unwrap_or(0)
            + 1
    }

    /// Cycles to the next (`forward == true`) or previous (`forward == false`) theme.
    pub fn cycle(self, forward: bool) -> Self {
        let len = Self::ALL.len();
        let idx = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        let next = if forward {
            (idx + 1) % len
        } else {
            (idx + len - 1) % len
        };
        Self::ALL[next]
    }

    /// Resolved 24-bit RGB palette for this theme.
    pub const fn palette(self) -> Theme {
        match self {
            ThemeKind::TokyoNight => Theme {
                bg_canvas: Color::Rgb(22, 24, 34),
                bg_surface: Color::Rgb(16, 17, 26),
                bg_elevated: Color::Rgb(30, 33, 48),
                border_dim: Color::Rgb(54, 60, 86),
                border_focus: Color::Rgb(122, 162, 247),
                accent: Color::Rgb(122, 162, 247),
                accent_alt: Color::Rgb(187, 154, 247),
                accent_cyan: Color::Rgb(125, 207, 255),
                text: Color::Rgb(205, 214, 244),
                text_muted: Color::Rgb(138, 147, 184),
                dim: Color::Rgb(86, 95, 137),
                ok: Color::Rgb(115, 218, 202),
                warn: Color::Rgb(224, 175, 104),
                err: Color::Rgb(247, 118, 142),
                select_bg: Color::Rgb(40, 45, 68),
                ink_dark: Color::Rgb(16, 17, 26),
                logo_agent: Color::Rgb(137, 180, 250),
                logo_agent_sh: Color::Rgb(64, 73, 112),
                logo_mux: Color::Rgb(187, 154, 247),
                logo_mux_sh: Color::Rgb(86, 70, 124),
            },
            ThemeKind::CatppuccinMocha => Theme {
                bg_canvas: Color::Rgb(30, 30, 46),
                bg_surface: Color::Rgb(24, 24, 37),
                bg_elevated: Color::Rgb(42, 43, 62),
                border_dim: Color::Rgb(69, 71, 90),
                border_focus: Color::Rgb(203, 166, 247),
                accent: Color::Rgb(203, 166, 247),
                accent_alt: Color::Rgb(245, 194, 231),
                accent_cyan: Color::Rgb(137, 220, 235),
                text: Color::Rgb(205, 214, 244),
                text_muted: Color::Rgb(166, 173, 200),
                dim: Color::Rgb(108, 112, 134),
                ok: Color::Rgb(166, 227, 161),
                warn: Color::Rgb(249, 226, 175),
                err: Color::Rgb(243, 139, 168),
                select_bg: Color::Rgb(49, 50, 68),
                ink_dark: Color::Rgb(17, 17, 27),
                logo_agent: Color::Rgb(203, 166, 247),
                logo_agent_sh: Color::Rgb(98, 79, 126),
                logo_mux: Color::Rgb(137, 220, 235),
                logo_mux_sh: Color::Rgb(67, 108, 120),
            },
            ThemeKind::GruvboxWarm => Theme {
                bg_canvas: Color::Rgb(40, 40, 40),
                bg_surface: Color::Rgb(29, 32, 33),
                bg_elevated: Color::Rgb(50, 48, 47),
                border_dim: Color::Rgb(80, 73, 69),
                border_focus: Color::Rgb(254, 128, 25),
                accent: Color::Rgb(254, 128, 25),
                accent_alt: Color::Rgb(250, 189, 47),
                accent_cyan: Color::Rgb(131, 165, 152),
                text: Color::Rgb(235, 219, 178),
                text_muted: Color::Rgb(189, 174, 147),
                dim: Color::Rgb(146, 131, 116),
                ok: Color::Rgb(184, 187, 38),
                warn: Color::Rgb(250, 189, 47),
                err: Color::Rgb(251, 73, 52),
                select_bg: Color::Rgb(60, 56, 54),
                ink_dark: Color::Rgb(29, 32, 33),
                logo_agent: Color::Rgb(250, 189, 47),
                logo_agent_sh: Color::Rgb(124, 93, 28),
                logo_mux: Color::Rgb(254, 128, 25),
                logo_mux_sh: Color::Rgb(128, 64, 18),
            },
            ThemeKind::NordFrost => Theme {
                bg_canvas: Color::Rgb(46, 52, 64),
                bg_surface: Color::Rgb(36, 41, 51),
                bg_elevated: Color::Rgb(59, 66, 82),
                border_dim: Color::Rgb(76, 86, 106),
                border_focus: Color::Rgb(136, 192, 208),
                accent: Color::Rgb(136, 192, 208),
                accent_alt: Color::Rgb(129, 161, 193),
                accent_cyan: Color::Rgb(143, 188, 187),
                text: Color::Rgb(236, 239, 244),
                text_muted: Color::Rgb(216, 222, 233),
                dim: Color::Rgb(124, 136, 158),
                ok: Color::Rgb(163, 190, 140),
                warn: Color::Rgb(235, 203, 139),
                err: Color::Rgb(191, 97, 106),
                select_bg: Color::Rgb(67, 76, 94),
                ink_dark: Color::Rgb(36, 41, 51),
                logo_agent: Color::Rgb(136, 192, 208),
                logo_agent_sh: Color::Rgb(67, 94, 108),
                logo_mux: Color::Rgb(129, 161, 193),
                logo_mux_sh: Color::Rgb(64, 80, 102),
            },
            ThemeKind::CyberpunkObsidian => Theme {
                bg_canvas: Color::Rgb(15, 17, 26),
                bg_surface: Color::Rgb(10, 11, 18),
                bg_elevated: Color::Rgb(23, 27, 42),
                border_dim: Color::Rgb(48, 54, 82),
                border_focus: Color::Rgb(0, 229, 255),
                accent: Color::Rgb(0, 229, 255),
                accent_alt: Color::Rgb(255, 71, 163),
                accent_cyan: Color::Rgb(128, 244, 255),
                text: Color::Rgb(230, 238, 255),
                text_muted: Color::Rgb(144, 160, 196),
                dim: Color::Rgb(84, 96, 130),
                ok: Color::Rgb(57, 255, 180),
                warn: Color::Rgb(255, 211, 61),
                err: Color::Rgb(255, 85, 114),
                select_bg: Color::Rgb(28, 36, 58),
                ink_dark: Color::Rgb(10, 11, 18),
                logo_agent: Color::Rgb(0, 229, 255),
                logo_agent_sh: Color::Rgb(0, 104, 126),
                logo_mux: Color::Rgb(255, 71, 163),
                logo_mux_sh: Color::Rgb(122, 34, 82),
            },
            ThemeKind::RosePineMoon => Theme {
                bg_canvas: Color::Rgb(35, 33, 54),
                bg_surface: Color::Rgb(25, 23, 36),
                bg_elevated: Color::Rgb(42, 39, 63),
                border_dim: Color::Rgb(68, 65, 90),
                border_focus: Color::Rgb(234, 154, 151),
                accent: Color::Rgb(234, 154, 151),
                accent_alt: Color::Rgb(196, 167, 231),
                accent_cyan: Color::Rgb(156, 207, 216),
                text: Color::Rgb(224, 222, 244),
                text_muted: Color::Rgb(144, 140, 170),
                dim: Color::Rgb(110, 106, 134),
                ok: Color::Rgb(62, 143, 176),
                warn: Color::Rgb(246, 193, 119),
                err: Color::Rgb(235, 111, 146),
                select_bg: Color::Rgb(57, 53, 82),
                ink_dark: Color::Rgb(25, 23, 36),
                logo_agent: Color::Rgb(234, 154, 151),
                logo_agent_sh: Color::Rgb(116, 76, 80),
                logo_mux: Color::Rgb(196, 167, 231),
                logo_mux_sh: Color::Rgb(96, 80, 118),
            },
        }
    }
}

/// Complete 24-bit color table consumed by the TUI renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub bg_canvas: Color,
    pub bg_surface: Color,
    pub bg_elevated: Color,
    pub border_dim: Color,
    pub border_focus: Color,
    pub accent: Color,
    pub accent_alt: Color,
    pub accent_cyan: Color,
    pub text: Color,
    pub text_muted: Color,
    pub dim: Color,
    pub ok: Color,
    pub warn: Color,
    pub err: Color,
    pub select_bg: Color,
    pub ink_dark: Color,
    pub logo_agent: Color,
    pub logo_agent_sh: Color,
    pub logo_mux: Color,
    pub logo_mux_sh: Color,
}

impl Default for Theme {
    fn default() -> Self {
        ThemeKind::default().palette()
    }
}

/// Returns the persistence path `~/.agentmux/theme` (or `$AGENTMUX_HOME/theme`).
pub fn theme_file_path() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("AGENTMUX_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("theme"));
        }
    }
    crate::config::home_dir().map(|h| h.join(".agentmux").join("theme"))
}

/// Loads the saved theme from disk, falling back to [`ThemeKind::TokyoNight`].
pub fn load_saved_theme() -> ThemeKind {
    theme_file_path()
        .map(|p| load_theme_from(&p))
        .unwrap_or_default()
}

/// Persists the selected theme to disk; errors are silently ignored so TUI UX never breaks.
pub fn save_theme(kind: ThemeKind) {
    if let Some(path) = theme_file_path() {
        let _ = save_theme_to(&path, kind);
    }
}

/// Loads a theme from an arbitrary file path, defaulting on missing/invalid content.
pub fn load_theme_from(path: &Path) -> ThemeKind {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| ThemeKind::from_slug(&raw))
        .unwrap_or_default()
}

/// Writes a theme slug to an arbitrary file path, creating parent directories if needed.
pub fn save_theme_to(path: &Path, kind: ThemeKind) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, format!("{}\n", kind.slug()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_cycles_and_roundtrips_slugs() {
        let mut cur = ThemeKind::TokyoNight;
        let mut visited = Vec::new();
        for _ in 0..ThemeKind::ALL.len() {
            visited.push(cur);
            let parsed = ThemeKind::from_slug(cur.slug()).expect("slug parses");
            assert_eq!(parsed, cur);
            cur = cur.cycle(true);
        }
        assert_eq!(cur, ThemeKind::TokyoNight);
        assert_eq!(visited.len(), 6);
        assert_eq!(ThemeKind::TokyoNight.cycle(false), ThemeKind::RosePineMoon);
        assert_eq!(ThemeKind::from_slug("unknown-theme"), None);
    }

    #[test]
    fn theme_persists_to_disk_and_reloads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(".agentmux").join("theme");
        assert_eq!(load_theme_from(&path), ThemeKind::TokyoNight);

        save_theme_to(&path, ThemeKind::CyberpunkObsidian).expect("save theme");
        assert_eq!(load_theme_from(&path), ThemeKind::CyberpunkObsidian);

        save_theme_to(&path, ThemeKind::GruvboxWarm).expect("overwrite theme");
        assert_eq!(load_theme_from(&path), ThemeKind::GruvboxWarm);
    }
}
