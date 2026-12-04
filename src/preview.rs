use crate::config::{ImagePreviewMode, SortConfig};
use crate::fs_ops::{format_bytes, is_image_file, is_video_file, read_dir_sorted, Entry};
use crate::media::{decode_image_halfblocks, encode_png_bytes, is_kitty, probe_dimensions, HalfBlockRows};
use crate::theme::Theme;
use ratatui::style::Color;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone)]
pub enum PreviewContent {
    Text {
        filename: String,
        lines: Vec<(usize, Vec<(String, Color)>)>,
    },
    Directory {
        name: String,
        entries: Vec<Entry>,
    },
    Meta {
        title: String,
        lines: Vec<String>,
    },
    Image {
        title: String,
        meta: Vec<String>,
        rows: HalfBlockRows,
        png: Option<Vec<u8>>,
        dims_px: (u32, u32),
    },
    Empty(String),
}

pub fn mime_from_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "mp4" | "m4v" => Some("video/mp4"),
        "mkv" => Some("video/x-matroska"),
        "webm" => Some("video/webm"),
        "avi" => Some("video/x-msvideo"),
        "mov" => Some("video/quicktime"),
        "mpg" | "mpeg" => Some("video/mpeg"),
        "flv" => Some("video/x-flv"),
        "ts" | "mts" => Some("video/mp2t"),
        "wmv" => Some("video/x-ms-wmv"),
        "3gp" => Some("video/3gpp"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        "svg" => Some("image/svg+xml"),
        "avif" => Some("image/avif"),
        "tiff" | "tif" => Some("image/tiff"),
        "jxl" => Some("image/jxl"),
        "ico" => Some("image/x-icon"),
        "zip" => Some("application/zip"),
        "7z" => Some("application/x-7z-compressed"),
        "tar" => Some("application/x-tar"),
        "gz" | "tgz" => Some("application/gzip"),
        "xz" => Some("application/x-xz"),
        "zst" => Some("application/zstd"),
        "pdf" => Some("application/pdf"),
        _ => None,
    }
}

pub fn instant_placeholder(entry: &Entry) -> PreviewContent {
    let title = entry.name.clone();
    if entry.is_dir {
        return PreviewContent::Meta {
            title,
            lines: vec![
                "Type: Directory".into(),
                format!("Modified: {}", entry.formatted_time().trim()),
                "────────────────────────────────────────".into(),
                "Loading directory entries...".into(),
            ],
        };
    }
    let ext = entry.ext.to_lowercase();
    let mime = mime_from_ext(&ext).unwrap_or("application/octet-stream");
    let sz = format_bytes(entry.size);
    let hint = if is_video_file(&entry.path) {
        "Probing video stream... (Enter to play)"
    } else if is_image_file(&entry.path) {
        "Decoding image preview... (Enter to view)"
    } else {
        "Loading preview..."
    };
    PreviewContent::Meta {
        title,
        lines: vec![
            format!("MIME: {mime}   Size: {sz}"),
            format!("Modified: {}", entry.formatted_time().trim()),
            "────────────────────────────────────────".into(),
            hint.into(),
        ],
    }
}

pub fn load_preview(
    path: &Path,
    show_hidden: bool,
    sort: &SortConfig,
    img_mode: ImagePreviewMode,
    theme: &Theme,
) -> PreviewContent {
    let fname = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());

    if path.is_dir() {
        return match read_dir_sorted(path, show_hidden, sort) {
            Ok(entries) => PreviewContent::Directory {
                name: fname,
                entries: entries.into_iter().take(120).collect(),
            },
            Err(e) => PreviewContent::Empty(e),
        };
    }

    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let name_lc = fname.to_lowercase();

    if matches!(ext.as_str(), "zip" | "7z" | "tar" | "gz" | "xz" | "zst" | "bz2" | "tgz")
        || name_lc.ends_with(".tar.gz")
        || name_lc.ends_with(".tar.zst")
        || name_lc.ends_with(".tar.xz")
    {
        return archive_preview(path, fname);
    }

    if is_image_file(path) {
        return image_preview(path, fname, img_mode);
    }

    if is_video_file(path) {
        return video_preview(path, fname);
    }

    let Ok(mut f) = File::open(path) else {
        return PreviewContent::Empty("Cannot open file (permission denied)".to_string());
    };
    let mut head = [0u8; 4096];
    let n = f.read(&mut head).unwrap_or(0);
    if head[..n].contains(&0) {
        return binary_meta(path, fname);
    }

    let Ok(f2) = File::open(path) else {
        return PreviewContent::Empty("Cannot read file".to_string());
    };
    let reader = BufReader::new(f2);
    let mut lines = Vec::new();
    for (idx, line) in reader.lines().take(100).enumerate() {
        let Ok(raw) = line else { break };
        let clean = raw.replace('\t', "  ");
        let spans = highlight_spans(&clean, &ext, theme);
        lines.push((idx + 1, spans));
    }
    if lines.is_empty() {
        PreviewContent::Empty("(empty file)".to_string())
    } else {
        PreviewContent::Text {
            filename: fname,
            lines,
        }
    }
}

/// Token-level Neovim-style syntax highlighter for preview buffers.
fn highlight_spans(line: &str, ext: &str, theme: &Theme) -> Vec<(String, Color)> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("//")
        || trimmed.starts_with('#')
        || trimmed.starts_with("--")
        || trimmed.starts_with("/*")
    {
        return vec![(line.to_string(), theme.fg_line_num)];
    }
    if matches!(ext, "toml" | "ini" | "conf") && trimmed.starts_with('[') && trimmed.ends_with(']') {
        return vec![(line.to_string(), theme.syntax_type)];
    }

    let mut out: Vec<(String, Color)> = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let push = |out: &mut Vec<(String, Color)>, s: String, c: Color| {
        if let Some((last_s, last_c)) = out.last_mut() {
            if *last_c == c {
                last_s.push_str(&s);
                return;
            }
        }
        out.push((s, c));
    };

    while i < chars.len() {
        let ch = chars[i];
        // Inline line comment
        if (ch == '/' && i + 1 < chars.len() && chars[i + 1] == '/')
            || (ch == '#' && matches!(ext, "py" | "sh" | "bash" | "zsh" | "toml" | "yaml" | "yml" | "ps1"))
        {
            let rest: String = chars[i..].iter().collect();
            push(&mut out, rest, theme.fg_line_num);
            break;
        }
        // String literal
        if ch == '"' || ch == '\'' {
            let quote = ch;
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            push(&mut out, s, theme.syntax_string);
            continue;
        }
        // Identifier / keyword / type / function
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let is_macro = i < chars.len() && chars[i] == '!';
            let is_call = i < chars.len() && chars[i] == '(';
            let color = if is_macro {
                theme.symlink_color
            } else if is_keyword(&word) {
                theme.syntax_keyword
            } else if is_builtin_type(&word) || word.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                theme.syntax_type
            } else if is_call {
                theme.syntax_func
            } else {
                theme.fg_primary
            };
            push(&mut out, word, color);
            continue;
        }
        // Number literal
        if ch.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_') {
                i += 1;
            }
            let s: String = chars[start..i].iter().collect();
            push(&mut out, s, theme.warn);
            continue;
        }
        // Punctuation vs whitespace
        let col = if ch.is_whitespace() {
            theme.fg_primary
        } else {
            theme.fg_secondary
        };
        push(&mut out, ch.to_string(), col);
        i += 1;
    }
    out
}

fn is_keyword(w: &str) -> bool {
    matches!(
        w,
        "fn" | "pub"
            | "let"
            | "mut"
            | "const"
            | "static"
            | "struct"
            | "enum"
            | "impl"
            | "trait"
            | "type"
            | "for"
            | "in"
            | "while"
            | "loop"
            | "if"
            | "else"
            | "match"
            | "return"
            | "use"
            | "mod"
            | "crate"
            | "self"
            | "Self"
            | "async"
            | "await"
            | "where"
            | "def"
            | "class"
            | "import"
            | "from"
            | "as"
            | "export"
            | "function"
            | "var"
            | "val"
            | "fun"
            | "local"
            | "true"
            | "false"
            | "None"
            | "Some"
            | "Ok"
            | "Err"
    )
}

fn is_builtin_type(w: &str) -> bool {
    matches!(
        w,
        "u8" | "u16"
            | "u32"
            | "u64"
            | "usize"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "isize"
            | "f32"
            | "f64"
            | "bool"
            | "char"
            | "str"
            | "String"
            | "Vec"
            | "Option"
            | "Result"
            | "Path"
            | "PathBuf"
    )
}

fn archive_preview(path: &Path, title: String) -> PreviewContent {
    let name_lc = title.to_lowercase();
    let mut meta = vec![
        format!("Size: {}", fs::metadata(path).map(|m| format_bytes(m.len())).unwrap_or_default()),
        "────────────────────────────────".to_string(),
    ];
    let out = if name_lc.ends_with(".zip") {
        Command::new("unzip").args(["-Z", "-1"]).arg(path).output()
    } else if name_lc.ends_with(".7z") {
        Command::new("7z").args(["l", "-ba"]).arg(path).output()
    } else {
        Command::new("tar").arg("-tf").arg(path).output()
    };
    match out {
        Ok(o) if o.status.success() => {
            for l in String::from_utf8_lossy(&o.stdout).lines().take(60) {
                meta.push(l.to_string());
            }
        }
        _ => meta.push("(unable to list archive contents)".to_string()),
    }
    PreviewContent::Meta { title, lines: meta }
}

fn image_preview(path: &Path, title: String, mode: ImagePreviewMode) -> PreviewContent {
    let size = fs::metadata(path).map(|m| format_bytes(m.len())).unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mime = mime_from_ext(&ext)
        .map(str::to_string)
        .or_else(|| probe_cmd("file", &["-b", "--mime-type"], path))
        .unwrap_or_else(|| "image/*".into());
    let dims_px = probe_dimensions(path).unwrap_or((1, 1));
    let dims = if dims_px.0 > 1 {
        format!("{}x{}", dims_px.0, dims_px.1)
    } else {
        probe_cmd("identify", &["-format", "%wx%h"], path).unwrap_or_else(|| "unknown".into())
    };

    let meta = vec![
        format!("MIME: {mime}   Dims: {dims}   Size: {size}"),
        "Enter / Double-click: open inbuilt Image Viewer".to_string(),
    ];

    if mode == ImagePreviewMode::MetadataOnly {
        return PreviewContent::Meta { title, lines: meta };
    }

    if is_kitty() && mode == ImagePreviewMode::Chafa {
        if let Some(png) = encode_png_bytes(path, 720, 720) {
            return PreviewContent::Image {
                title,
                meta,
                rows: Vec::new(),
                png: Some(png),
                dims_px,
            };
        }
    }

    if let Some(rows) = decode_image_halfblocks(path, 52, 22) {
        if mode == ImagePreviewMode::Ascii {
            let mut ascii_lines = meta;
            ascii_lines.push("────────────────────────────────────────".to_string());
            for row in rows {
                let line: String = row
                    .into_iter()
                    .map(|(c1, _)| {
                        let Color::Rgb(r, g, b) = c1 else { return ' '; };
                        let lum = (r as u16 * 3 + g as u16 * 6 + b as u16) / 10;
                        match lum {
                            0..=32 => ' ',
                            33..=64 => '.',
                            65..=100 => ':',
                            101..=145 => '+',
                            146..=195 => '*',
                            196..=230 => '#',
                            _ => '@',
                        }
                    })
                    .collect();
                ascii_lines.push(line);
            }
            return PreviewContent::Meta { title, lines: ascii_lines };
        }
        return PreviewContent::Image {
            title,
            meta,
            rows,
            png: None,
            dims_px,
        };
    }

    PreviewContent::Meta { title, lines: meta }
}

fn video_preview(path: &Path, title: String) -> PreviewContent {
    let mut lines = Vec::new();
    let size = fs::metadata(path).map(|m| format_bytes(m.len())).unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mime = mime_from_ext(&ext)
        .map(str::to_string)
        .or_else(|| probe_cmd("file", &["-b", "--mime-type"], path))
        .unwrap_or_else(|| "video/*".into());
    lines.push(format!("MIME: {mime}   Size: {size}"));

    if let Ok(o) = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-probesize",
            "524288",
            "-analyzeduration",
            "500000",
            "-show_entries",
            "format=duration,bit_rate:stream=codec_name,width,height,codec_type",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(path)
        .output()
    {
        if o.status.success() {
            lines.push("────────────────────────────────────────".to_string());
            for l in String::from_utf8_lossy(&o.stdout).lines().take(16) {
                lines.push(l.to_string());
            }
        }
    }
    lines.push("────────────────────────────────────────".to_string());
    lines.push("Hint: Enter/Double-click to play in video player".to_string());
    PreviewContent::Meta { title, lines }
}

fn binary_meta(path: &Path, title: String) -> PreviewContent {
    let size = fs::metadata(path).map(|m| format_bytes(m.len())).unwrap_or_default();
    let desc = probe_cmd("file", &["-b"], path).unwrap_or_else(|| "Binary file".into());
    let mime = probe_cmd("file", &["-b", "--mime-type"], path).unwrap_or_else(|| "application/octet-stream".into());
    PreviewContent::Meta {
        title,
        lines: vec![
            format!("MIME: {mime}"),
            format!("Size: {size}"),
            format!("Type: {desc}"),
        ],
    }
}

fn probe_cmd(bin: &str, args: &[&str], path: &Path) -> Option<String> {
    let o = Command::new(bin).args(args).arg(path).output().ok()?;
    if o.status.success() {
        Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        None
    }
}
