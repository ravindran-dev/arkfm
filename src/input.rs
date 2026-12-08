use crate::app::{App, Modal, Pane, PromptKind, SettingsTab};
use crate::config::{key_event_to_string, KEYBIND_META};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub fn handle_key(app: &mut App, ev: KeyEvent) {
    if let Some(modal) = app.modal.clone() {
        handle_modal_key(app, modal, ev);
        return;
    }

    // Two-key sequences: gg, yy, dd, pp, cw
    if let Some(first) = app.pending_key.take() {
        if let KeyCode::Char(c) = ev.code {
            let seq = format!("{first}{c}");
            if app.config.key_for("top") == seq {
                app.cursor = 0;
                app.request_preview();
                return;
            }
            if app.config.key_for("copy") == seq {
                app.copy_to_clipboard();
                return;
            }
            if app.config.key_for("cut") == seq {
                app.cut_to_clipboard();
                return;
            }
            if app.config.key_for("paste") == seq {
                app.paste_clipboard();
                return;
            }
            if app.config.key_for("rename") == seq {
                if let Some(e) = app.current_entry().cloned() {
                    app.modal = Some(Modal::Prompt {
                        kind: PromptKind::Rename(e.path),
                        title: "Rename".to_string(),
                        input: e.name,
                    });
                }
                return;
            }
        }
    }

    if let KeyCode::Char(c) = ev.code {
        if ev.modifiers == KeyModifiers::NONE && matches!(c, 'g' | 'y' | 'd' | 'p' | 'c') {
            let has_seq = ["top", "copy", "cut", "paste", "rename"]
                .iter()
                .any(|a| app.config.key_for(a).starts_with(c) && app.config.key_for(a).len() == 2);
            if has_seq {
                app.pending_key = Some(c);
                return;
            }
        }
    }

    if ev.code == KeyCode::Char('c') && ev.modifiers == KeyModifiers::CONTROL {
        app.copy_to_clipboard();
        return;
    }
    if ev.code == KeyCode::Char('z') && ev.modifiers == KeyModifiers::CONTROL {
        app.undo_last();
        return;
    }
    if ev.code == KeyCode::F(5)
        || (ev.code == KeyCode::Char('r') && ev.modifiers == KeyModifiers::CONTROL)
        || app.config.matches("refresh", ev)
    {
        app.force_refresh();
        return;
    }
    if ev.code == KeyCode::F(2) || app.config.matches("settings", ev) {
        app.modal = Some(Modal::Settings {
            tab: SettingsTab::Appearance,
            cursor: 0,
            rebinding: false,
        });
        return;
    }
    if app.config.matches("help", ev) {
        app.modal = Some(Modal::Help {
            query: String::new(),
            scroll: 0,
        });
        return;
    }
    if app.config.matches("command_palette", ev) {
        app.modal = Some(Modal::Prompt {
            kind: PromptKind::CommandPalette,
            title: "Command (:settings, :theme nord, :cd /etc, :trash-empty)".to_string(),
            input: String::new(),
        });
        return;
    }
    if app.config.matches("quit", ev) {
        app.should_quit = true;
        return;
    }
    if app.config.matches("move_down", ev) || ev.code == KeyCode::Down {
        app.move_cursor(1);
    } else if app.config.matches("move_up", ev) || ev.code == KeyCode::Up {
        app.move_cursor(-1);
    } else if app.config.matches("parent_dir", ev) || ev.code == KeyCode::Left {
        app.go_parent();
    } else if app.config.matches("enter_dir", ev) || ev.code == KeyCode::Right || ev.code == KeyCode::Enter {
        app.open_current();
    } else if app.config.matches("bottom", ev) {
        if !app.filtered.is_empty() {
            app.cursor = app.filtered.len() - 1;
            app.request_preview();
        }
    } else if app.config.matches("home", ev) {
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into()));
        app.change_dir(home);
    } else if app.config.matches("prev_dir", ev) {
        if let Some(prev) = app.prev_dir.clone() {
            app.change_dir(prev);
        }
    } else if app.config.matches("toggle_select", ev) {
        app.toggle_current_selection();
    } else if app.config.matches("visual_mode", ev) {
        if app.visual_anchor.is_some() {
            app.visual_anchor = None;
            app.toast("Visual selection: OFF", false);
        } else {
            app.visual_anchor = Some(app.cursor);
            app.select_visual_range(app.cursor, app.cursor);
            app.toast("Visual selection: ON", false);
        }
    } else if app.config.matches("select_all", ev) {
        app.select_all();
        app.toast(format!("Selected {} item(s)", app.selected.len()), false);
    } else if app.config.matches("new_file", ev) {
        app.modal = Some(Modal::Prompt {
            kind: PromptKind::NewFile,
            title: "New File Name".to_string(),
            input: String::new(),
        });
    } else if app.config.matches("new_dir", ev) {
        app.modal = Some(Modal::Prompt {
            kind: PromptKind::NewDir,
            title: "New Directory Name".to_string(),
            input: String::new(),
        });
    } else if app.config.matches("perm_delete", ev) || ev.code == KeyCode::Delete {
        app.trigger_delete(true);
    } else if app.config.matches("trash", ev) {
        app.trigger_delete(!app.config.behavior.use_trash);
    } else if app.config.matches("filter", ev) {
        app.modal = Some(Modal::Prompt {
            kind: PromptKind::Filter,
            title: "Filter Current Directory".to_string(),
            input: app.filter_query.clone(),
        });
    } else if app.config.matches("fuzzy_find", ev) {
        app.modal = Some(Modal::Prompt {
            kind: PromptKind::FuzzySearch,
            title: "Recursive Fuzzy Search (fd / find)".to_string(),
            input: String::new(),
        });
    } else if app.config.matches("arch_menu", ev) {
        app.modal = Some(Modal::ArchMenu { cursor: 0 });
    } else if app.config.matches("drives", ev) {
        app.open_drives_modal();
    } else if app.config.matches("photo_transfer", ev) {
        app.open_photo_transfer(None, None);
    } else if app.config.matches("toggle_hidden", ev) {
        app.config.appearance.show_hidden = !app.config.appearance.show_hidden;
        let _ = app.config.save();
        app.reload_dir();
        let state = if app.config.appearance.show_hidden { "shown" } else { "hidden" };
        app.toast(format!("Hidden files: {state}"), false);
    } else if ev.code == KeyCode::Char('u') && ev.modifiers == KeyModifiers::NONE {
        app.open_disk_usage(app.cwd.clone(), false);
    } else if ev.code == KeyCode::Char('t') && ev.modifiers == KeyModifiers::NONE {
        app.open_trash_bin();
    } else if ev.code == KeyCode::Char('b') && ev.modifiers == KeyModifiers::NONE {
        app.left_show_bookmarks = !app.left_show_bookmarks;
        let mode = if app.left_show_bookmarks { "Bookmarks" } else { "Tree" };
        app.toast(format!("Sidebar: {mode}"), false);
    } else if ev.code == KeyCode::Esc {
        let had_sel = !app.selected.is_empty() || app.visual_anchor.is_some();
        let had_filter = !app.filter_query.is_empty();
        app.selected.clear();
        app.visual_anchor = None;
        if had_filter {
            app.filter_query.clear();
            app.apply_filter();
            app.toast("Cleared filter", false);
        } else if had_sel {
            app.toast("Cleared selection", false);
        }
    }
}

fn handle_modal_key(app: &mut App, modal: Modal, ev: KeyEvent) {
    match modal {
        Modal::ConfirmDelete { paths, permanent } => match ev.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                app.modal = None;
                app.execute_delete(paths, permanent);
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                app.modal = None;
            }
            _ => {}
        },
        Modal::Prompt { kind, title, mut input } => match ev.code {
            KeyCode::Esc => {
                app.modal = None;
                if matches!(kind, PromptKind::Filter) {
                    app.filter_query.clear();
                    app.apply_filter();
                } else if matches!(kind, PromptKind::PhotoTransferDest) {
                    app.modal = app.pending_transfer_draft.take();
                }
            }
            KeyCode::Enter => {
                app.modal = None;
                app.submit_prompt(kind, input);
            }
            KeyCode::Backspace => {
                input.pop();
                if matches!(kind, PromptKind::Filter) {
                    app.filter_query = input.clone();
                    app.apply_filter();
                }
                app.modal = Some(Modal::Prompt { kind, title, input });
            }
            KeyCode::Char(c) => {
                input.push(c);
                if matches!(kind, PromptKind::Filter) {
                    app.filter_query = input.clone();
                    app.apply_filter();
                }
                app.modal = Some(Modal::Prompt { kind, title, input });
            }
            _ => {}
        },
        Modal::ArchMenu { mut cursor } => match ev.code {
            KeyCode::Esc | KeyCode::Char('x') => app.modal = None,
            KeyCode::Down | KeyCode::Char('j') => {
                cursor = (cursor + 1) % 18;
                app.modal = Some(Modal::ArchMenu { cursor });
            }
            KeyCode::Up | KeyCode::Char('k') => {
                cursor = (cursor + 17) % 18;
                app.modal = Some(Modal::ArchMenu { cursor });
            }
            KeyCode::Enter => app.run_arch_action(cursor),
            _ => {}
        },
        Modal::Settings { mut tab, mut cursor, rebinding } => {
            if rebinding {
                if ev.code == KeyCode::Esc {
                    app.modal = Some(Modal::Settings { tab, cursor, rebinding: false });
                    return;
                }
                let ks = key_event_to_string(ev);
                if !ks.is_empty() {
                    if let Some((action, _, _)) = KEYBIND_META.get(cursor) {
                        app.config.keybindings.insert((*action).to_string(), ks);
                        let _ = app.config.save();
                        app.toast(format!("Rebound {action}"), false);
                    }
                }
                app.modal = Some(Modal::Settings { tab, cursor, rebinding: false });
                return;
            }
            let total = App::settings_item_count(tab);
            match ev.code {
                KeyCode::Esc | KeyCode::F(2) | KeyCode::Char('q') => app.modal = None,
                KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => {
                    let i = SettingsTab::ALL.iter().position(|&t| t == tab).unwrap_or(0);
                    tab = SettingsTab::ALL[(i + 1) % SettingsTab::ALL.len()];
                    cursor = 0;
                    app.modal = Some(Modal::Settings { tab, cursor, rebinding: false });
                }
                KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => {
                    let i = SettingsTab::ALL.iter().position(|&t| t == tab).unwrap_or(0);
                    tab = SettingsTab::ALL[(i + SettingsTab::ALL.len() - 1) % SettingsTab::ALL.len()];
                    cursor = 0;
                    app.modal = Some(Modal::Settings { tab, cursor, rebinding: false });
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if total > 0 {
                        cursor = (cursor + 1) % total;
                    }
                    app.modal = Some(Modal::Settings { tab, cursor, rebinding: false });
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if total > 0 {
                        cursor = (cursor + total - 1) % total;
                    }
                    app.modal = Some(Modal::Settings { tab, cursor, rebinding: false });
                }
                KeyCode::Enter | KeyCode::Char(' ') => app.activate_settings_item(tab, cursor),
                _ => {}
            }
        }
        Modal::Help { mut query, mut scroll } => match ev.code {
            KeyCode::Esc | KeyCode::Char('?') => app.modal = None,
            KeyCode::Down | KeyCode::Char('j') => {
                scroll = scroll.saturating_add(1);
                app.modal = Some(Modal::Help { query, scroll });
            }
            KeyCode::Up | KeyCode::Char('k') => {
                scroll = scroll.saturating_sub(1);
                app.modal = Some(Modal::Help { query, scroll });
            }
            KeyCode::Backspace => {
                query.pop();
                scroll = 0;
                app.modal = Some(Modal::Help { query, scroll });
            }
            KeyCode::Char(c) => {
                query.push(c);
                scroll = 0;
                app.modal = Some(Modal::Help { query, scroll });
            }
            _ => {}
        },
        Modal::FuzzyResults { query, results, mut cursor } => match ev.code {
            KeyCode::Esc => app.modal = None,
            KeyCode::Down | KeyCode::Char('j') => {
                if !results.is_empty() {
                    cursor = (cursor + 1).min(results.len() - 1);
                }
                app.modal = Some(Modal::FuzzyResults { query, results, cursor });
            }
            KeyCode::Up | KeyCode::Char('k') => {
                cursor = cursor.saturating_sub(1);
                app.modal = Some(Modal::FuzzyResults { query, results, cursor });
            }
            KeyCode::Enter => {
                if let Some(target) = results.get(cursor).cloned() {
                    app.modal = None;
                    if target.is_dir() {
                        app.change_dir(target);
                    } else if let Some(parent) = target.parent().map(PathBuf::from) {
                        let name = target.file_name().map(|n| n.to_string_lossy().into_owned());
                        app.change_dir(parent);
                        if let Some(n) = name {
                            if let Some(pos) = app.entries.iter().position(|e| e.name == n) {
                                app.cursor = pos;
                            }
                        }
                    }
                }
            }
            _ => {}
        },
        Modal::DiskUsage {
            root,
            items,
            total_size,
            mut cursor,
            scanning,
            cached,
        } => match ev.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('u') => {
                app.cancel_disk_usage();
                app.modal = None;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !items.is_empty() && cursor + 1 < items.len() {
                    cursor += 1;
                }
                app.modal = Some(Modal::DiskUsage {
                    root,
                    items,
                    total_size,
                    cursor,
                    scanning,
                    cached,
                });
            }
            KeyCode::Up | KeyCode::Char('k') => {
                cursor = cursor.saturating_sub(1);
                app.modal = Some(Modal::DiskUsage {
                    root,
                    items,
                    total_size,
                    cursor,
                    scanning,
                    cached,
                });
            }
            KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                if let Some(it) = items.get(cursor).cloned() {
                    if it.is_dir {
                        app.open_disk_usage(it.path, false);
                    } else {
                        app.cancel_disk_usage();
                        app.modal = None;
                        if let Some(parent) = it.path.parent().map(PathBuf::from) {
                            app.change_dir(parent);
                        }
                    }
                }
            }
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Backspace => {
                if let Some(parent) = root.parent() {
                    app.open_disk_usage(parent.to_path_buf(), false);
                }
            }
            KeyCode::Char('r') => {
                app.open_disk_usage(root, true);
            }
            KeyCode::Char('D') => {
                if let Some(it) = items.get(cursor).cloned() {
                    app.execute_delete(vec![it.path], !app.config.behavior.use_trash);
                }
            }
            _ => {}
        },
        Modal::TrashBin { items, mut cursor } => match ev.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('t') => app.modal = None,
            KeyCode::Down | KeyCode::Char('j') => {
                if !items.is_empty() && cursor + 1 < items.len() {
                    cursor += 1;
                }
                app.modal = Some(Modal::TrashBin { items, cursor });
            }
            KeyCode::Up | KeyCode::Char('k') => {
                cursor = cursor.saturating_sub(1);
                app.modal = Some(Modal::TrashBin { items, cursor });
            }
            KeyCode::Enter | KeyCode::Char('r') => {
                if let Some(it) = items.get(cursor).cloned() {
                    app.restore_trash_item(it, cursor);
                }
            }
            KeyCode::Char('D') | KeyCode::Delete => {
                if let Some(it) = items.get(cursor).cloned() {
                    app.delete_trash_item(it, cursor);
                }
            }
            KeyCode::Char('E') => app.empty_trash_bin(),
            _ => {}
        },
        Modal::Drives { drives, mut cursor } => match ev.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('U') => app.modal = None,
            KeyCode::Down | KeyCode::Char('j') => {
                if !drives.is_empty() && cursor + 1 < drives.len() {
                    cursor += 1;
                }
                app.modal = Some(Modal::Drives { drives, cursor });
            }
            KeyCode::Up | KeyCode::Char('k') => {
                cursor = cursor.saturating_sub(1);
                app.modal = Some(Modal::Drives { drives, cursor });
            }
            KeyCode::Enter | KeyCode::Char('l') | KeyCode::Char('m') => {
                if let Some(d) = drives.get(cursor).cloned() {
                    app.activate_drive(d);
                }
            }
            KeyCode::Char('u') => {
                if let Some(d) = drives.get(cursor).cloned() {
                    app.unmount_drive_entry(d, false);
                }
            }
            KeyCode::Char('e') => {
                if let Some(d) = drives.get(cursor).cloned() {
                    app.unmount_drive_entry(d, true);
                }
            }
            KeyCode::Char('r') => {
                app.open_drives_modal();
            }
            KeyCode::Char('p') | KeyCode::Char('P') => {
                if let Some(d) = drives.get(cursor).cloned() {
                    app.mount_and_transfer_drive(d);
                }
            }
            _ => {}
        },
        Modal::PhotoTransfer {
            sources,
            source_label,
            dest_candidates,
            mut dest_idx,
            mut filter,
            mut org,
            mut is_move,
            mut dup,
            mut row_cursor,
            mut scanning,
            mut items,
            mut total_bytes,
            mut photo_count,
            mut video_count,
            mut other_count,
        } => match ev.code {
            KeyCode::Esc | KeyCode::Char('q') => app.modal = None,
            KeyCode::Down | KeyCode::Char('j') => {
                row_cursor = (row_cursor + 1) % 6;
                app.modal = Some(Modal::PhotoTransfer {
                    sources,
                    source_label,
                    dest_candidates,
                    dest_idx,
                    filter,
                    org,
                    is_move,
                    dup,
                    row_cursor,
                    scanning,
                    items,
                    total_bytes,
                    photo_count,
                    video_count,
                    other_count,
                });
            }
            KeyCode::Up | KeyCode::Char('k') => {
                row_cursor = (row_cursor + 5) % 6;
                app.modal = Some(Modal::PhotoTransfer {
                    sources,
                    source_label,
                    dest_candidates,
                    dest_idx,
                    filter,
                    org,
                    is_move,
                    dup,
                    row_cursor,
                    scanning,
                    items,
                    total_bytes,
                    photo_count,
                    video_count,
                    other_count,
                });
            }
            KeyCode::Char('d') => {
                let cur_dest = dest_candidates
                    .get(dest_idx)
                    .map(|(_, p)| p.display().to_string())
                    .unwrap_or_default();
                app.pending_transfer_draft = Some(Modal::PhotoTransfer {
                    sources,
                    source_label,
                    dest_candidates,
                    dest_idx,
                    filter,
                    org,
                    is_move,
                    dup,
                    row_cursor,
                    scanning,
                    items,
                    total_bytes,
                    photo_count,
                    video_count,
                    other_count,
                });
                app.modal = Some(Modal::Prompt {
                    kind: PromptKind::PhotoTransferDest,
                    title: "Custom Destination Folder".to_string(),
                    input: cur_dest,
                });
            }
            KeyCode::Left | KeyCode::Char('h') => {
                match row_cursor {
                    0 if !dest_candidates.is_empty() => {
                        dest_idx = (dest_idx + dest_candidates.len() - 1) % dest_candidates.len();
                    }
                    1 => {
                        filter = filter.next().next();
                        scanning = true;
                        items.clear();
                        total_bytes = 0;
                        photo_count = 0;
                        video_count = 0;
                        other_count = 0;
                        app.spawn_transfer_scan(sources.clone(), filter);
                    }
                    2 => {
                        org = org.next().next().next();
                    }
                    3 => is_move = !is_move,
                    4 => dup = dup.next().next(),
                    _ => {}
                }
                app.modal = Some(Modal::PhotoTransfer {
                    sources,
                    source_label,
                    dest_candidates,
                    dest_idx,
                    filter,
                    org,
                    is_move,
                    dup,
                    row_cursor,
                    scanning,
                    items,
                    total_bytes,
                    photo_count,
                    video_count,
                    other_count,
                });
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                match row_cursor {
                    0 if !dest_candidates.is_empty() => {
                        dest_idx = (dest_idx + 1) % dest_candidates.len();
                    }
                    1 => {
                        filter = filter.next();
                        scanning = true;
                        items.clear();
                        total_bytes = 0;
                        photo_count = 0;
                        video_count = 0;
                        other_count = 0;
                        app.spawn_transfer_scan(sources.clone(), filter);
                    }
                    2 => org = org.next(),
                    3 => is_move = !is_move,
                    4 => dup = dup.next(),
                    5 if ev.code == KeyCode::Char(' ') => {
                        app.modal = Some(Modal::PhotoTransfer {
                            sources,
                            source_label,
                            dest_candidates,
                            dest_idx,
                            filter,
                            org,
                            is_move,
                            dup,
                            row_cursor,
                            scanning,
                            items,
                            total_bytes,
                            photo_count,
                            video_count,
                            other_count,
                        });
                        app.start_photo_transfer();
                        return;
                    }
                    _ => {}
                }
                app.modal = Some(Modal::PhotoTransfer {
                    sources,
                    source_label,
                    dest_candidates,
                    dest_idx,
                    filter,
                    org,
                    is_move,
                    dup,
                    row_cursor,
                    scanning,
                    items,
                    total_bytes,
                    photo_count,
                    video_count,
                    other_count,
                });
            }
            KeyCode::Enter => {
                if row_cursor == 5 {
                    app.modal = Some(Modal::PhotoTransfer {
                        sources,
                        source_label,
                        dest_candidates,
                        dest_idx,
                        filter,
                        org,
                        is_move,
                        dup,
                        row_cursor,
                        scanning,
                        items,
                        total_bytes,
                        photo_count,
                        video_count,
                        other_count,
                    });
                    app.start_photo_transfer();
                } else {
                    match row_cursor {
                        0 if !dest_candidates.is_empty() => {
                            dest_idx = (dest_idx + 1) % dest_candidates.len();
                        }
                        1 => {
                            filter = filter.next();
                            scanning = true;
                            items.clear();
                            total_bytes = 0;
                            photo_count = 0;
                            video_count = 0;
                            other_count = 0;
                            app.spawn_transfer_scan(sources.clone(), filter);
                        }
                        2 => org = org.next(),
                        3 => is_move = !is_move,
                        4 => dup = dup.next(),
                        _ => {}
                    }
                    app.modal = Some(Modal::PhotoTransfer {
                        sources,
                        source_label,
                        dest_candidates,
                        dest_idx,
                        filter,
                        org,
                        is_move,
                        dup,
                        row_cursor,
                        scanning,
                        items,
                        total_bytes,
                        photo_count,
                        video_count,
                        other_count,
                    });
                }
            }
            _ => {}
        },
        Modal::TransferProgress { .. } => match ev.code {
            KeyCode::Char('b') => {
                app.modal = None;
                app.toast("Transfer running in background (:progress to view)", false);
            }
            KeyCode::Char('k') => {
                app.cancel_transfer(false);
            }
            KeyCode::Esc | KeyCode::Char('c') => {
                app.cancel_transfer(true);
            }
            _ => {}
        },
        Modal::ImageViewer { path, dims, dims_px, rows, png, mut zoom, mut slideshow, last_slide } => match ev.code {
            KeyCode::Esc | KeyCode::Char('q') => app.modal = None,
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Char('n') | KeyCode::Char(' ') => {
                app.step_image_viewer(1);
            }
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Char('p') => {
                app.step_image_viewer(-1);
            }
            KeyCode::Char('+') | KeyCode::Char('=') => {
                zoom = (zoom + 1).min(3);
                app.modal = Some(Modal::ImageViewer { path, dims, dims_px, rows, png, zoom, slideshow, last_slide });
            }
            KeyCode::Char('-') => {
                zoom = zoom.saturating_sub(1).max(1);
                app.modal = Some(Modal::ImageViewer { path, dims, dims_px, rows, png, zoom, slideshow, last_slide });
            }
            KeyCode::Char('s') => {
                slideshow = !slideshow;
                app.modal = Some(Modal::ImageViewer {
                    path,
                    dims,
                    dims_px,
                    rows,
                    png,
                    zoom,
                    slideshow,
                    last_slide: Instant::now(),
                });
            }
            KeyCode::Char('o') => {
                let _ = crate::fs_ops::open_image(
                    &path,
                    &app.config.media.image_viewer,
                    app.config.media.slideshow_seconds,
                    slideshow,
                );
            }
            _ => {}
        },
        Modal::VideoPlayer { .. } => match ev.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                app.close_video();
                app.modal = None;
            }
            KeyCode::Char(' ') => app.video_toggle_pause(),
            KeyCode::Right | KeyCode::Char('l') => app.video_seek(5.0),
            KeyCode::Left | KeyCode::Char('h') => app.video_seek(-5.0),
            KeyCode::Char('m') => app.video_toggle_mute(),
            KeyCode::Char('r') => app.video_toggle_loop(),
            _ => {}
        },
    }
}

pub fn handle_mouse(app: &mut App, ev: MouseEvent) {
    if app.modal.is_some() {
        if matches!(ev.kind, MouseEventKind::Down(MouseButton::Right)) {
            app.close_video();
            app.modal = None;
        }
        return;
    }

    let col = ev.column;
    let row = ev.row;
    let hb = app.hitboxes.clone();

    match ev.kind {
        MouseEventKind::ScrollUp => {
            if contains(hb.right_area, col, row) {
                app.preview_scroll = app.preview_scroll.saturating_sub(3);
            } else {
                app.move_cursor(-3);
            }
        }
        MouseEventKind::ScrollDown => {
            if contains(hb.right_area, col, row) {
                app.preview_scroll = app.preview_scroll.saturating_add(3);
            } else {
                app.move_cursor(3);
            }
        }
        MouseEventKind::Down(MouseButton::Left) => {
            for (rect, path) in &hb.breadcrumbs {
                if contains(*rect, col, row) {
                    app.change_dir(path.clone());
                    return;
                }
            }
            for (rect, action) in &hb.footer_actions {
                if contains(*rect, col, row) {
                    match *action {
                        "help" => app.modal = Some(Modal::Help { query: String::new(), scroll: 0 }),
                        "settings" => app.modal = Some(Modal::Settings { tab: SettingsTab::Appearance, cursor: 0, rebinding: false }),
                        "arch" => app.modal = Some(Modal::ArchMenu { cursor: 0 }),
                        "drives" => app.open_drives_modal(),
                        "photo_transfer" => app.open_photo_transfer(None, None),
                        "refresh" => app.force_refresh(),
                        "bookmarks" => app.left_show_bookmarks = !app.left_show_bookmarks,
                        "filter" => app.modal = Some(Modal::Prompt {
                            kind: PromptKind::Filter,
                            title: "Filter Current Directory".to_string(),
                            input: app.filter_query.clone(),
                        }),
                        "select" => app.toggle_current_selection(),
                        "quit" => app.should_quit = true,
                        "hidden" => {
                            app.config.appearance.show_hidden = !app.config.appearance.show_hidden;
                            let _ = app.config.save();
                            app.reload_dir();
                        }
                        "transfer" => {
                            if let Some(p) = app.active_transfer.clone() {
                                app.modal = Some(Modal::TransferProgress { progress: p });
                            }
                        }
                        _ => {}
                    }
                    return;
                }
            }
            if contains(hb.left_area, col, row) {
                app.focused = Pane::Left;
                let rel = row.saturating_sub(hb.left_area.y + 1) as usize;
                if app.left_show_bookmarks {
                    if let Some((_, p)) = app.bookmarks.get(rel).cloned() {
                        app.change_dir(p);
                    } else if !app.drives.is_empty() && rel > app.bookmarks.len() {
                        let d_idx = rel - app.bookmarks.len() - 1;
                        if let Some(d) = app.drives.get(d_idx).cloned() {
                            app.activate_drive(d);
                        }
                    }
                } else if let Some(e) = app.left_entries.get(rel).cloned() {
                    if e.is_dir {
                        app.change_dir(e.path);
                    }
                }
            } else if contains(hb.center_area, col, row) {
                app.focused = Pane::Center;
                let rel = row.saturating_sub(hb.center_area.y + 1) as usize;
                let idx = app.scroll + rel;
                if idx < app.filtered.len() {
                    let now = Instant::now();
                    let is_double = app
                        .last_click
                        .map(|(t, i, p)| p == Pane::Center && i == idx && now.duration_since(t) < Duration::from_millis(400))
                        .unwrap_or(false);
                    app.cursor = idx;
                    app.request_preview();
                    app.last_click = Some((now, idx, Pane::Center));
                    if is_double {
                        app.open_current();
                    }
                }
            } else if contains(hb.right_area, col, row) {
                app.focused = Pane::Right;
            }
        }
        _ => {}
    }
}

fn contains(r: Rect, x: u16, y: u16) -> bool {
    x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
}
