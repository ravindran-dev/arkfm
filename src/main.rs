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
use ratatui::Terminal;
use std::io;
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
    while !app.should_quit {
        app.prune_toasts();
        app.tick_slideshow();
        app.tick_drives();
        app.tick_dir_watch();
        app.tick_preview();
        if let Ok(sz) = terminal.size() {
            app.term_size = (sz.width, sz.height);
        }
        while let Ok(bg) = rx.try_recv() {
            app.handle_bg_event(bg);
        }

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
