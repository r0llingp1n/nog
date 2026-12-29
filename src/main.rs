mod app;
mod git;
mod graph;
mod theme;
mod ui;
mod widgets;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use crossterm::event::{self, Event};
use crossterm::execute;
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use notify::{RecursiveMode, Watcher};
use ratatui::prelude::*;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return Ok(());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("nog {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    // First non-flag argument is the repo path; skip flag-like args so a stray
    // option (e.g. -V after a path) can't be misread as a path.
    let repo_path = match args.iter().skip(1).find(|a| !a.starts_with('-')) {
        Some(arg) => PathBuf::from(arg.as_str()),
        None => std::env::current_dir()
            .context("could not determine the current directory; pass a repo path explicitly")?,
    };

    let mut app = app::App::new(repo_path)?;

    // Set up file watcher on .git directory
    let (fs_tx, fs_rx) = mpsc::channel();
    let _watcher = setup_watcher(&app.repo_path, fs_tx);

    // Setup terminal
    terminal::enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    // Main loop
    let result = run_loop(&mut terminal, &mut app, &fs_rx);

    // Restore terminal
    terminal::disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    result
}

fn print_help() {
    println!(
        "Usage: nog [REPO]\n\
         \n\
         A terminal-based Git client.\n\
         \n\
         Options:\n\
         \n\
         -h, --help       Show this help message and exit\n\
         -V, --version    Show version information and exit\n\
         \n\
         Positional arguments:\n\
         \n\
         REPO             Path to the git repository\n\
                          (defaults to the current directory)\n\
         \n\
         Key bindings (graph view):\n\
         \n\
         j/k, \u{2191}/\u{2193}     Navigate commits\n\
         Space            Toggle quick view (commit detail + diff)\n\
         / ?              Search forward / backward\n\
         n / N            Next / previous match\n\
         c                Commit (stage, message, commit)\n\
         s                Stash view\n\
         p / P            Pull fast-forward / merge\n\
         f / F            Fetch with prune / fetch\n\
         b / B            Toggle branch filter / branch picker\n\
         w / r            Toggle worktrees / remote tips\n\
         g / G            Jump to first / last commit\n\
         Ctrl+f / PgDn    Page down\n\
         Ctrl+b / PgUp    Page up\n\
         q / Esc          Quit\n"
    );
}

fn setup_watcher(repo_path: &Path, tx: mpsc::Sender<()>) -> Option<notify::RecommendedWatcher> {
    // Watch the .git directory for changes (commits, refs, index, etc.)
    let git_dir = if let Ok(repo) = git::repo::open_repo(repo_path) {
        repo.path().to_path_buf()
    } else {
        return None;
    };

    // Also watch the workdir for index/staging changes
    let workdir = if let Ok(repo) = git::repo::open_repo(repo_path) {
        repo.workdir().map(|p| p.to_path_buf())
    } else {
        None
    };

    let mut watcher =
        notify::recommended_watcher(move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res {
                // Only trigger on modify/create/remove, skip access events
                use notify::EventKind;
                match event.kind {
                    EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_) => {
                        let _ = tx.send(());
                    }
                    _ => {}
                }
            }
        })
        .ok()?;

    // Watch .git (refs, HEAD, index changes)
    let _ = watcher.watch(&git_dir, RecursiveMode::Recursive);

    // Watch workdir non-recursively for top-level changes
    if let Some(wd) = workdir {
        let _ = watcher.watch(&wd, RecursiveMode::NonRecursive);
    }

    Some(watcher)
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut app::App,
    fs_rx: &mpsc::Receiver<()>,
) -> Result<()> {
    // Debounce: don't reload more than once per 500ms
    let mut last_reload: Option<Instant> = None;
    let mut pending_reload = false;
    let debounce = Duration::from_millis(500);

    loop {
        terminal.draw(|frame| ui::draw(frame, app))?;

        if event::poll(Duration::from_millis(250))? {
            if let Event::Key(key) = event::read()? {
                app.handle_key(key);
            }
        }

        // Check for filesystem changes (non-blocking drain).
        // Keep the pending flag set until a reload actually consumes it, so an
        // event arriving inside the debounce window is deferred, not dropped.
        while fs_rx.try_recv().is_ok() {
            pending_reload = true;
        }

        if pending_reload && last_reload.is_none_or(|t| t.elapsed() >= debounce) {
            app.refresh();
            last_reload = Some(Instant::now());
            pending_reload = false;
        }

        if app.should_quit {
            break;
        }
    }
    Ok(())
}
