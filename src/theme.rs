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
            "graphite-slate" | "slate" => Some(ThemePreset::GraphiteSlate),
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
    pub bg_pill_key: Color,
    pub border_pane: Color,
    pub border_modal: Color,
    pub divider_subtle: Color,
    pub fg_primary: Color,
    pub fg_secondary: Color,
    pub fg_line_num: Color,
    pub fg_dark_on_pill: Color,
    pub icon_folder: Color,
    pub icon_selected: Color,
    pub badge_git_bg: Color,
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
    pub fn graphite() -> Self {
        Self {
            bg_canvas: Color::Rgb(18, 21, 25),       // #121519
            bg_header_bar: Color::Rgb(22, 26, 31),   // #161A1F
            bg_modal: Color::Rgb(38, 45, 53),        // #262D35
            bg_crumb_1: Color::Rgb(157, 180, 196),   // #9DB4C4
            bg_crumb_2: Color::Rgb(178, 194, 206),   // #B2C2CE
            bg_selection: Color::Rgb(59, 69, 82),    // #3B4552
            bg_visual_mark: Color::Rgb(42, 52, 65),
            bg_pill_key: Color::Rgb(142, 166, 184),  // #8EA6B8
            border_pane: Color::Rgb(84, 96, 110),    // #54606E
            border_modal: Color::Rgb(123, 137, 153), // #7B8999
            divider_subtle: Color::Rgb(50, 58, 68),  // #323A44
            fg_primary: Color::Rgb(220, 227, 234),   // #DCE3EA
            fg_secondary: Color::Rgb(154, 165, 177), // #9AA5B1
            fg_line_num: Color::Rgb(104, 116, 130),  // #687482
            fg_dark_on_pill: Color::Rgb(18, 21, 25), // #121519
            icon_folder: Color::Rgb(122, 162, 247),  // #7AA2F7 (Neovim sapphire)
            icon_selected: Color::Rgb(125, 207, 255),// #7DCFFF (electric sky-cyan)
            badge_git_bg: Color::Rgb(115, 218, 202), // #73DACA (vibrant mint-teal)
            status_enabled: Color::Rgb(158, 206, 106), // #9ECE6A
            icon_media: Color::Rgb(187, 154, 247),     // #BB9AF7 (vibrant lavender)
            syntax_keyword: Color::Rgb(187, 154, 247), // #BB9AF7 (purple keywords)
            syntax_string: Color::Rgb(158, 206, 106),  // #9ECE6A (emerald strings)
            syntax_type: Color::Rgb(224, 175, 104),    // #E0AF68 (warm gold types)
            syntax_func: Color::Rgb(122, 162, 247),    // #7AA2F7 (sapphire functions)
            exec_color: Color::Rgb(158, 206, 106),     // #9ECE6A
            symlink_color: Color::Rgb(125, 207, 255),  // #7DCFFF
            archive_color: Color::Rgb(224, 175, 104),  // #E0AF68
            warn: Color::Rgb(255, 158, 100),           // #FF9E64 (peach/orange)
            error: Color::Rgb(247, 118, 142),          // #F7768E (coral red)
        }
    }

    pub fn graphite_slate() -> Self {
        Self::graphite()
    }

    pub fn from_preset(preset: ThemePreset) -> Self {
        let mut t = Self::graphite_slate();
        match preset {
            ThemePreset::GraphiteSlate => t,
            ThemePreset::Graphite => {
                t.bg_canvas = Color::Rgb(20, 21, 23);
                t.bg_header_bar = Color::Rgb(27, 29, 32);
                t.bg_modal = Color::Rgb(36, 39, 44);
                t.bg_selection = Color::Rgb(46, 51, 58);
                t.bg_crumb_1 = Color::Rgb(138, 162, 182);
                t.bg_crumb_2 = Color::Rgb(162, 180, 196);
                t.bg_pill_key = Color::Rgb(127, 168, 201);
                t
            }
            ThemePreset::ArchBlue => {
                t.bg_pill_key = Color::Rgb(23, 147, 209);
                t.icon_selected = Color::Rgb(23, 147, 209);
                t.icon_folder = Color::Rgb(125, 175, 215);
                t
            }
            ThemePreset::CatppuccinMocha => {
                t.bg_canvas = Color::Rgb(30, 30, 46);
                t.bg_header_bar = Color::Rgb(24, 24, 37);
                t.bg_modal = Color::Rgb(49, 50, 68);
                t.bg_selection = Color::Rgb(69, 71, 90);
                t.bg_pill_key = Color::Rgb(137, 180, 250);
                t.badge_git_bg = Color::Rgb(166, 227, 161);
                t
            }
            ThemePreset::Gruvbox => {
                t.bg_canvas = Color::Rgb(40, 40, 40);
                t.bg_header_bar = Color::Rgb(29, 32, 33);
                t.bg_modal = Color::Rgb(60, 56, 54);
                t.bg_selection = Color::Rgb(80, 73, 69);
                t.fg_primary = Color::Rgb(235, 219, 178);
                t.bg_pill_key = Color::Rgb(250, 189, 47);
                t.badge_git_bg = Color::Rgb(184, 187, 38);
                t
            }
            ThemePreset::Nord => {
                t.bg_canvas = Color::Rgb(46, 52, 64);
                t.bg_header_bar = Color::Rgb(36, 41, 51);
                t.bg_modal = Color::Rgb(59, 66, 82);
                t.bg_selection = Color::Rgb(67, 76, 94);
                t.bg_pill_key = Color::Rgb(136, 192, 208);
                t.badge_git_bg = Color::Rgb(163, 190, 140);
                t
            }
            ThemePreset::Monochrome => {
                t.bg_canvas = Color::Rgb(17, 17, 18);
                t.bg_header_bar = Color::Rgb(24, 24, 26);
                t.bg_modal = Color::Rgb(38, 38, 42);
                t.bg_selection = Color::Rgb(54, 54, 58);
                t.bg_pill_key = Color::Rgb(207, 207, 210);
                t.badge_git_bg = Color::Rgb(180, 180, 184);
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
            .bg(self.bg_pill_key)
            .fg(self.fg_dark_on_pill)
            .add_modifier(Modifier::BOLD)
    }

    pub fn badge_keyhint(&self) -> Style {
        Style::default()
            .bg(self.bg_pill_key)
            .fg(self.fg_dark_on_pill)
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
            "md" | "txt" | "org" | "rst" => (self.badge_git_bg, self.fg_primary),
            "c" | "cpp" | "cc" | "h" | "hpp" | "go" | "java" | "kt" | "kts" => {
                (self.syntax_func, self.fg_primary)
            }
            "pdf" | "doc" | "docx" | "csv" => (self.error, self.fg_primary),
            _ if e.name.starts_with('.') => (self.fg_line_num, self.fg_secondary),
            _ => (self.fg_secondary, self.fg_primary),
        }
    }

    /// Vibrant Neovim-style accent color per sidebar bookmark.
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
