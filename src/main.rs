// ported from neboto-tui src/main.rs @ d483900 (run loop and status bar; the
// per-service sub-tab routing and lens overlays are not carried over)
mod clipboard;
mod app;
mod audit;
mod azure;
mod bookmarks;
mod cli;
mod commands;
mod config;
mod debug_log;
mod demo;
mod editor;
mod error;
mod event;
mod export;
mod headless;
mod keycast;
mod lazy;
mod macros;
mod open;
mod paths;
mod search;
mod sections;
mod cards;
mod browser;
mod split;
mod tui;
mod ui;
mod update_check;

use app::App;
use error::Result;
use event::{handle_terminal_events, handle_tick_events, EventHandler};
use ratatui::layout::{Alignment, Constraint, Direction, Layout};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use std::time::Duration;
use tui::Tui;
use ui::layout::AppLayout;
use ui::theme;
use ui::widgets::{
    banner, command_picker, details_pane, help_overlay, jump_list, key_picker, keycast_box, location_selector, macro_picker,
    message_log, resource_list, search_bar, service_selector, service_tabs, splash,
    subscription_selector, subtab_bar,
};

fn main() -> Result<()> {
    // Parse CLI args before the runtime so `--help`/`--version` exit immediately.
    let cli = <cli::Cli as clap::Parser>::parse();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to build tokio runtime");
    // `--debug FILE`: on before any pipeline is built, so every request
    // is in it. A file that can't be opened stops here, before the TUI.
    if let Some(path) = &cli.debug {
        if let Err(e) = debug_log::init(path) {
            eprintln!("nebaz: --debug {}: {e}", path.display());
            std::process::exit(2);
        }
    }
    // `open` / `--bookmark` name a place: check it before the TUI takes the
    // screen, so a typo exits with the reason (code 2, like a bad `get`).
    if let Err(e) = check_startup_place(&cli) {
        eprintln!("nebaz: {e}");
        std::process::exit(2);
    }
    // A subcommand (`nebaz ls vm …`) runs once and prints: no terminal
    // setup, no raw mode (#44). `open` is the one that opens the TUI.
    if cli.command.is_some() && !matches!(cli.command, Some(cli::Command::Open(_))) {
        let code = runtime.block_on(headless::run(cli));
        std::process::exit(code);
    }
    runtime.block_on(run(cli))
}

fn check_startup_place(cli: &cli::Cli) -> std::result::Result<(), String> {
    if let Some(cli::Command::Open(args)) = &cli.command {
        if cli.at.is_some() || cli.bookmark.is_some() {
            return Err("open: can't be combined with --bookmark".into());
        }
        open::plan(args)?;
    }
    if let Some(name) = &cli.bookmark {
        open::pick_bookmark(&bookmarks::load(), name)?;
    }
    Ok(())
}

async fn run(cli: cli::Cli) -> Result<()> {
    // Anything that fails here fails before the TUI opens: a missing `az`
    // (with the install link), an unsupported credential source, an unknown
    // --subscription (listing the known ones). Not being logged in is not
    // a failure — the TUI opens with the auth line.
    let mut app = match App::new(cli).await {
        Ok(app) => app,
        Err(e) => {
            eprintln!("nebaz: {}", e);
            std::process::exit(1);
        }
    };
    app.arm_startup_macro();

    let mut tui = Some(Tui::new()?);
    let mut event_handler = EventHandler::new();
    let mut event_tx = event_handler.sender();

    spawn_input_tasks(&event_tx);

    // Trigger initial resource load — only if a startup service is set.
    if app.current_service.is_some() && !app.macro_supersedes_startup_load() {
        app.load_service_resources();
    }
    // `--at` (a pane split out with `|`), `open`, `--bookmark`: go there.
    app.restore_startup_location(&event_tx);
    app.spawn_subscription_info_fetch(&event_tx);
    App::trigger_locations(&mut app, &event_tx);
    // Once-a-day "newer release" check (ADR 0008): the TUI only, never the
    // headless subcommands (they return before here); gated on config, env
    // and CI inside.
    app.spawn_update_check(&event_tx);

    while app.running {
        if app.should_load_resources() {
            app.load_resources_async(&event_tx);
        }

        // `$EDITOR` needs the TUI fully torn down so the child owns the TTY.
        if app.editor_requested {
            app.editor_requested = false;
            let saved_selected_resource_id = app.get_selected_resource_id();
            if let Some(mut current_tui) = tui.take() {
                if let Err(e) = current_tui.restore() {
                    app.error_message = Some(format!("Failed to restore terminal: {}", e));
                    tui = Some(current_tui);
                } else {
                    drop(event_handler);
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    drop(current_tui);

                    if let Err(e) = app.open_in_editor() {
                        app.error_message = Some(e.to_string());
                    }

                    // Clear stdin so the editor's trailing keys don't land here.
                    use crossterm::event::{poll, read};
                    for _ in 0..10 {
                        while poll(Duration::from_millis(0)).unwrap_or(false) {
                            let _ = read();
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }

                    tui = match Tui::new() {
                        Ok(mut t) => {
                            let _ = t.terminal().clear();
                            let _ = t.terminal().hide_cursor();
                            Some(t)
                        }
                        Err(_) => break,
                    };

                    // The event channel was torn down mid-stream: a load in
                    // flight will never complete, so reset and re-serve.
                    app.loading = false;
                    app.loading_started = false;
                    app.loading_progress = None;
                    app.loading_complete = false;
                    app.watch_staging = None;
                    app.search_active = false;

                    event_handler = EventHandler::new();
                    event_tx = event_handler.sender();
                    while poll(Duration::from_millis(0)).unwrap_or(false) {
                        let _ = read();
                    }
                    spawn_input_tasks(&event_tx);

                    app.load_service_resources();
                    if let Some(id) = &saved_selected_resource_id {
                        app.restore_selection_by_id(id);
                    }
                }
            }
        }

        // Macro recording / playback, before the draw so the chips are current.
        app.macro_tick(&event_tx);
        // Keycast (`--show-keys`): name the key just dispatched by what it
        // changed. After the macro pass, so a replayed step shows too.
        app.keycast_tick();
        // Flat detail view: fire the lazy sections once per focused
        // resource and keep the tab bar on the section under the cursor.
        app.flat_tick(&event_tx);
        // An armed `X`: fire its lazy sections, write once they land.
        app.export_tick(&event_tx);
        // The ownership ribbon: the focused row's group deployments, once.
        app.ownership_tick(&event_tx);

        if let Some(ref mut t) = tui {
            if std::mem::take(&mut app.redraw_requested) {
                let _ = t.terminal().clear();
            }
            t.terminal().draw(|frame| render_app(&app, frame))?;
        }

        // Search filtering runs after the draw so the typed char shows first.
        app.process_pending_search();
        app.record_message_history();
        app.clear_expired_success_message();

        if let Some(event) = event_handler.next().await {
            app.handle_event(event, &event_tx).await?;
        }
    }

    if let Some(mut t) = tui {
        t.restore()?;
    }
    Ok(())
}

fn spawn_input_tasks(event_tx: &tokio::sync::mpsc::UnboundedSender<event::Event>) {
    let term_event_tx = event_tx.clone();
    tokio::spawn(async move {
        handle_terminal_events(term_event_tx).await;
    });
    let tick_event_tx = event_tx.clone();
    tokio::spawn(async move {
        handle_tick_events(tick_event_tx, Duration::from_millis(250)).await;
    });
}

/// Render one full frame — everything the main loop draws, factored out of
/// the draw closure so harness tests can render to a `TestBackend`.
fn render_app(app: &App, frame: &mut ratatui::Frame) {
    // Each widget records its own mouse targets as it draws; start every
    // frame empty so a closed popup's rows can never take a click.
    app.mouse.begin_frame();
    app.clear_click_regions();
    // A service with more than one sub-tab gets the sub-tab row.
    let sub_tabs = app.sub_tab_chips();
    let show_sub_tabs = !sub_tabs.is_empty();
    // Hide the top banner on the welcome splash — it has its own logo.
    let show_banner = app.banner_visible && app.current_service.is_some();
    let layout = AppLayout::new(frame.area(), show_banner, show_sub_tabs, app.layout_mode);

    if let Some(banner_area) = layout.banner_area {
        banner::render_banner(banner_area, frame);
    }
    let tabs_area = render_nav_buttons(app, layout.tabs_area, frame);
    service_tabs::render_service_tabs(app, tabs_area, frame);
    search_bar::render_search_bar(app, layout.search_area, frame);
    if let Some(area) = layout.sub_tabs_area {
        subtab_bar::render_subtab_bar(app, area, frame, &sub_tabs);
    }

    if app.current_service.is_none() {
        let rl = layout.resource_list_area;
        let d = layout.details_area;
        let content = ratatui::layout::Rect {
            x: rl.x,
            y: rl.y,
            width: (d.x + d.width).saturating_sub(rl.x),
            height: rl.height,
        };
        splash::render_splash(content, app.update_available.as_deref(), frame);
    } else {
        resource_list::render_resource_list(app, layout.resource_list_area, frame);
        details_pane::render_details_pane(app, layout.details_area, frame);
    }

    render_status_bar(app, layout.status_area, frame);

    // Overlays, in stacking order.
    search_bar::render_service_completions(app, layout.search_area, frame);
    if app.help_visible {
        help_overlay::render_help_overlay(app, frame);
    }
    if app.info_card.is_some() {
        crate::ui::widgets::info_card::render_info_card(app, frame);
    }
    if app.location_selector.visible {
        location_selector::render_location_selector(
            &app.location_selector,
            &app.current_location,
            &app.mouse.popup,
            frame,
        );
    }
    if app.subscription_selector.visible {
        subscription_selector::render_subscription_selector(
            &app.subscription_selector,
            app.azure_clients.current_subscription(),
            &app.subscription_counts(),
            app.subscription_count_label().as_deref(),
            &app.mouse.popup,
            frame,
        );
    }
    if app.service_selector.visible {
        service_selector::render_service_selector(
            &app.service_selector,
            app.current_service,
            &app.mouse.popup,
            frame,
        );
    }
    if app.jump_list_visible {
        jump_list::render_jump_list(app, frame);
    }
    if app.bookmarks_visible {
        jump_list::render_bookmarks(app, frame);
    }
    if app.message_history_visible {
        message_log::render_message_log(app, frame);
    }
    if app.macro_picker_visible {
        macro_picker::render_macro_picker(app, frame);
    }
    if app.command_picker.is_some() {
        command_picker::render_command_picker(app, frame);
    }
    key_picker::render_key_picker(app, frame);
    // Last, so a recording sees the key above whatever it opened.
    keycast_box::render_keycast(app, layout.status_area, frame);
}

/// Trim a `theme::hint_line` to `max_width` cells on a `  ·  ` boundary, so
/// a narrow terminal drops whole trailing hints instead of clipping one
/// mid-word against the location label.
fn fit_hint_line(mut line: Line<'static>, max_width: usize) -> Line<'static> {
    if line.width() <= max_width {
        return line;
    }
    let mut width = 0usize;
    let mut keep = 0usize;
    for (i, span) in line.spans.iter().enumerate() {
        if span.content == "  ·  " {
            if width <= max_width {
                keep = i;
            } else {
                break;
            }
        }
        width += span.width();
    }
    if keep > 0 {
        line.spans.truncate(keep);
    }
    line
}

/// The browser-style `← →` at the service strip's left edge: history back
/// and forward (`⌫` / `Ctrl-O`, `Ctrl-F`) for the mouse, dim when there is
/// nowhere to go. Returns the rest of the strip.
fn render_nav_buttons(app: &App, area: ratatui::layout::Rect, frame: &mut ratatui::Frame) -> ratatui::layout::Rect {
    const BUTTON: u16 = 3;
    if app.current_service.is_none() || area.width < BUTTON * 2 + 20 {
        return area;
    }
    let style = |live: bool| {
        if live {
            Style::default().fg(theme::accent()).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme::text_dim())
        }
    };
    let back = app.nav_back_index().is_some();
    let forward = app.nav_forward_index().is_some();
    let line = Line::from(vec![
        Span::styled(" ← ", style(back)),
        Span::styled(" → ", style(forward)),
        Span::styled("│", Style::default().fg(theme::text_dim())),
    ]);
    let width = line.width() as u16;
    let button = |i: u16| ratatui::layout::Rect { x: area.x + i * BUTTON, y: area.y, width: BUTTON, height: 1 };
    app.push_click_region(button(0), app::ClickAction::Back);
    app.push_click_region(button(1), app::ClickAction::Forward);
    frame.render_widget(Paragraph::new(line), ratatui::layout::Rect { width, ..area });
    ratatui::layout::Rect { x: area.x + width, width: area.width - width, ..area }
}

fn render_status_bar(app: &App, area: ratatui::layout::Rect, frame: &mut ratatui::Frame) {
    // Left segment: transient message (error/success/loading) or contextual key hints
    let mut left_is_hints = false;
    // The hints on screen, in order; each chip is made clickable below.
    let mut main_hints: Vec<(&str, &str)> = Vec::new();
    let mut pinned_hints: Vec<(&str, &str)> = Vec::new();
    let unchecked = if app.all_search_mode { app.all_search_unchecked_hint() } else { String::new() };
    let left: Line = if let Some(auth) = &app.auth_error {
        // The one app-wide auth line, ahead of everything else.
        Line::from(vec![
            Span::styled(
                " ✗ ",
                Style::default()
                    .fg(theme::error())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(auth.status_line(), Style::default().fg(theme::error())),
        ])
    } else if let Some(error) = &app.error_message {
        Line::from(vec![
            Span::styled(
                " ✗ ",
                Style::default()
                    .fg(theme::error())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(error.clone(), Style::default().fg(theme::error())),
        ])
    } else if let Some(progress) = &app.deep_export_progress {
        Line::from(vec![
            Span::styled(
                format!(" {} ", theme::spinner(app.tick_count)),
                Style::default().fg(theme::accent()),
            ),
            Span::styled(progress.clone(), Style::default().fg(theme::accent())),
        ])
    } else if let Some(success) = &app.success_message {
        Line::from(vec![
            Span::styled(
                " ✓ ",
                Style::default()
                    .fg(theme::success())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(success.clone(), Style::default().fg(theme::success())),
        ])
    } else if app.show_loading_indicator() {
        let service_name = app
            .current_service
            .map(|s| s.name().to_string())
            .unwrap_or_else(|| "resources".to_string());
        let detail = match &app.loading_progress {
            Some(progress) => {
                let count = match progress.total_count {
                    Some(total) => format!(" {}/{}", progress.loaded_count, total),
                    None => format!(" {}", progress.loaded_count),
                };
                match &progress.status_message {
                    Some(msg) => format!("{} — {}", count, msg),
                    None => count,
                }
            }
            None => String::new(),
        };
        Line::from(Span::styled(
            format!(
                " {} Loading {}{}…",
                theme::spinner(app.tick_count),
                service_name,
                detail
            ),
            Style::default().fg(theme::warning()),
        ))
    } else {
        left_is_hints = true;
        // Hints come in two parts. `pinned` (the way into everything else:
        // `:`, `?`, quit) is never trimmed; `main` yields from its end when
        // the bar is narrow. The selection's own keys (`N`, `m`, `W`...)
        // come right after search / open and before the keys that are the
        // same on every row (`y`), since nothing else on screen says this
        // row has them. Every key dropped here is still in `?` and `:`.
        if app.search_active {
            main_hints = vec![("⏎", "confirm"), ("Esc", "cancel"), ("@service", "switch")];
        } else if app.network_lens.is_some() {
            main_hints = vec![
                ("j/k", "select"),
                ("⏎", "go to NSG"),
                ("t", "direction"),
                ("e", "editor"),
                ("Esc", "close"),
            ];
        } else if app.refs_lens.is_some() {
            main_hints = vec![
                ("j/k", "select"),
                ("⏎", "go to"),
                ("f", "service"),
                ("L", "load likely"),
                ("Esc", "close"),
            ];
        } else if app.timeline.is_some() {
            main_hints = vec![
                ("j/k", "select"),
                ("⏎", "open"),
                ("f", "sources"),
                ("[/]", "window"),
                ("Esc", "close"),
            ];
        } else if app.metrics.as_ref().is_some_and(|m| m.waf_view()) {
            main_hints = vec![
                ("j/k", "rule"),
                ("Tab", "table"),
                ("⏎", "chart rule"),
                ("d", "back"),
                ("[/]", "range"),
                ("Esc", "close"),
            ];
        } else if app.metrics.is_some() {
            main_hints = vec![
                ("j/k", "select"),
                ("[/]", "range"),
                ("a", "all metrics"),
                ("c", "changes"),
                ("W", "timeline"),
                ("e", "editor"),
                ("Esc", "close"),
            ];
        } else if app.details_focused {
            // Kept short and stable: the detail-pane footer carries the
            // pane-specific hints.
            main_hints = commands::status_hints(app, true);
            main_hints.extend_from_slice(&[("y", "copy"), ("e", "editor"), ("r", "refresh"), ("Esc", "back")]);
            pinned_hints = vec![(":", "commands"), ("?", "help")];
        } else if app.all_search_mode {
            // @* rows: ⏎ opens one in its tab, l peeks; then what it
            // skipped, ahead of the keys every bar has so a narrow bar
            // trims those first.
            main_hints = vec![("⏎", "open"), ("l", "peek")];
            if !unchecked.is_empty() {
                main_hints.push(("not checked:", unchecked.as_str()));
            }
            main_hints.extend_from_slice(&[("/", "edit"), ("Esc", "clear")]);
            pinned_hints = vec![(":", "commands"), ("?", "help"), ("q", "quit")];
        } else {
            main_hints = vec![("/", "search"), ("⏎", "details")];
            main_hints.extend(commands::status_hints(app, false));
            main_hints.push(("y", "copy id"));
            if app.noise_in_view {
                main_hints.push(("a", if app.hide_noise { "show all" } else { "hide noise" }));
            }
            pinned_hints = vec![(":", "commands"), ("?", "help"), ("q", "quit")];
        }
        Line::default()
    };

    // Right segment: recording/playback chips, watch chip, data age, location,
    // resource count — always visible.
    let mut right_spans = Vec::new();
    if let Some(rec) = &app.macro_recorder {
        right_spans.push(Span::styled(
            format!("● REC {} steps  ", rec.steps.len()),
            Style::default()
                .fg(theme::error())
                .add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(p) = &app.macro_player {
        right_spans.push(Span::styled(
            format!(
                "▶ {} {}/{}  ",
                p.name,
                (p.index + 1).min(p.steps.len()),
                p.steps.len()
            ),
            Style::default().fg(theme::brand()),
        ));
    }
    if app.watch.enabled {
        let icon = if app.watch_spinning() {
            theme::spinner(app.tick_count).to_string()
        } else {
            "⟳".to_string()
        };
        right_spans.push(Span::styled(
            format!("{} watch {}s  ", icon, app.watch_cadence().as_secs()),
            Style::default().fg(theme::success()),
        ));
    }
    if let Some(age) = app.current_data_age() {
        let secs = age.as_secs();
        let label = if secs >= 3600 {
            format!("⟳ {}h ago  ", secs / 3600)
        } else {
            format!("⟳ {}m ago  ", secs / 60)
        };
        right_spans.push(Span::styled(label, Style::default().fg(theme::text_dim())));
    }
    let location_offset = Line::from(right_spans.clone()).width() as u16;
    let location_label = app.location_label();
    let location_width = Line::raw(location_label.as_str()).width() as u16;
    right_spans.push(Span::styled(location_label, Style::default().fg(theme::brand())));
    right_spans.push(Span::styled(
        format!(
            "  {}/{} ",
            app.filtered_resources.len(),
            app.resources.len()
        ),
        Style::default().fg(theme::text_dim()),
    ));
    let right = Line::from(right_spans);

    let right_width = right.width() as u16;
    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(0), Constraint::Length(right_width)])
        .split(area);

    let left = if left_is_hints {
        let budget = chunks[0].width.saturating_sub(1) as usize;
        let build = |hints: &[(&str, &str)]| {
            let mut line = theme::hint_line(hints);
            line.spans.insert(0, Span::raw(" "));
            line
        };
        let mut hints: Vec<(&str, &str)>;
        loop {
            hints = main_hints.iter().chain(&pinned_hints).copied().collect();
            if main_hints.is_empty() || build(&hints).width() <= budget {
                break;
            }
            main_hints.pop();
        }
        // Even the pinned hints don't fit: trim those too, from the end.
        fit_hint_line(build(&hints), budget)
    } else {
        left
    };
    // Each hint presses its key (after the one leading pad span); the
    // location chip opens the location filter, as `R` does. The right
    // segment is right-aligned, so the chip starts where its width ends.
    if left_is_hints {
        app::record_hint_regions(app, &left, 1, chunks[0].x, area.y, chunks[0].x + chunks[0].width);
    }
    let right_x = chunks[1].x + chunks[1].width.saturating_sub(right_width);
    let location_x = right_x + location_offset;
    if app.current_service.is_some() && location_x + location_width <= chunks[1].x + chunks[1].width {
        app.push_click_region(
            ratatui::layout::Rect { x: location_x, y: area.y, width: location_width, height: 1 },
            app::ClickAction::Press(crossterm::event::KeyCode::Char('R')),
        );
    }
    frame.render_widget(Paragraph::new(left), chunks[0]);
    frame.render_widget(Paragraph::new(right).alignment(Alignment::Right), chunks[1]);
}
