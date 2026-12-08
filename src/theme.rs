use ratatui::style::{Color, Modifier, Style};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreset {
    GraphiteSlate,
    Graphite,
    ArchBlue,
    CatppuccinMocha,
    Gruvbox,
    Nord,
    Monochrome,
}

impl Default for ThemePreset {
    fn default() -> Self {
        Self::GraphiteSlate
    }
}

impl ThemePreset {
    pub const ALL: [ThemePreset; 7] = [
        ThemePreset::GraphiteSlate,
        ThemePreset::Graphite,
        ThemePreset::ArchBlue,
        ThemePreset::CatppuccinMocha,
        ThemePreset::Gruvbox,
        ThemePreset::Nord,
        ThemePreset::Monochrome,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThemePreset::GraphiteSlate => "Graphite Slate",
            ThemePreset::Graphite => "Graphite",
            ThemePreset::ArchBlue => "Arch Blue",
            ThemePreset::CatppuccinMocha => "Catppuccin Mocha",
            ThemePreset::Gruvbox => "Gruvbox",
            ThemePreset::Nord => "Nord",
            ThemePreset::Monochrome => "Monochrome",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "graphite-slate" | "slate" | "dmon" | "void" | "dmon-void" => Some(ThemePreset::GraphiteSlate),
            "graphite" => Some(ThemePreset::Graphite),
            "arch" | "arch-blue" | "archblue" => Some(ThemePreset::ArchBlue),
            "catppuccin" | "catppuccin-mocha" | "mocha" => Some(ThemePreset::CatppuccinMocha),
            "gruvbox" => Some(ThemePreset::Gruvbox),
            "nord" => Some(ThemePreset::Nord),
            "mono" | "monochrome" => Some(ThemePreset::Monochrome),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub bg_canvas: Color,
    pub bg_header_bar: Color,
    pub bg_modal: Color,
    pub bg_crumb_1: Color,
    pub bg_crumb_2: Color,
    pub bg_selection: Color,
    pub bg_visual_mark: Color,
    pub accent: Color,
    pub bg_keyhint: Color,
    pub border_pane: Color,
    pub border_modal: Color,
    pub divider_subtle: Color,
    pub fg_primary: Color,
    pub fg_secondary: Color,
    pub fg_line_num: Color,
    pub icon_folder: Color,
    pub icon_selected: Color,
    pub success: Color,
    pub status_enabled: Color,
    pub icon_media: Color,
    pub syntax_keyword: Color,
    pub syntax_string: Color,
    pub syntax_type: Color,
    pub syntax_func: Color,
    pub exec_color: Color,
    pub symlink_color: Color,
    pub archive_color: Color,
    pub warn: Color,
    pub error: Color,
}

impl Theme {
    /// Graphite surfaces with a muted Dmon accent and slate file icons.
    pub fn graphite() -> Self {
        Self {
            bg_canvas: Color::Rgb(9, 11, 14),
            bg_header_bar: Color::Rgb(16, 20, 25),
            bg_modal: Color::Rgb(24, 29, 36),
            bg_crumb_1: Color::Rgb(27, 33, 40),
            bg_crumb_2: Color::Rgb(34, 41, 49),
            bg_selection: Color::Rgb(37, 47, 39),
            bg_visual_mark: Color::Rgb(28, 36, 46),
            accent: Color::Rgb(179, 198, 141),
            bg_keyhint: Color::Rgb(31, 38, 45),
            border_pane: Color::Rgb(50, 58, 67),
            border_modal: Color::Rgb(104, 121, 84),
            divider_subtle: Color::Rgb(42, 50, 60),
            fg_primary: Color::Rgb(226, 232, 238),
            fg_secondary: Color::Rgb(158, 170, 182),
            fg_line_num: Color::Rgb(120, 133, 146),
            icon_folder: Color::Rgb(140, 167, 192),
            icon_selected: Color::Rgb(191, 211, 155),
            success: Color::Rgb(144, 181, 159),
            status_enabled: Color::Rgb(162, 186, 133),
            icon_media: Color::Rgb(178, 164, 197),
            syntax_keyword: Color::Rgb(177, 161, 195),
            syntax_string: Color::Rgb(155, 183, 143),
            syntax_type: Color::Rgb(201, 177, 134),
            syntax_func: Color::Rgb(143, 174, 201),
            exec_color: Color::Rgb(167, 188, 140),
            symlink_color: Color::Rgb(139, 179, 184),
            archive_color: Color::Rgb(194, 172, 133),
            warn: Color::Rgb(210, 179, 129),
            error: Color::Rgb(226, 149, 151),
        }
    }

    pub fn graphite_slate() -> Self {
        Self::graphite()
    }

    pub fn from_preset(preset: ThemePreset) -> Self {
        let mut t = Self::graphite_slate();
        match preset {
            ThemePreset::GraphiteSlate | ThemePreset::Graphite => t,
            ThemePreset::ArchBlue => {
                t.accent = Color::Rgb(23, 147, 209);
                t.icon_selected = Color::Rgb(23, 147, 209);
                t.icon_folder = Color::Rgb(125, 175, 215);
                t
            }
            ThemePreset::CatppuccinMocha => {
                t.bg_canvas = Color::Rgb(30, 30, 46);
                t.bg_header_bar = Color::Rgb(24, 24, 37);
                t.bg_modal = Color::Rgb(49, 50, 68);
                t.bg_selection = Color::Rgb(69, 71, 90);
                t.accent = Color::Rgb(137, 180, 250);
                t.success = Color::Rgb(166, 227, 161);
                t
            }
            ThemePreset::Gruvbox => {
                t.bg_canvas = Color::Rgb(40, 40, 40);
                t.bg_header_bar = Color::Rgb(29, 32, 33);
                t.bg_modal = Color::Rgb(60, 56, 54);
                t.bg_selection = Color::Rgb(80, 73, 69);
                t.fg_primary = Color::Rgb(235, 219, 178);
                t.accent = Color::Rgb(250, 189, 47);
                t.success = Color::Rgb(184, 187, 38);
                t
            }
            ThemePreset::Nord => {
                t.bg_canvas = Color::Rgb(46, 52, 64);
                t.bg_header_bar = Color::Rgb(36, 41, 51);
                t.bg_modal = Color::Rgb(59, 66, 82);
                t.bg_selection = Color::Rgb(67, 76, 94);
                t.accent = Color::Rgb(136, 192, 208);
                t.success = Color::Rgb(163, 190, 140);
                t
            }
            ThemePreset::Monochrome => {
                t.bg_canvas = Color::Rgb(17, 17, 18);
                t.bg_header_bar = Color::Rgb(24, 24, 26);
                t.bg_modal = Color::Rgb(38, 38, 42);
                t.bg_selection = Color::Rgb(54, 54, 58);
                t.accent = Color::Rgb(207, 207, 210);
                t.success = Color::Rgb(180, 180, 184);
                t
            }
        }
    }

    pub fn base_style(&self) -> Style {
        Style::default().bg(self.bg_canvas).fg(self.fg_primary)
    }

    pub fn bar_style(&self) -> Style {
        Style::default().bg(self.bg_header_bar).fg(self.fg_primary)
    }

    pub fn pane_border(&self, focused: bool) -> Style {
        if focused {
            Style::default().fg(self.border_modal)
        } else {
            Style::default().fg(self.border_pane)
        }
    }

    pub fn row_selected(&self) -> Style {
        Style::default()
            .bg(self.bg_selection)
            .fg(self.fg_primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn badge_primary(&self) -> Style {
        Style::default()
            .bg(self.bg_selection)
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    pub fn badge_keyhint(&self) -> Style {
        Style::default()
            .bg(self.bg_keyhint)
            .fg(self.accent)
            .add_modifier(Modifier::BOLD)
    }

    /// Neovim-inspired semantic `(icon_color, name_color)` for directory entries.
    pub fn entry_colors(&self, e: &crate::fs_ops::Entry) -> (Color, Color) {
        if e.is_symlink {
            return (self.symlink_color, self.symlink_color);
        }
        if e.is_dir {
            return (self.icon_folder, self.fg_primary);
        }
        if crate::fs_ops::is_image_file(&e.path) || crate::fs_ops::is_video_file(&e.path) {
            return (self.icon_media, self.icon_media);
        }
        if crate::fs_ops::is_archive_file(&e.path) {
            return (self.archive_color, self.archive_color);
        }
        if e.is_exec {
            return (self.exec_color, self.exec_color);
        }
        let ext = e
            .path
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "rs" | "toml" | "lock" => (self.warn, self.fg_primary),
            "py" | "lua" | "zig" => (self.syntax_type, self.fg_primary),
            "js" | "ts" | "jsx" | "tsx" | "vue" | "svelte" => (self.symlink_color, self.fg_primary),
            "json" | "yaml" | "yml" | "css" | "scss" => (self.syntax_keyword, self.fg_primary),
            "sh" | "bash" | "zsh" | "fish" | "ps1" => (self.exec_color, self.exec_color),
            "md" | "txt" | "org" | "rst" => (self.success, self.fg_primary),
            "c" | "cpp" | "cc" | "h" | "hpp" | "go" | "java" | "kt" | "kts" => {
                (self.syntax_func, self.fg_primary)
            }
            "pdf" | "doc" | "docx" | "csv" => (self.error, self.fg_primary),
            _ if e.name.starts_with('.') => (self.fg_line_num, self.fg_secondary),
            _ => (self.fg_secondary, self.fg_primary),
        }
    }

    /// Semantic accent color per sidebar bookmark.
    pub fn bookmark_color(&self, label: &str) -> Color {
        match label {
            "Home" => self.icon_folder,
            "Desktop" => self.symlink_color,
            "Documents" => self.syntax_type,
            "Downloads" => self.exec_color,
            "Music" => self.icon_media,
            "Pictures" | "Photo" => self.error,
            "Videos" => self.warn,
            _ => self.icon_folder,
        }
    }
}
