use crate::theme::ThemePreset;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImagePreviewMode {
    Chafa,
    Ascii,
    MetadataOnly,
}

impl ImagePreviewMode {
    pub const ALL: [ImagePreviewMode; 3] = [
        ImagePreviewMode::Chafa,
        ImagePreviewMode::Ascii,
        ImagePreviewMode::MetadataOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ImagePreviewMode::Chafa => "chafa",
            ImagePreviewMode::Ascii => "ascii",
            ImagePreviewMode::MetadataOnly => "metadata-only",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SortBy {
    Name,
    Size,
    Modified,
    Extension,
}

impl SortBy {
    pub const ALL: [SortBy; 4] = [SortBy::Name, SortBy::Size, SortBy::Modified, SortBy::Extension];

    pub fn label(self) -> &'static str {
        match self {
            SortBy::Name => "Name",
            SortBy::Size => "Size",
            SortBy::Modified => "Modified",
            SortBy::Extension => "Extension",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "name" => Some(SortBy::Name),
            "size" => Some(SortBy::Size),
            "modified" | "date" | "time" => Some(SortBy::Modified),
            "ext" | "extension" => Some(SortBy::Extension),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme: ThemePreset,
    pub nerd_icons: bool,
    pub show_hidden: bool,
    pub show_borders: bool,
    pub pane_ratios: [u16; 3],
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: ThemePreset::Graphite,
            nerd_icons: true,
            show_hidden: false,
            show_borders: true,
            pane_ratios: [20, 35, 45],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BehaviorConfig {
    pub show_permissions: bool,
    pub show_size: bool,
    pub show_timestamps: bool,
    pub confirm_delete: bool,
    pub use_trash: bool,
    pub editor: String,
    pub image_preview: ImagePreviewMode,
}

impl Default for BehaviorConfig {
    fn default() -> Self {
        Self {
            show_permissions: false,
            show_size: true,
            show_timestamps: false,
            confirm_delete: true,
            use_trash: true,
            editor: std::env::var("EDITOR").unwrap_or_else(|_| "nvim".to_string()),
            image_preview: ImagePreviewMode::Chafa,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaConfig {
    pub image_viewer: String,
    pub video_player: String,
    pub mpv_loop: bool,
    pub mpv_mute: bool,
    pub mpv_hwdec: bool,
    pub slideshow_seconds: u64,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            image_viewer: "swayimg".to_string(),
            video_player: "mpv".to_string(),
            mpv_loop: false,
            mpv_mute: false,
            mpv_hwdec: true,
            slideshow_seconds: 2,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SortConfig {
    pub by: SortBy,
    pub dirs_first: bool,
    pub case_sensitive: bool,
    pub reverse: bool,
}

impl Default for SortConfig {
    fn default() -> Self {
        Self {
            by: SortBy::Name,
            dirs_first: true,
            case_sensitive: false,
            reverse: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TransferConfig {
    pub verify_after_copy: bool,
    pub atomic_staging: bool,
    pub two_phase_move: bool,
    pub auto_rollback_on_fail: bool,
    pub sync_on_commit: bool,
    pub check_free_space: bool,
    pub auto_popup_on_connect: bool,
    pub retry_count: u8,
    pub mount_timeout_secs: u64,
}

impl Default for TransferConfig {
    fn default() -> Self {
        Self {
            verify_after_copy: true,
            atomic_staging: true,
            two_phase_move: true,
            auto_rollback_on_fail: true,
            sync_on_commit: true,
            check_free_space: true,
            auto_popup_on_connect: true,
            retry_count: 2,
            mount_timeout_secs: 15,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub appearance: AppearanceConfig,
    pub behavior: BehaviorConfig,
    pub media: MediaConfig,
    pub sorting: SortConfig,
    pub transfer: TransferConfig,
    pub keybindings: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            appearance: AppearanceConfig::default(),
            behavior: BehaviorConfig::default(),
            media: MediaConfig::default(),
            sorting: SortConfig::default(),
            transfer: TransferConfig::default(),
            keybindings: default_keybindings(),
        }
    }
}

pub fn default_keybindings() -> BTreeMap<String, String> {
    let pairs = [
        ("move_down", "j"),
        ("move_up", "k"),
        ("parent_dir", "h"),
        ("enter_dir", "l"),
        ("top", "gg"),
        ("bottom", "G"),
        ("home", "~"),
        ("prev_dir", "-"),
        ("toggle_select", "Space"),
        ("visual_mode", "v"),
        ("select_all", "Ctrl+a"),
        ("copy", "yy"),
        ("cut", "dd"),
        ("paste", "pp"),
        ("rename", "cw"),
        ("new_file", "a"),
        ("new_dir", "A"),
        ("trash", "D"),
        ("perm_delete", "Shift+D"),
        ("filter", "/"),
        ("fuzzy_find", "Ctrl+f"),
        ("arch_menu", "x"),
        ("drives", "U"),
        ("photo_transfer", "P"),
        ("settings", ","),
        ("help", "?"),
        ("command_palette", ":"),
        ("toggle_hidden", "."),
        ("refresh", "r"),
        ("quit", "q"),
    ];
    pairs.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

pub const KEYBIND_META: &[(&str, &str, &str)] = &[
    ("move_down", "Navigation", "Move cursor down"),
    ("move_up", "Navigation", "Move cursor up"),
    ("parent_dir", "Navigation", "Go to parent directory"),
    ("enter_dir", "Navigation", "Enter directory / open file"),
    ("top", "Navigation", "Jump to top"),
    ("bottom", "Navigation", "Jump to bottom"),
    ("home", "Navigation", "Go to home (~)"),
    ("prev_dir", "Navigation", "Go to previous directory"),
    ("toggle_select", "Selection", "Toggle item selection"),
    ("visual_mode", "Selection", "Toggle visual range select"),
    ("select_all", "Selection", "Select all items"),
    ("copy", "File Ops", "Yank (copy) selected"),
    ("cut", "File Ops", "Cut selected"),
    ("paste", "File Ops", "Paste clipboard items"),
    ("rename", "File Ops", "Rename selected item"),
    ("new_file", "File Ops", "Create new file"),
    ("new_dir", "File Ops", "Create new directory"),
    ("trash", "File Ops", "Move to XDG Trash"),
    ("perm_delete", "File Ops", "Permanent delete"),
    ("filter", "Search", "Filter current directory"),
    ("fuzzy_find", "Search", "Recursive fuzzy search (fd/find)"),
    ("arch_menu", "Arch & Media", "Open Arch & Media tools menu"),
    ("drives", "Pendrives", "Pendrives & removable drives"),
    ("photo_transfer", "Transfer", "Photo & data transfer wizard"),
    ("toggle_hidden", "Appearance", "Toggle hidden files (.*)"),
    ("refresh", "Navigation", "Refresh directory & drives (r / F5)"),
    ("settings", "Settings", "Open Settings modal (F2 / ,)"),
    ("help", "Help", "Open shortcuts cheatsheet"),
    ("command_palette", "Help", "Open command palette"),
    ("quit", "Navigation", "Quit arkfm"),
];

impl Config {
    pub fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| ".".into())).join(".config")
            });
        base.join("arkfm").join("config.toml")
    }

    pub fn load() -> Self {
        let p = Self::path();
        let Ok(raw) = fs::read_to_string(&p) else {
            let cfg = Self::default();
            let _ = cfg.save();
            return cfg;
        };
        let mut cfg: Config = toml::from_str(&raw).unwrap_or_default();
        for (k, v) in default_keybindings() {
            cfg.keybindings.entry(k).or_insert(v);
        }
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let p = Self::path();
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        fs::write(&p, body).map_err(|e| e.to_string())
    }

    pub fn key_for(&self, action: &str) -> &str {
        self.keybindings.get(action).map(String::as_str).unwrap_or("")
    }

    pub fn matches(&self, action: &str, ev: KeyEvent) -> bool {
        let Some(bound) = self.keybindings.get(action) else {
            return false;
        };
        key_event_to_string(ev) == *bound
    }
}

pub fn key_event_to_string(ev: KeyEvent) -> String {
    let ctrl = ev.modifiers.contains(KeyModifiers::CONTROL);
    let alt = ev.modifiers.contains(KeyModifiers::ALT);

    let mut prefix = String::new();
    if ctrl {
        prefix.push_str("Ctrl+");
    }
    if alt {
        prefix.push_str("Alt+");
    }

    match ev.code {
        KeyCode::Char(' ') => format!("{prefix}Space"),
        KeyCode::Char(c) => {
            if ctrl || alt {
                format!("{prefix}{}", c.to_ascii_lowercase())
            } else {
                c.to_string()
            }
        }
        KeyCode::Up => format!("{prefix}Up"),
        KeyCode::Down => format!("{prefix}Down"),
        KeyCode::Left => format!("{prefix}Left"),
        KeyCode::Right => format!("{prefix}Right"),
        KeyCode::Enter => format!("{prefix}Enter"),
        KeyCode::Esc => format!("{prefix}Esc"),
        KeyCode::Tab => format!("{prefix}Tab"),
        KeyCode::BackTab => "Shift+Tab".to_string(),
        KeyCode::Backspace => format!("{prefix}Backspace"),
        KeyCode::Delete => format!("{prefix}Delete"),
        KeyCode::Home => format!("{prefix}Home"),
        KeyCode::End => format!("{prefix}End"),
        KeyCode::PageUp => format!("{prefix}PageUp"),
        KeyCode::PageDown => format!("{prefix}PageDown"),
        KeyCode::F(n) => format!("{prefix}F{n}"),
        _ => String::new(),
    }
}
