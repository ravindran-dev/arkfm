use ratatui::style::Color;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc::Sender, Arc};
use std::thread;
use std::time::{Duration, Instant};

use crate::app::BgEvent;

pub type HalfBlockRows = Vec<Vec<(Color, Color)>>;

pub fn is_kitty() -> bool {
    std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
        || std::env::var("TERM")
            .map(|t| {
                let l = t.to_lowercase();
                l.contains("kitty") || l.contains("ghostty")
            })
            .unwrap_or(false)
}

pub fn encode_png_bytes(path: &Path, max_w: u32, max_h: u32) -> Option<Vec<u8>> {
    // Fast path: small PNG files can be sent directly to Kitty with zero re-encoding
    if path
        .extension()
        .map(|e| e.eq_ignore_ascii_case("png"))
        .unwrap_or(false)
    {
        if let Ok(meta) = std::fs::metadata(path) {
            if meta.len() <= 6 * 1024 * 1024 {
                if let Ok(raw) = std::fs::read(path) {
                    return Some(raw);
                }
            }
        }
    }
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale='min({max_w},iw)':'min({max_h},ih)':force_original_aspect_ratio=decrease"),
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-compression_level",
            "1",
            "pipe:1",
        ])
        .output()
        .ok()?;
    if out.status.success() && !out.stdout.is_empty() {
        Some(out.stdout)
    } else {
        None
    }
}

fn b64_encode(data: &[u8]) -> Vec<u8> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = *chunk.get(1).unwrap_or(&0) as usize;
        let b2 = *chunk.get(2).unwrap_or(&0) as usize;
        out.push(T[b0 >> 2]);
        out.push(T[((b0 & 3) << 4) | (b1 >> 4)]);
        out.push(if chunk.len() > 1 { T[((b1 & 15) << 2) | (b2 >> 6)] } else { b'=' });
        out.push(if chunk.len() > 2 { T[b2 & 63] } else { b'=' });
    }
    out
}

pub fn kitty_delete(id: u32) {
    if !is_kitty() {
        return;
    }
    let mut out = std::io::stdout().lock();
    let _ = write!(out, "\x1b_Ga=d,d=i,i={id},q=2\x1b\\");
    let _ = out.flush();
}

pub fn fit_rect_aspect(box_rect: ratatui::layout::Rect, img_w: u32, img_h: u32) -> ratatui::layout::Rect {
    if img_w == 0 || img_h == 0 || box_rect.width == 0 || box_rect.height == 0 {
        return box_rect;
    }
    let bw = box_rect.width as f64;
    let bh = (box_rect.height as f64) * 2.0; // terminal cells are ~1:2 aspect ratio
    let scale = (bw / img_w as f64).min(bh / img_h as f64);
    let cols = ((img_w as f64 * scale).round() as u16).clamp(1, box_rect.width);
    let rows = (((img_h as f64 * scale) / 2.0).round() as u16).clamp(1, box_rect.height);
    let x = box_rect.x + (box_rect.width.saturating_sub(cols)) / 2;
    let y = box_rect.y + (box_rect.height.saturating_sub(rows)) / 2;
    ratatui::layout::Rect::new(x, y, cols, rows)
}

pub fn kitty_place(id: u32, png: &[u8], x: u16, y: u16, cols: u16, rows: u16) {
    if !is_kitty() || cols == 0 || rows == 0 || png.is_empty() {
        return;
    }
    let b64 = b64_encode(png);
    let mut out = std::io::stdout().lock();
    let _ = write!(out, "\x1b7\x1b[{};{}H", y + 1, x + 1);
    let total = b64.len();
    let mut off = 0;
    let mut first = true;
    while off < total {
        let end = (off + 4096).min(total);
        let more = if end < total { 1 } else { 0 };
        if first {
            let _ = write!(
                out,
                "\x1b_Ga=T,f=100,i={id},c={cols},r={rows},z=0,C=1,q=2,m={more};"
            );
            first = false;
        } else {
            let _ = write!(out, "\x1b_Gm={more};");
        }
        let _ = out.write_all(&b64[off..end]);
        let _ = out.write_all(b"\x1b\\");
        off = end;
    }
    let _ = write!(out, "\x1b8");
    let _ = out.flush();
}

pub fn probe_dimensions(path: &Path) -> Option<(u32, u32)> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
        ])
        .arg(path)
        .output()
        .ok()?;
    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let (w, h) = txt.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

pub fn probe_duration(path: &Path) -> f64 {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(path)
        .output();
    out.ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

pub fn decode_image_halfblocks(path: &Path, max_cols: u32, max_rows: u32) -> Option<HalfBlockRows> {
    let max_w = max_cols.max(8);
    let max_h = (max_rows * 2).max(8);
    let (src_w, src_h) = probe_dimensions(path).unwrap_or((max_w, max_h));
    if src_w == 0 || src_h == 0 {
        return None;
    }

    let scale = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64).min(1.0);
    let mut w = ((src_w as f64 * scale).round() as u32).max(2);
    let mut h = ((src_h as f64 * scale).round() as u32).max(2);
    if h % 2 != 0 {
        h += 1;
    }
    w = w.min(max_w);

    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={w}:{h}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "pipe:1",
        ])
        .output()
        .ok()?;

    if !out.status.success() || out.stdout.len() < (w * h * 3) as usize {
        return None;
    }
    Some(rgb_to_halfblocks(&out.stdout, w as usize, h as usize))
}

pub fn rgb_to_halfblocks(rgb: &[u8], w: usize, h: usize) -> HalfBlockRows {
    let mut rows = Vec::with_capacity(h / 2);
    for y in (0..h).step_by(2) {
        let mut row = Vec::with_capacity(w);
        for x in 0..w {
            let i1 = (y * w + x) * 3;
            let i2 = if y + 1 < h { ((y + 1) * w + x) * 3 } else { i1 };
            if i2 + 2 >= rgb.len() {
                break;
            }
            let top = Color::Rgb(rgb[i1], rgb[i1 + 1], rgb[i1 + 2]);
            let bot = Color::Rgb(rgb[i2], rgb[i2 + 1], rgb[i2 + 2]);
            row.push((top, bot));
        }
        rows.push(row);
    }
    rows
}

pub struct VideoSession {
    pub path: PathBuf,
    pub stop_flag: Arc<AtomicBool>,
    pub paused: bool,
    pub muted: bool,
    pub loop_play: bool,
    pub hwdec: bool,
    pub position: f64,
    pub duration: f64,
    pub cols: u32,
    pub rows: u32,
    audio_child: Option<Child>,
}

impl VideoSession {
    pub fn start(
        path: PathBuf,
        cols: u32,
        rows: u32,
        loop_play: bool,
        muted: bool,
        hwdec: bool,
        start_pos: f64,
        tx: Sender<BgEvent>,
    ) -> Self {
        let duration = probe_duration(&path);
        let mut sess = Self {
            path,
            stop_flag: Arc::new(AtomicBool::new(false)),
            paused: false,
            muted,
            loop_play,
            hwdec,
            position: start_pos,
            duration,
            cols: cols.max(16),
            rows: rows.max(8),
            audio_child: None,
        };
        sess.spawn_streams(start_pos, tx);
        sess
    }

    pub fn spawn_streams(&mut self, pos: f64, tx: Sender<BgEvent>) {
        self.stop_streams();
        self.stop_flag = Arc::new(AtomicBool::new(false));
        self.position = pos;

        if self.paused {
            return;
        }

        // Audio via mpv --no-video
        if !self.muted {
            let mut acmd = Command::new("mpv");
            acmd.args(["--no-video", "--really-quiet", &format!("--start={pos:.2}")]);
            if self.loop_play {
                acmd.arg("--loop=inf");
            }
            acmd.arg(&self.path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            self.audio_child = acmd.spawn().ok();
        }

        let (src_w, src_h) = probe_dimensions(&self.path).unwrap_or((640, 360));
        let max_w = self.cols.saturating_sub(4).max(16);
        let max_h = (self.rows.saturating_sub(6) * 2).max(16);
        let scale = (max_w as f64 / src_w.max(1) as f64).min(max_h as f64 / src_h.max(1) as f64).min(1.0);
        let w = ((src_w as f64 * scale).round() as u32).max(4);
        let mut h = ((src_h as f64 * scale).round() as u32).max(4);
        if h % 2 != 0 {
            h += 1;
        }

        let path = self.path.clone();
        let stop = self.stop_flag.clone();
        let loop_play = self.loop_play;
        let hwdec = self.hwdec;
        let frame_bytes = (w * h * 3) as usize;
        let fps = 18.0;
        let frame_dur = Duration::from_secs_f64(1.0 / fps);

        thread::spawn(move || {
            let mut cur_start = pos;
            loop {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let mut fcmd = Command::new("ffmpeg");
                fcmd.args(["-v", "error"]);
                if hwdec {
                    fcmd.args(["-hwaccel", "auto"]);
                }
                fcmd.args([
                    "-ss",
                    &format!("{cur_start:.2}"),
                    "-i",
                ])
                .arg(&path)
                .args([
                    "-vf",
                    &format!("fps={fps},scale={w}:{h}"),
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgb24",
                    "pipe:1",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());

                let Ok(mut child) = fcmd.spawn() else {
                    let _ = tx.send(BgEvent::ToastMsg {
                        message: "ffmpeg failed to start video".into(),
                        is_error: true,
                    });
                    break;
                };
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    break;
                };

                let mut buf = vec![0u8; frame_bytes];
                let mut t_start = Instant::now();
                let mut f_idx = 0u64;

                while !stop.load(Ordering::Relaxed) {
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    let rows = rgb_to_halfblocks(&buf, w as usize, h as usize);
                    let elapsed = cur_start + (f_idx as f64 / fps);
                    if tx
                        .send(BgEvent::VideoFrame {
                            rows,
                            position: elapsed,
                        })
                        .is_err()
                    {
                        break;
                    }
                    f_idx += 1;
                    let target = t_start + frame_dur * (f_idx as u32);
                    let now = Instant::now();
                    if target > now {
                        thread::sleep(target - now);
                    } else if now - target > Duration::from_millis(200) {
                        t_start = now - frame_dur * (f_idx as u32);
                    }
                }
                let _ = child.kill();
                let _ = child.wait();

                if !loop_play || stop.load(Ordering::Relaxed) {
                    break;
                }
                cur_start = 0.0;
            }
        });
    }

    pub fn stop_streams(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(mut c) = self.audio_child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for VideoSession {
    fn drop(&mut self) {
        self.stop_streams();
    }
}
