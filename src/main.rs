mod app;
mod config;
mod fs_ops;
mod input;
mod media;
mod preview;
mod theme;
mod ui;

use app::{App, BgEvent, ExternalCmd};
use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::style::Color;
use ratatui::Terminal;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start_dir = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let (tx, rx) = mpsc::channel::<BgEvent>();
    let mut app = App::new(start_dir, tx);

    let res = run_loop(&mut terminal, &mut app, &rx);

    media::kitty_delete(77);
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
    terminal.show_cursor()?;
    res
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    rx: &mpsc::Receiver<BgEvent>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut last_kitty: Option<(PathBuf, ratatui::layout::Rect)> = None;
    let mut transparency = FrostTransparency::default();
    while !app.should_quit {
        app.prune_toasts();
        app.tick_slideshow();
        app.tick_drives();
        app.tick_dir_watch();
        app.tick_theme();
        app.tick_preview();
        if let Ok(sz) = terminal.size() {
            app.term_size = (sz.width, sz.height);
        }
        while let Ok(bg) = rx.try_recv() {
            app.handle_bg_event(bg);
        }

        transparency.update(Some(&app.theme()))?;
        terminal.draw(|f| ui::draw(f, app))?;

        let next_key = app.kitty_target.as_ref().map(|(p, _, r)| (p.clone(), *r));
        if next_key != last_kitty {
            if last_kitty.is_some() {
                media::kitty_delete(77);
            }
            if let Some((_, png, rect)) = &app.kitty_target {
                media::kitty_place(77, png, rect.x, rect.y, rect.width, rect.height);
            }
            last_kitty = next_key;
        }

        if let Some(ext) = app.pending_external.take() {
            transparency.update(None)?;
            run_external(terminal, ext, app)?;
            continue;
        }

        let poll_ms = if app.pending_preview.is_some() { 15 } else { 50 };
        if event::poll(Duration::from_millis(poll_ms))? {
            match event::read()? {
                Event::Key(k) => input::handle_key(app, k),
                Event::Mouse(m) => input::handle_mouse(app, m),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Kitty applies opacity to the pane backgrounds without fading the text.
#[derive(Default)]
struct FrostTransparency {
    active: bool,
}

impl FrostTransparency {
    fn update(&mut self, theme: Option<&theme::Theme>) -> io::Result<()> {
        let pane_backgrounds = theme.and_then(|theme| theme.pane_backgrounds.map(|panes| (theme, panes)));
        if let Some((theme, [places, files, preview])) = pane_backgrounds {
            if self.active || std::env::var_os("KITTY_WINDOW_ID").is_none() {
                return Ok(());
            }
            let mut sequence = String::from("\x1b]30001\x1b\\\x1b]21");
            let backgrounds = [
                (theme.bg_canvas, "0.80"),
                (places, "0.82"),
                (files, "0.78"),
                (preview, "0.80"),
                (theme.bg_header_bar, "0.88"),
            ];
            for (index, (color, opacity)) in backgrounds.into_iter().enumerate() {
                if let Color::Rgb(r, g, b) = color {
                    sequence.push_str(&format!(
                        ";transparent_background_color{}=#{r:02x}{g:02x}{b:02x}@{opacity}",
                        index + 1
                    ));
                }
            }
            sequence.push_str("\x1b\\");
            let mut stdout = io::stdout().lock();
            stdout.write_all(sequence.as_bytes())?;
            self.active = true;
            stdout.flush()?;
        } else if self.active {
            let mut stdout = io::stdout().lock();
            stdout.write_all(b"\x1b]30101\x1b\\")?;
            self.active = false;
            stdout.flush()?;
        }
        Ok(())
    }
}

impl Drop for FrostTransparency {
    fn drop(&mut self) {
        let _ = self.update(None);
    }
}

fn run_external(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    ext: ExternalCmd,
    app: &mut App,
) -> Result<(), Box<dyn std::error::Error>> {
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen, DisableMouseCapture)?;
    terminal.show_cursor()?;

    let status = match ext {
        ExternalCmd::Editor { editor, file } => Command::new(&editor).arg(&file).status(),
        ExternalCmd::SudoEdit { file } => Command::new("sudoedit").arg(&file).status(),
    };
    if let Err(e) = status {
        app.toast(format!("External command failed: {e}"), true);
    }

    enable_raw_mode()?;
    execute!(terminal.backend_mut(), EnterAlternateScreen, EnableMouseCapture)?;
    terminal.clear()?;
    app.reload_dir();
    Ok(())
}
