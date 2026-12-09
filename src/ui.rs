use crate::app::{App, ClipOp, Modal, Pane, SettingsTab};
use crate::config::KEYBIND_META;
use crate::fs_ops::format_bytes;
use crate::media::fit_rect_aspect;
use crate::preview::PreviewContent;
use crate::theme::Theme;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, List, ListItem, Padding, Paragraph, Wrap};
use ratatui::Frame;
use std::path::PathBuf;

const CHEVRON: &str = "\u{e0b0}";

pub fn draw(f: &mut Frame, app: &mut App) {
    app.kitty_target = None;
    let theme = app.theme();
    let area = f.area();
    f.render_widget(Block::default().style(theme.base_style()), area);

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(6), Constraint::Length(1)])
        .split(area);

    draw_header(f, root[0], app, &theme);
    draw_panes(f, root[1], app, &theme);
    draw_footer(f, root[2], app, &theme);

    if let Some(modal) = app.modal.clone() {
        draw_modal(f, area, app, &modal, &theme);
    }
    draw_toasts(f, area, app, &theme);
}

fn draw_header(f: &mut Frame, area: Rect, app: &mut App, theme: &Theme) {
    app.hitboxes.breadcrumbs.clear();
    let mut spans = Vec::new();
    let mut x = area.x;

    // Brand pill: >_ ARKFM
    let brand = " >_ ARKFM ";
    let brand_style = theme.brand_style();
    spans.push(Span::styled(brand, brand_style));
    x += brand.chars().count() as u16;

    let comps: Vec<String> = app
        .cwd
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let mut acc = PathBuf::from("/");
    let first_bg = if comps.is_empty() { theme.bg_header_bar } else { theme.bg_crumb_1 };
    spans.push(Span::styled(CHEVRON, Style::default().fg(brand_style.bg.unwrap_or(theme.bg_selection)).bg(first_bg)));
    x += 1;

    for (idx, comp) in comps.iter().enumerate() {
        let bg = if idx % 2 == 0 { theme.bg_crumb_1 } else { theme.bg_crumb_2 };
        let next_bg = if idx + 1 == comps.len() {
            theme.bg_header_bar
        } else if (idx + 1) % 2 == 0 {
            theme.bg_crumb_1
        } else {
            theme.bg_crumb_2
        };
        let label = if idx == 0 {
            " / ".to_string()
        } else {
            acc.push(comp);
            format!(" {comp} ")
        };
        let w = label.chars().count() as u16;
        if x + w + 2 < area.x + area.width {
            app.hitboxes
                .breadcrumbs
                .push((Rect::new(x, area.y, w, 1), acc.clone()));
            let is_last = idx + 1 == comps.len();
            spans.push(Span::styled(
                label,
                Style::default()
                    .bg(bg)
                    .fg(if is_last { theme.fg_primary } else { theme.fg_secondary })
                    .add_modifier(if is_last { Modifier::BOLD } else { Modifier::empty() }),
            ));
            spans.push(Span::styled(CHEVRON, Style::default().fg(bg).bg(next_bg)));
            x += w + 1;
        }
    }

    let mut right_spans = Vec::new();
    if let Some((branch, dirty)) = &app.git_info {
        let mark = if *dirty { "*" } else { "" };
        let git_fg = if *dirty { theme.warn } else { theme.success };
        right_spans.push(Span::styled(
            format!("  {branch}{mark} "),
            Style::default()
                .bg(theme.bg_keyhint)
                .fg(git_fg)
                .add_modifier(Modifier::BOLD),
        ));
    } else if let Some((used, total)) = app.disk_info {
        right_spans.push(Span::styled(
            format!(" 󰋊 {}/{} ", format_bytes(used).trim(), format_bytes(total).trim()),
            Style::default()
                .bg(theme.bg_keyhint)
                .fg(theme.fg_secondary)
                .add_modifier(Modifier::BOLD),
        ));
    }
    right_spans.push(Span::styled(" ", Style::default().bg(theme.bg_header_bar)));

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(12), Constraint::Length(38)])
        .split(area);
    f.render_widget(Paragraph::new(Line::from(spans)).style(theme.bar_style()), cols[0]);
    f.render_widget(
        Paragraph::new(Line::from(right_spans))
            .alignment(Alignment::Right)
            .style(theme.bar_style()),
        cols[1],
    );
}

fn draw_panes(f: &mut Frame, area: Rect, app: &mut App, theme: &Theme) {
    let r = app.config.appearance.pane_ratios;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(r[0]),
            Constraint::Percentage(r[1]),
            Constraint::Percentage(r[2]),
        ])
        .split(area);

    app.hitboxes.left_area = cols[0];
    app.hitboxes.center_area = cols[1];
    app.hitboxes.right_area = cols[2];

    let borders = if app.config.appearance.show_borders {
        Borders::ALL
    } else {
        Borders::NONE
    };
    let btype = BorderType::Rounded;
    let [places_bg, files_bg, preview_bg] = theme.pane_backgrounds.unwrap_or([theme.bg_canvas; 3]);
    let frost = theme.pane_backgrounds.is_some();

    // 1. Left Pane: Places (Bookmarks) or Parent — clean uninterrupted border
    let left_block = Block::default()
        .borders(borders)
        .border_type(btype)
        .padding(Padding::horizontal(1))
        .border_style(theme.pane_border(app.focused == Pane::Left))
        .style(theme.base_style().bg(places_bg));
    let left_block = if frost && app.config.appearance.show_borders {
        left_block.title(Span::styled(" Places ", Style::default().fg(theme.accent)))
    } else {
        left_block
    };

    let nerd = app.config.appearance.nerd_icons;
    let left_items: Vec<ListItem> = if app.left_show_bookmarks {
        let mut list: Vec<ListItem> = app
            .bookmarks
            .iter()
            .map(|(lbl, p)| {
                let active = *p == app.cwd;
                let icon = match lbl.as_str() {
                    "Home" => " ",
                    "Desktop" => " ",
                    "Documents" => "󰈙 ",
                    "Downloads" => "󰉍 ",
                    "Music" => "󱍙 ",
                    "Pictures" | "Photo" => "󰉏 ",
                    "Videos" => "󰕧 ",
                    _ => " ",
                };
                let icon_col = if active {
                    theme.icon_selected
                } else {
                    theme.bookmark_color(lbl.as_str())
                };
                let txt_st = if active {
                    theme.row_selected()
                } else {
                    Style::default().fg(theme.fg_primary)
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!(" {icon}"), Style::default().fg(icon_col)),
                    Span::styled(lbl.clone(), txt_st),
                ]))
            })
            .collect();
        if !app.drives.is_empty() {
            list.push(ListItem::new(Line::from(Span::styled(
                " ── Devices ──",
                Style::default().fg(theme.fg_secondary).add_modifier(Modifier::BOLD),
            ))));
            for d in &app.drives {
                let mounted = d.mount_point.is_some();
                let active = d
                    .mount_point
                    .as_ref()
                    .map(|mp| app.cwd == *mp || app.cwd.starts_with(mp))
                    .unwrap_or(false);
                let icon = if d.is_mtp {
                    if nerd { "󰄜 " } else { "[M] " }
                } else if mounted {
                    if nerd { "󰕓 " } else { "[U] " }
                } else if nerd {
                    "󰋊 "
                } else {
                    "[ ] "
                };
                let icon_col = if active {
                    theme.icon_selected
                } else if mounted {
                    theme.status_enabled
                } else {
                    theme.fg_secondary
                };
                let name = d.display_name();
                let suffix = if !d.healthy {
                    " (stale)"
                } else if mounted {
                    ""
                } else {
                    " (unmounted)"
                };
                let txt_st = if active {
                    theme.row_selected()
                } else if !d.healthy {
                    Style::default().fg(theme.warn)
                } else if mounted {
                    Style::default().fg(theme.fg_primary)
                } else {
                    Style::default().fg(theme.fg_secondary)
                };
                list.push(ListItem::new(Line::from(vec![
                    Span::styled(format!(" {icon}"), Style::default().fg(icon_col)),
                    Span::styled(format!("{name}{suffix}"), txt_st),
                ])));
            }
        }
        list
    } else {
        app.left_entries
            .iter()
            .map(|e| {
                let active = e.path == app.cwd;
                let (e_ic, e_nm) = theme.entry_colors(e);
                let st = if active {
                    theme.row_selected()
                } else {
                    Style::default().fg(e_nm)
                };
                let ic = if active { theme.icon_selected } else { e_ic };
                ListItem::new(Line::from(vec![
                    Span::styled(format!(" {}", e.icon(nerd)), Style::default().fg(ic)),
                    Span::styled(e.name.clone(), st),
                ]))
            })
            .collect()
    };
    f.render_widget(List::new(left_items).block(left_block), cols[0]);

    // 2. Center Pane: Active Directory — clean uninterrupted border
    let center_block = Block::default()
        .borders(borders)
        .border_type(btype)
        .padding(Padding::horizontal(1))
        .border_style(theme.pane_border(app.focused == Pane::Center))
        .style(theme.base_style().bg(files_bg));
    let center_block = if frost && app.config.appearance.show_borders {
        center_block.title(Span::styled(" Files ", Style::default().fg(theme.accent)))
    } else {
        center_block
    };

    let inner_h = cols[1].height.saturating_sub(if app.config.appearance.show_borders { 2 } else { 0 }) as usize;
    if inner_h > 0 {
        if app.cursor < app.scroll {
            app.scroll = app.cursor;
        } else if app.cursor >= app.scroll + inner_h {
            app.scroll = app.cursor + 1 - inner_h;
        }
    }

    let inner_w = cols[1].width.saturating_sub(if app.config.appearance.show_borders { 4 } else { 2 }) as usize;
    let beh = &app.config.behavior;
    let center_items: Vec<ListItem> = app
        .filtered
        .iter()
        .enumerate()
        .skip(app.scroll)
        .take(inner_h.max(1))
        .map(|(vis_i, &real_i)| {
            let e = &app.entries[real_i];
            let is_cur = vis_i == app.cursor;
            let is_sel = app.selected.contains(&e.path);

            let mark = if is_sel {
                "● "
            } else if frost && is_cur {
                "▎ "
            } else if frost {
                "  "
            } else {
                ""
            };
            let mut meta = String::new();
            if beh.show_permissions {
                meta.push_str(&format!("{} ", e.perms_str));
            }
            if beh.show_size && !e.is_dir {
                meta.push_str(&format!("{} ", e.formatted_size()));
            }
            if beh.show_timestamps {
                meta.push_str(&format!("{} ", e.formatted_time()));
            }

            let suffix = if e.is_dir { "/" } else { "" };
            let icon_part = format!("{mark}{}", e.icon(nerd));
            let name_part = format!("{}{}", e.name, suffix);
            let left_len = icon_part.chars().count() + name_part.chars().count();
            let meta_len = meta.chars().count();
            let pad = inner_w.saturating_sub(left_len + meta_len);

            let (entry_ic, entry_nm) = theme.entry_colors(e);
            let icon_fg = if is_cur {
                if e.is_dir { theme.icon_selected } else { entry_ic }
            } else if is_sel {
                theme.warn
            } else {
                entry_ic
            };

            let name_fg = if is_sel && !is_cur {
                theme.warn
            } else {
                entry_nm
            };

            let bg = if is_cur {
                theme.bg_selection
            } else if is_sel {
                theme.bg_visual_mark
            } else {
                files_bg
            };

            let line = Line::from(vec![
                Span::styled(mark, Style::default().fg(if frost { theme.accent } else { icon_fg }).bg(bg)),
                Span::styled(e.icon(nerd), Style::default().fg(icon_fg).bg(bg)),
                Span::styled(
                    name_part,
                    Style::default()
                        .fg(name_fg)
                        .bg(bg)
                        .add_modifier(if is_cur || e.is_dir { Modifier::BOLD } else { Modifier::empty() }),
                ),
                Span::styled(" ".repeat(pad), Style::default().bg(bg)),
                Span::styled(meta, Style::default().fg(theme.fg_secondary).bg(bg).remove_modifier(Modifier::BOLD)),
            ]);
            ListItem::new(line)
        })
        .collect();
    f.render_widget(List::new(center_items).block(center_block), cols[1]);

    // 3. Right Pane: Syntax-Highlighted Code / Tree / Media Preview
    let right_block = Block::default()
        .borders(borders)
        .border_type(btype)
        .border_style(theme.pane_border(app.focused == Pane::Right))
        .style(theme.base_style().bg(preview_bg));
    let right_block = if frost && app.config.appearance.show_borders {
        right_block.title(Span::styled(" Preview ", Style::default().fg(theme.accent)))
    } else {
        right_block
    };
    let right_inner = right_block.inner(cols[2]);
    f.render_widget(right_block, cols[2]);

    if right_inner.height < 2 || right_inner.width < 6 {
        return;
    }

    let pchunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1), Constraint::Min(1)])
        .split(right_inner);

    let (hdr_title, body_lines): (String, Vec<Line>) = match &app.preview {
        PreviewContent::Text { filename, lines } => {
            let hdr = format!("  {filename}");
            let body = lines
                .iter()
                .skip(app.preview_scroll)
                .map(|(num, spans)| {
                    let mut line_spans = Vec::with_capacity(spans.len() + 1);
                    line_spans.push(Span::styled(
                        format!("{num:>4}  "),
                        Style::default().fg(theme.fg_line_num),
                    ));
                    for (txt, col) in spans {
                        line_spans.push(Span::styled(txt.clone(), Style::default().fg(*col)));
                    }
                    Line::from(line_spans)
                })
                .collect();
            (hdr, body)
        }
        PreviewContent::Directory { name, entries } => {
            let hdr = format!("  {name}/ ({} items)", entries.len());
            let total = entries.len();
            let body = entries
                .iter()
                .enumerate()
                .skip(app.preview_scroll)
                .map(|(i, e)| {
                    let branch = if i + 1 == total { " └── " } else { " ├── " };
                    let (ic, nm) = theme.entry_colors(e);
                    Line::from(vec![
                        Span::styled(branch, Style::default().fg(theme.border_pane)),
                        Span::styled(e.icon(nerd), Style::default().fg(ic)),
                        Span::styled(e.name.clone(), Style::default().fg(nm)),
                    ])
                })
                .collect();
            (hdr, body)
        }
        PreviewContent::Meta { title, lines } => {
            let hdr = format!(" 󰈙 {title}");
            let body = lines
                .iter()
                .skip(app.preview_scroll)
                .map(|l| Line::from(Span::styled(format!(" {l}"), Style::default().fg(theme.fg_primary))))
                .collect();
            (hdr, body)
        }
        PreviewContent::Image { title, meta, rows, png, dims_px } => {
            let hdr = format!("  {title}");
            let mut body: Vec<Line> = meta
                .iter()
                .map(|l| Line::from(Span::styled(format!(" {l}"), Style::default().fg(theme.fg_secondary))))
                .collect();
            body.push(Line::from(Span::styled(
                " ────────────────────────────────────",
                Style::default().fg(theme.divider_subtle),
            )));
            if let Some(bytes) = png {
                let covered = app.modal.is_some();
                if !covered {
                    let top_off = (meta.len() + 1) as u16;
                    let toast_rows = if app.toasts.is_empty() {
                        0
                    } else {
                        (app.toasts.len().min(3) as u16) * 3 + 1
                    };
                    if pchunks[2].height > top_off + 2 + toast_rows && pchunks[2].width > 4 {
                        let box_rect = Rect::new(
                            pchunks[2].x + 1,
                            pchunks[2].y + top_off,
                            pchunks[2].width.saturating_sub(2),
                            pchunks[2].height.saturating_sub(top_off + 1 + toast_rows),
                        );
                        let img_rect = fit_rect_aspect(box_rect, dims_px.0, dims_px.1);
                        let p = app
                            .current_entry()
                            .map(|e| e.path.clone())
                            .unwrap_or_else(|| PathBuf::from(title));
                        app.kitty_target = Some((p, bytes.clone(), img_rect));
                    }
                }
            } else {
                for row in rows {
                    let mut spans = vec![Span::raw(" ")];
                    for &(top, bot) in row {
                        spans.push(Span::styled("▀", Style::default().fg(top).bg(bot)));
                    }
                    body.push(Line::from(spans));
                }
            }
            (hdr, body)
        }
        PreviewContent::Empty(msg) => (
            " Preview".to_string(),
            vec![Line::from(Span::styled(format!(" {msg}"), Style::default().fg(theme.fg_secondary)))],
        ),
    };

    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            hdr_title,
            Style::default().fg(theme.syntax_func).add_modifier(Modifier::BOLD),
        ))),
        pchunks[0],
    );
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "─".repeat(right_inner.width as usize),
            Style::default().fg(theme.divider_subtle),
        ))),
        pchunks[1],
    );
    f.render_widget(Paragraph::new(body_lines).wrap(Wrap { trim: false }), pchunks[2]);
}

fn draw_footer(f: &mut Frame, area: Rect, app: &mut App, theme: &Theme) {
    app.hitboxes.footer_actions.clear();

    let hints: [(&str, &str, &'static str); 8] = [
        ("Space", "Select", "select"),
        ("r", "Refresh", "refresh"),
        ("U", "Drives", "drives"),
        ("P", "Transfer", "photo_transfer"),
        ("F2", "Settings", "settings"),
        ("?", "Help", "help"),
        ("/", "Filter", "filter"),
        ("x", "Arch Tools", "arch"),
    ];

    let mut x = area.x + 1;
    let mut left_spans = vec![Span::raw(" ")];
    for (key, lbl, act) in hints {
        let key_pill = format!(" {key} ");
        let lbl_txt = format!(" {lbl}  ");
        let w = (key_pill.chars().count() + lbl_txt.chars().count()) as u16;
        if x + w + 12 < area.x + area.width {
            app.hitboxes
                .footer_actions
                .push((Rect::new(x, area.y, w, 1), act));
            left_spans.push(Span::styled(key_pill, theme.badge_keyhint()));
            left_spans.push(Span::styled(
                lbl_txt,
                Style::default().fg(theme.fg_secondary).bg(theme.bg_header_bar),
            ));
            x += w;
        }
    }

    if !app.selected.is_empty() {
        left_spans.push(Span::styled(
            format!("Sel:{} ", app.selected.len()),
            Style::default().fg(theme.warn).bg(theme.bg_header_bar).add_modifier(Modifier::BOLD),
        ));
    }
    if let Some((op, v)) = &app.clipboard {
        let tag = if *op == ClipOp::Copy { "Yank" } else { "Cut" };
        left_spans.push(Span::styled(
            format!("{tag}:{} ", v.len()),
            Style::default().fg(theme.syntax_keyword).bg(theme.bg_header_bar),
        ));
    }
    if let Some(tr) = &app.active_transfer {
        let pct = if tr.bytes_total > 0 {
            (tr.bytes_done as f64 / tr.bytes_total as f64) * 100.0
        } else {
            0.0
        };
        let pill = format!(" ⇄ {:.0}% ({}/s) ", pct.min(100.0), crate::fs_ops::format_bytes(tr.speed_bps as u64));
        let w = pill.chars().count() as u16;
        if x + w + 12 < area.x + area.width {
            app.hitboxes
                .footer_actions
                .push((Rect::new(x, area.y, w, 1), "transfer"));
            left_spans.push(Span::styled(
                pill,
                Style::default()
                    .fg(theme.status_enabled)
                    .bg(theme.bg_header_bar)
                    .add_modifier(Modifier::BOLD),
            ));
        }
    }

    let quit_pill = " q ";
    let quit_lbl = " Quit   ";
    let quit_w = (quit_pill.chars().count() + quit_lbl.chars().count()) as u16;
    let right_x = area.x + area.width.saturating_sub(quit_w + 2);
    app.hitboxes
        .footer_actions
        .push((Rect::new(right_x, area.y, quit_w, 1), "quit"));

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(10), Constraint::Length(quit_w + 2)])
        .split(area);

    f.render_widget(Paragraph::new(Line::from(left_spans)).style(theme.bar_style()), cols[0]);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(quit_pill, theme.badge_keyhint()),
            Span::styled(quit_lbl, Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
        ]))
        .alignment(Alignment::Right)
        .style(theme.bar_style()),
        cols[1],
    );
}

fn centered_rect(pct_x: u16, pct_y: u16, r: Rect) -> Rect {
    let v = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - pct_y) / 2),
            Constraint::Percentage(pct_y),
            Constraint::Percentage((100 - pct_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - pct_x) / 2),
            Constraint::Percentage(pct_x),
            Constraint::Percentage((100 - pct_x) / 2),
        ])
        .split(v[1])[1]
}

fn render_modal_frame(
    f: &mut Frame,
    box_area: Rect,
    title: &str,
    center_title: bool,
    border_col: ratatui::style::Color,
    theme: &Theme,
) -> Rect {
    f.render_widget(Clear, box_area);
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col).bg(theme.bg_canvas))
        .style(Style::default().bg(theme.bg_canvas));
    if !title.is_empty() {
        block = block.title(Span::styled(
            format!(" {title} "),
            Style::default().fg(theme.fg_primary).add_modifier(Modifier::BOLD),
        ));
    }
    if center_title {
        block = block.title_alignment(Alignment::Center);
    }
    let inner = block.inner(box_area);
    f.render_widget(block, box_area);
    f.render_widget(Block::default().style(Style::default().bg(theme.bg_modal).fg(theme.fg_primary)), inner);
    inner
}

fn draw_modal(f: &mut Frame, area: Rect, app: &mut App, modal: &Modal, theme: &Theme) {
    match modal {
        Modal::ConfirmDelete { paths, permanent } => {
            let box_area = centered_rect(50, 22, area);
            let inner = render_modal_frame(f, box_area, "Confirm Delete", false, theme.error, theme);
            let mode = if *permanent { "PERMANENTLY DELETE" } else { "Move to XDG Trash" };
            let text = vec![
                Line::from(""),
                Line::from(Span::styled(
                    format!("  {mode} {} item(s)?", paths.len()),
                    Style::default().fg(theme.error).add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    "  [y / Enter] Confirm    [n / Esc] Cancel",
                    Style::default().fg(theme.fg_primary),
                )),
            ];
            f.render_widget(
                Paragraph::new(text).style(Style::default().bg(theme.bg_modal)).wrap(Wrap { trim: true }),
                inner,
            );
        }
        Modal::Prompt { title, input, .. } => {
            let box_area = centered_rect(58, 16, area);
            let inner = render_modal_frame(f, box_area, title, false, theme.border_modal, theme);
            let line = Line::from(vec![
                Span::styled(" > ", Style::default().fg(theme.accent)),
                Span::styled(format!("{input}█"), Style::default().fg(theme.fg_primary)),
            ]);
            f.render_widget(Paragraph::new(line).style(Style::default().bg(theme.bg_modal)), inner);
        }
        Modal::ArchMenu { cursor } => {
            let max_right = app.hitboxes.right_area.x.saturating_sub(2).max(44);
            let w = max_right.min(54);
            let h = 20u16.min(area.height.saturating_sub(4));
            let x = max_right.saturating_sub(w) / 2 + 1;
            let y = (area.height.saturating_sub(h)) / 2;
            let box_area = Rect::new(x, y, w, h);
            let inner = render_modal_frame(f, box_area, "Arch & Media Utilities [x]", false, theme.border_modal, theme);
            let opts = [
                "Extract archive (.tar.zst, .tar.gz, .zip, .7z)",
                "Open current folder in terminal ($TERMINAL)",
                "Check package owner (pacman -Qo)",
                "Toggle executable permission (chmod +x)",
                "Edit with elevated privileges (sudoedit)",
                "Open image slideshow (inbuilt)",
                "Play video in inbuilt player",
                "Copy selected / current item (yy)",
                "Cut selected / current item (dd)",
                "Paste from clipboard (pp)",
                "Rename selected item (cw)",
                "Move to XDG Trash (D)",
                "Open in Editor ($EDITOR)",
                "Open in Browser / Default App (xdg-open)",
                "Disk Usage Monitor (folders & files) [u]",
                "Trash Bin (view & restore) [t]",
                "Pendrives & Removable Drives [U]",
                "Photo & Data Transfer [P]",
            ];
            let items: Vec<ListItem> = opts
                .iter()
                .enumerate()
                .map(|(i, lbl)| {
                    let st = if i == *cursor {
                        theme.row_selected()
                    } else {
                        Style::default().fg(theme.fg_primary).bg(theme.bg_modal)
                    };
                    ListItem::new(Line::from(Span::styled(format!("  {lbl}"), st)))
                })
                .collect();
            f.render_widget(List::new(items).style(Style::default().bg(theme.bg_modal)), inner);
        }
        Modal::Settings { tab, cursor, rebinding } => {
            let box_area = centered_rect(64, 64, area);
            let inner = render_modal_frame(f, box_area, "Settings", true, theme.border_modal, theme);

            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Length(2), Constraint::Length(2), Constraint::Min(4), Constraint::Length(1)])
                .split(inner);

            let tab_spans: Vec<Span> = SettingsTab::ALL
                .iter()
                .map(|t| {
                    let st = if t == tab {
                        theme.badge_primary()
                    } else {
                        Style::default().fg(theme.fg_secondary)
                    };
                    Span::styled(format!(" {} ", t.label()), st)
                })
                .collect();
            f.render_widget(Paragraph::new(Line::from(tab_spans)), chunks[0]);

            let sec_title = match tab {
                SettingsTab::Appearance => "Configure",
                SettingsTab::Behavior => "Toggle",
                SettingsTab::Media => "Image & Video",
                SettingsTab::Sorting => "Sort Options",
                SettingsTab::Transfer => "Connection, Staging, Commit & Rollback",
                SettingsTab::Keybindings => "Keybindings",
            };
            let rule = "─".repeat(inner.width.saturating_sub(sec_title.len() as u16 + 4) as usize);
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(format!(" {sec_title} "), Style::default().fg(theme.fg_secondary)),
                    Span::styled(rule, Style::default().fg(theme.border_modal)),
                ])),
                chunks[1],
            );

            let rows: Vec<(String, String, bool)> = match tab {
                SettingsTab::Appearance => vec![
                    ("Theme Preset".into(), format!("◀ {} ▶", app.config.appearance.theme.label()), true),
                    ("Nerd Font Icons".into(), toggle_txt(app.config.appearance.nerd_icons), app.config.appearance.nerd_icons),
                    ("Show Hidden Files".into(), toggle_txt(app.config.appearance.show_hidden), app.config.appearance.show_hidden),
                    ("Show Pane Borders".into(), toggle_txt(app.config.appearance.show_borders), app.config.appearance.show_borders),
                    ("Pane Ratios".into(), format!("{:?}", app.config.appearance.pane_ratios), true),
                ],
                SettingsTab::Behavior => vec![
                    ("Show Permissions".into(), toggle_txt(app.config.behavior.show_permissions), app.config.behavior.show_permissions),
                    ("Show Size".into(), toggle_txt(app.config.behavior.show_size), app.config.behavior.show_size),
                    ("Show Timestamps".into(), toggle_txt(app.config.behavior.show_timestamps), app.config.behavior.show_timestamps),
                    ("Confirm Delete".into(), toggle_txt(app.config.behavior.confirm_delete), app.config.behavior.confirm_delete),
                    ("Delete Behavior".into(), if app.config.behavior.use_trash { "XDG Trash".into() } else { "Permanent rm".into() }, app.config.behavior.use_trash),
                    ("Default Editor".into(), app.config.behavior.editor.clone(), true),
                ],
                SettingsTab::Media => vec![
                    ("Image Viewer".into(), format!("◀ {} ▶", app.config.media.image_viewer), true),
                    ("Video Player".into(), format!("◀ {} ▶", app.config.media.video_player), true),
                    ("Video Loop (mpv)".into(), toggle_txt(app.config.media.mpv_loop), app.config.media.mpv_loop),
                    ("Video Mute (mpv)".into(), toggle_txt(app.config.media.mpv_mute), app.config.media.mpv_mute),
                    ("Hardware Decode".into(), toggle_txt(app.config.media.mpv_hwdec), app.config.media.mpv_hwdec),
                    ("Slideshow Interval".into(), format!("{}s", app.config.media.slideshow_seconds), true),
                    ("Terminal Image Mode".into(), format!("◀ {} ▶", app.config.behavior.image_preview.label()), true),
                ],
                SettingsTab::Sorting => vec![
                    ("Sort By".into(), format!("◀ {} ▶", app.config.sorting.by.label()), true),
                    ("Directories First".into(), toggle_txt(app.config.sorting.dirs_first), app.config.sorting.dirs_first),
                    ("Case Sensitive".into(), toggle_txt(app.config.sorting.case_sensitive), app.config.sorting.case_sensitive),
                    ("Reverse Order".into(), toggle_txt(app.config.sorting.reverse), app.config.sorting.reverse),
                ],
                SettingsTab::Transfer => vec![
                    ("Verify Size After Copy".into(), toggle_txt(app.config.transfer.verify_after_copy), app.config.transfer.verify_after_copy),
                    ("Atomic .part Staging".into(), toggle_txt(app.config.transfer.atomic_staging), app.config.transfer.atomic_staging),
                    ("2-Phase Move Commit".into(), toggle_txt(app.config.transfer.two_phase_move), app.config.transfer.two_phase_move),
                    ("Auto Rollback on Fail".into(), toggle_txt(app.config.transfer.auto_rollback_on_fail), app.config.transfer.auto_rollback_on_fail),
                    ("Sync Data on Commit".into(), toggle_txt(app.config.transfer.sync_on_commit), app.config.transfer.sync_on_commit),
                    ("Pre-flight Free Space".into(), toggle_txt(app.config.transfer.check_free_space), app.config.transfer.check_free_space),
                    ("Auto-Popup on Connect".into(), toggle_txt(app.config.transfer.auto_popup_on_connect), app.config.transfer.auto_popup_on_connect),
                    ("I/O & Mount Retries".into(), format!("◀ {} ▶", app.config.transfer.retry_count), true),
                    ("Mount Timeout".into(), format!("◀ {}s ▶", app.config.transfer.mount_timeout_secs), true),
                ],
                SettingsTab::Keybindings => KEYBIND_META
                    .iter()
                    .map(|(act, cat, desc)| {
                        let key = app.config.key_for(act).to_string();
                        (format!("[{cat}] {desc}"), key, true)
                    })
                    .collect(),
            };

            let items: Vec<ListItem> = rows
                .iter()
                .enumerate()
                .map(|(i, (lbl, val, enabled))| {
                    let is_sel = i == *cursor;
                    let val_show = if is_sel && *rebinding {
                        "<press new key...>".to_string()
                    } else {
                        val.clone()
                    };
                    let row_st = if is_sel {
                        theme.row_selected()
                    } else {
                        Style::default().fg(theme.fg_primary)
                    };
                    let val_col = if *enabled { theme.status_enabled } else { theme.fg_secondary };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("  {lbl:<28} "), row_st),
                        Span::styled(val_show, if is_sel { row_st } else { Style::default().fg(val_col) }),
                    ]))
                })
                .collect();
            f.render_widget(List::new(items), chunks[2]);
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    "  Tab: Switch Tab   Enter: Toggle/Cycle   Esc: Save & Close",
                    Style::default().fg(theme.fg_secondary),
                ))),
                chunks[3],
            );
        }
        Modal::Help { query, scroll } => {
            let box_area = centered_rect(72, 74, area);
            let title = format!("Help & Shortcuts (filter: '{query}') [Esc]");
            let inner = render_modal_frame(f, box_area, &title, false, theme.border_modal, theme);
            let q = query.to_lowercase();
            let lines: Vec<ListItem> = KEYBIND_META
                .iter()
                .filter(|(act, cat, desc)| {
                    q.is_empty()
                        || cat.to_lowercase().contains(&q)
                        || desc.to_lowercase().contains(&q)
                        || app.config.key_for(act).to_lowercase().contains(&q)
                })
                .skip(*scroll)
                .map(|(act, cat, desc)| {
                    let k = app.config.key_for(act);
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("  {k:<10}"), Style::default().fg(theme.accent).add_modifier(Modifier::BOLD)),
                        Span::styled(format!("[{cat:<12}] "), Style::default().fg(theme.fg_secondary)),
                        Span::styled(*desc, Style::default().fg(theme.fg_primary)),
                    ]))
                })
                .collect();
            f.render_widget(List::new(lines).style(Style::default().bg(theme.bg_modal)), inner);
        }
        Modal::FuzzyResults { query, results, cursor } => {
            let box_area = centered_rect(74, 65, area);
            let title = format!("Fuzzy Search '{query}' ({} matches)", results.len());
            let inner = render_modal_frame(f, box_area, &title, false, theme.border_modal, theme);
            let items: Vec<ListItem> = results
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let st = if i == *cursor {
                        theme.row_selected()
                    } else {
                        Style::default().fg(theme.fg_primary).bg(theme.bg_modal)
                    };
                    ListItem::new(Line::from(Span::styled(format!("  {}", p.display()), st)))
                })
                .collect();
            f.render_widget(List::new(items).style(Style::default().bg(theme.bg_modal)), inner);
        }
        Modal::DiskUsage {
            root,
            items,
            total_size,
            cursor,
            scanning,
            cached,
        } => {
            let box_area = centered_rect(86, 82, area);
            let status_tag = if *scanning {
                let folders = items.iter().filter(|item| item.is_dir).count();
                if folders > 0 {
                    let remaining = items.iter().filter(|item| item.scanning).count();
                    format!("Scanning {}/{} folders done", folders - remaining, folders)
                } else {
                    "Scanning…".to_owned()
                }
            } else if *cached {
                "Recent scan · r refresh".to_owned()
            } else {
                "Sorted by size (largest first)".to_owned()
            };
            let title = format!("Disk Usage Monitor · {status_tag}");
            let inner = render_modal_frame(f, box_area, &title, false, theme.border_modal, theme);
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(2),
                    Constraint::Length(1),
                    Constraint::Min(0),
                    Constraint::Length(1),
                ])
                .split(inner);

            let total_str = crate::fs_ops::format_bytes(*total_size);
            let total_label = if *scanning { "Counted so far" } else { "Total" };
            let loc_line = Line::from(vec![
                Span::styled(" Location: ", Style::default().fg(theme.icon_folder).add_modifier(Modifier::BOLD)),
                Span::styled(root.display().to_string(), Style::default().fg(theme.fg_primary)),
                Span::styled(
                    format!("   {total_label}: {total_str}  ({} items)", items.len()),
                    Style::default().fg(theme.status_enabled).add_modifier(Modifier::BOLD),
                ),
            ]);
            f.render_widget(
                Paragraph::new(vec![loc_line, Line::from("")])
                    .style(Style::default().bg(theme.bg_modal)),
                chunks[0],
            );

            let hdr_w = chunks[1].width as usize;
            let name_w = hdr_w.saturating_sub(36).max(16);
            let hdr_line = format!(
                " {:<name_w$} {:>9}  {:<12} {:>8}",
                "NAME", "SIZE", "SHARE", "FILES",
                name_w = name_w
            );
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    hdr_line,
                    Style::default().fg(theme.fg_secondary).bg(theme.bg_modal).add_modifier(Modifier::BOLD),
                ))),
                chunks[1],
            );

            if *scanning && items.is_empty() {
                f.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        "  Calculating folder & file sizes...",
                        Style::default().fg(theme.icon_folder).bg(theme.bg_modal),
                    ))),
                    chunks[2],
                );
            } else if items.is_empty() {
                f.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        "  (Empty directory)",
                        Style::default().fg(theme.fg_secondary).bg(theme.bg_modal),
                    ))),
                    chunks[2],
                );
            } else {
                let vis_h = chunks[2].height.max(1) as usize;
                let offset = if *cursor >= vis_h { *cursor - vis_h + 1 } else { 0 };
                let nerd = app.config.appearance.nerd_icons;
                let rows: Vec<ListItem> = items
                    .iter()
                    .enumerate()
                    .skip(offset)
                    .take(vis_h)
                    .map(|(i, it)| {
                        let st = if i == *cursor {
                            theme.row_selected()
                        } else {
                            Style::default().fg(if it.is_dir { theme.icon_folder } else { theme.fg_primary }).bg(theme.bg_modal)
                        };
                        let icon = if it.is_dir {
                            if nerd { " " } else { "[D] " }
                        } else if nerd {
                            " "
                        } else {
                            "    "
                        };
                        let mut label = format!("{icon}{}", it.name);
                        if label.chars().count() > name_w {
                            label = label.chars().take(name_w.saturating_sub(1)).collect::<String>() + "…";
                        }
                        let pct = if *total_size > 0 {
                            (it.size as f64 / *total_size as f64) * 100.0
                        } else {
                            0.0
                        };
                        let filled = ((pct / 100.0) * 6.0).round().clamp(0.0, 6.0) as usize;
                        let bar: String = "█".repeat(filled) + &"░".repeat(6 - filled);
                        let share = format!("{bar} {:>4.1}%", pct);
                        let sz = if it.scanning && it.size == 0 {
                            "scanning…".to_string()
                        } else if it.scanning {
                            format!("~{}", crate::fs_ops::format_bytes(it.size))
                        } else {
                            crate::fs_ops::format_bytes(it.size)
                        };
                        let fc = if it.is_dir {
                            format!("{} f", it.file_count)
                        } else {
                            "file".to_string()
                        };
                        let text = format!(
                            " {:<name_w$} {:>9}  {:<12} {:>8}",
                            label, sz, share, fc,
                            name_w = name_w
                        );
                        ListItem::new(Line::from(Span::styled(text, st)))
                    })
                    .collect();
                f.render_widget(List::new(rows).style(Style::default().bg(theme.bg_modal)), chunks[2]);
            }

            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    " j/k move · Enter drill/open · h/Backspace parent · D trash · r rescan · Esc close",
                    Style::default().fg(theme.fg_secondary).bg(theme.bg_modal),
                ))),
                chunks[3],
            );
        }
        Modal::TrashBin { items, cursor } => {
            let box_area = centered_rect(86, 80, area);
            let title = format!("Trash Bin ({} item(s))", items.len());
            let inner = render_modal_frame(f, box_area, &title, false, theme.border_modal, theme);
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Min(0),
                    Constraint::Length(1),
                ])
                .split(inner);

            let hdr_w = chunks[0].width as usize;
            let name_w = (hdr_w / 3).max(16);
            let orig_w = hdr_w.saturating_sub(name_w + 30).max(14);
            let hdr = format!(
                " {:<name_w$} {:<orig_w$} {:<19} {:>8}",
                "NAME", "ORIGINAL PATH", "DELETED", "SIZE",
                name_w = name_w,
                orig_w = orig_w
            );
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    hdr,
                    Style::default().fg(theme.fg_secondary).bg(theme.bg_modal).add_modifier(Modifier::BOLD),
                ))),
                chunks[0],
            );

            if items.is_empty() {
                f.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        "  Trash is empty.",
                        Style::default().fg(theme.fg_secondary).bg(theme.bg_modal),
                    ))),
                    chunks[1],
                );
            } else {
                let vis_h = chunks[1].height.max(1) as usize;
                let offset = if *cursor >= vis_h { *cursor - vis_h + 1 } else { 0 };
                let nerd = app.config.appearance.nerd_icons;
                let rows: Vec<ListItem> = items
                    .iter()
                    .enumerate()
                    .skip(offset)
                    .take(vis_h)
                    .map(|(i, it)| {
                        let st = if i == *cursor {
                            theme.row_selected()
                        } else {
                            Style::default().fg(if it.is_dir { theme.icon_folder } else { theme.fg_primary }).bg(theme.bg_modal)
                        };
                        let icon = if it.is_dir {
                            if nerd { " " } else { "[D] " }
                        } else if nerd {
                            " "
                        } else {
                            "    "
                        };
                        let mut nm = format!("{icon}{}", it.name);
                        if nm.chars().count() > name_w {
                            nm = nm.chars().take(name_w.saturating_sub(1)).collect::<String>() + "…";
                        }
                        let mut orig = it.orig_path.display().to_string();
                        if orig.chars().count() > orig_w {
                            let skip = orig.chars().count().saturating_sub(orig_w.saturating_sub(1));
                            orig = "…".to_string() + &orig.chars().skip(skip).collect::<String>();
                        }
                        let del = if it.deleted_at.is_empty() { "—" } else { &it.deleted_at };
                        let sz = if it.is_dir {
                            "DIR".to_string()
                        } else {
                            crate::fs_ops::format_bytes(it.size)
                        };
                        let line = format!(
                            " {:<name_w$} {:<orig_w$} {:<19} {:>8}",
                            nm, orig, del, sz,
                            name_w = name_w,
                            orig_w = orig_w
                        );
                        ListItem::new(Line::from(Span::styled(line, st)))
                    })
                    .collect();
                f.render_widget(List::new(rows).style(Style::default().bg(theme.bg_modal)), chunks[1]);
            }

            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    " j/k move · Enter/r restore · D delete permanently · E empty trash · Esc close",
                    Style::default().fg(theme.fg_secondary).bg(theme.bg_modal),
                ))),
                chunks[2],
            );
        }
        Modal::Drives { drives, cursor } => {
            let box_area = centered_rect(80, 62, area);
            let title = format!("Pendrives & Removable Drives ({} detected)", drives.len());
            let inner = render_modal_frame(f, box_area, &title, false, theme.border_modal, theme);
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Min(0),
                    Constraint::Length(1),
                ])
                .split(inner);

            let hdr_w = chunks[0].width as usize;
            let lbl_w = (hdr_w / 4).max(16);
            let mp_w = hdr_w.saturating_sub(lbl_w + 32).max(16);
            let hdr = format!(
                " {:<lbl_w$} {:<12} {:>9}  {:<mp_w$}",
                "DRIVE / LABEL", "DEV / FS", "SIZE", "MOUNT POINT",
                lbl_w = lbl_w,
                mp_w = mp_w
            );
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    hdr,
                    Style::default().fg(theme.fg_secondary).bg(theme.bg_modal).add_modifier(Modifier::BOLD),
                ))),
                chunks[0],
            );

            if drives.is_empty() {
                f.render_widget(
                    Paragraph::new(vec![
                        Line::from(""),
                        Line::from(Span::styled(
                            "  No pendrives, SD cards, or removable USB/MTP folders detected.",
                            Style::default().fg(theme.fg_secondary).bg(theme.bg_modal),
                        )),
                        Line::from(Span::styled(
                            "  Insert a USB drive or connect your phone and press [r] to refresh.",
                            Style::default().fg(theme.fg_secondary).bg(theme.bg_modal),
                        )),
                    ]),
                    chunks[1],
                );
            } else {
                let vis_h = chunks[1].height.max(1) as usize;
                let offset = if *cursor >= vis_h { *cursor - vis_h + 1 } else { 0 };
                let nerd = app.config.appearance.nerd_icons;
                let rows: Vec<ListItem> = drives
                    .iter()
                    .enumerate()
                    .skip(offset)
                    .take(vis_h)
                    .map(|(i, d)| {
                        let mounted = d.mount_point.is_some();
                        let st = if i == *cursor {
                            theme.row_selected()
                        } else if mounted {
                            Style::default().fg(theme.status_enabled).bg(theme.bg_modal)
                        } else {
                            Style::default().fg(theme.fg_primary).bg(theme.bg_modal)
                        };
                        let icon = if d.is_mtp {
                            if nerd { "󰄜 " } else { "[M] " }
                        } else if mounted {
                            if nerd { "󰕓 " } else { "[U] " }
                        } else if nerd {
                            "󰋊 "
                        } else {
                            "[ ] "
                        };
                        let mut lbl = format!("{icon}{}", d.display_name());
                        if lbl.chars().count() > lbl_w {
                            lbl = lbl.chars().take(lbl_w.saturating_sub(1)).collect::<String>() + "…";
                        }
                        let dev_fs = format!("{}·{}", d.name, d.fstype);
                        let sz = if d.size_bytes > 0 {
                            crate::fs_ops::format_bytes(d.size_bytes)
                        } else {
                            "—".into()
                        };
                        let mut mp = d
                            .mount_point
                            .as_ref()
                            .map(|p| {
                                if d.healthy {
                                    p.display().to_string()
                                } else {
                                    format!("{} [STALE · Enter to reconnect]", p.display())
                                }
                            })
                            .unwrap_or_else(|| "(unmounted · Enter to mount)".into());
                        if mp.chars().count() > mp_w {
                            let skip = mp.chars().count().saturating_sub(mp_w.saturating_sub(1));
                            mp = "…".to_string() + &mp.chars().skip(skip).collect::<String>();
                        }
                        let line = format!(
                            " {:<lbl_w$} {:<12} {:>9}  {:<mp_w$}",
                            lbl, dev_fs, sz, mp,
                            lbl_w = lbl_w,
                            mp_w = mp_w
                        );
                        ListItem::new(Line::from(Span::styled(line, st)))
                    })
                    .collect();
                f.render_widget(List::new(rows).style(Style::default().bg(theme.bg_modal)), chunks[1]);
            }

            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    " Enter open/mount · p transfer photos · u unmount · e eject · r refresh · Esc close",
                    Style::default().fg(theme.fg_secondary).bg(theme.bg_modal),
                ))),
                chunks[2],
            );
        }
        Modal::PhotoTransfer {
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
            ..
        } => {
            let box_area = centered_rect(76, 62, area);
            let inner = render_modal_frame(f, box_area, "Photo & Data Transfer [P]", false, theme.border_modal, theme);
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(4),
                    Constraint::Min(7),
                    Constraint::Length(2),
                ])
                .split(inner);

            let scan_line = if *scanning {
                "  Scanning source files...".to_string()
            } else {
                let sz = crate::fs_ops::format_bytes(*total_bytes);
                if *other_count > 0 {
                    format!(
                        "  Ready: {} files ({photo_count} photos, {video_count} videos, {other_count} other) · {sz}",
                        items.len()
                    )
                } else {
                    format!(
                        "  Ready: {} media files ({photo_count} photos, {video_count} videos) · {sz}",
                        items.len()
                    )
                }
            };
            f.render_widget(
                Paragraph::new(vec![
                    Line::from(""),
                    Line::from(vec![
                        Span::styled("  Source: ", Style::default().fg(theme.icon_folder).add_modifier(Modifier::BOLD)),
                        Span::styled(source_label, Style::default().fg(theme.fg_primary)),
                    ]),
                    Line::from(Span::styled(
                        scan_line,
                        Style::default().fg(if *scanning { theme.warn } else { theme.status_enabled }),
                    )),
                ])
                .style(Style::default().bg(theme.bg_modal)),
                chunks[0],
            );

            let dest_disp = dest_candidates
                .get(*dest_idx)
                .map(|(lbl, p)| format!("◀ [{lbl}] {} ▶", p.display()))
                .unwrap_or_else(|| "(none)".into());
            let mode_disp = if *is_move {
                "◀ Move (remove from source) ▶"
            } else {
                "◀ Copy (keep source safe) ▶"
            };
            let rows_data = [
                ("Destination Folder", dest_disp),
                ("File Filter", format!("◀ {} ▶", filter.label())),
                ("Folder Layout", format!("◀ {} ▶", org.label())),
                ("Operation Mode", mode_disp.to_string()),
                ("Duplicates", format!("◀ {} ▶", dup.label())),
                (
                    "Start Transfer",
                    if *scanning {
                        "[ Scanning... ]".to_string()
                    } else {
                        format!("[ ▶ Start Transfer ({} files) ]", items.len())
                    },
                ),
            ];
            let list_items: Vec<ListItem> = rows_data
                .iter()
                .enumerate()
                .map(|(i, (k, v))| {
                    let sel = i == *row_cursor;
                    let st = if sel {
                        theme.row_selected()
                    } else if i == 5 {
                        Style::default().fg(theme.status_enabled).bg(theme.bg_modal).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme.fg_primary).bg(theme.bg_modal)
                    };
                    ListItem::new(Line::from(vec![
                        Span::styled(format!("  {k:<20} "), st),
                        Span::styled(v.clone(), st),
                    ]))
                })
                .collect();
            f.render_widget(List::new(list_items).style(Style::default().bg(theme.bg_modal)), chunks[1]);

            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    " j/k row · ←/→/Space cycle · d custom path · Enter start · Esc close",
                    Style::default().fg(theme.fg_secondary).bg(theme.bg_modal),
                )))
                .style(Style::default().bg(theme.bg_modal)),
                chunks[2],
            );
        }
        Modal::TransferProgress { progress } => {
            let w = area.width.min(72).max(44);
            let h = 12u16.min(area.height.saturating_sub(2));
            let x = (area.width.saturating_sub(w)) / 2;
            let y = (area.height.saturating_sub(h)) / 2;
            let box_area = Rect::new(x, y, w, h);
            let inner = render_modal_frame(f, box_area, &progress.job_title, false, theme.icon_selected, theme);

            let pct = if progress.bytes_total > 0 {
                (progress.bytes_done as f64 / progress.bytes_total as f64).clamp(0.0, 1.0)
            } else if progress.files_total > 0 {
                (progress.files_done as f64 / progress.files_total as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let bar_w = (inner.width as usize).saturating_sub(12).max(10);
            let filled = ((bar_w as f64) * pct).round() as usize;
            let bar = format!(
                " [{}{}] {:>5.1}%",
                "█".repeat(filled),
                "─".repeat(bar_w.saturating_sub(filled)),
                pct * 100.0
            );

            let done_sz = crate::fs_ops::format_bytes(progress.bytes_done);
            let tot_sz = crate::fs_ops::format_bytes(progress.bytes_total);
            let spd = crate::fs_ops::format_bytes(progress.speed_bps as u64);
            let eta = if progress.eta_secs > 0 {
                format!("~{}s", progress.eta_secs)
            } else {
                "—".into()
            };
            let skip_str = if progress.skipped > 0 {
                format!("  ·  Skipped: {}", progress.skipped)
            } else {
                String::new()
            };

            let lines = vec![
                Line::from(vec![
                    Span::styled(" Stage: ", Style::default().fg(theme.fg_secondary)),
                    Span::styled(&progress.phase, Style::default().fg(theme.status_enabled).add_modifier(Modifier::BOLD)),
                ]),
                Line::from(vec![
                    Span::styled(" File:  ", Style::default().fg(theme.fg_secondary)),
                    Span::styled(&progress.current_file, Style::default().fg(theme.fg_primary).add_modifier(Modifier::BOLD)),
                ]),
                Line::from(vec![
                    Span::styled(" Dest:  ", Style::default().fg(theme.fg_secondary)),
                    Span::styled(progress.dest_dir.display().to_string(), Style::default().fg(theme.fg_secondary)),
                ]),
                Line::from(""),
                Line::from(Span::styled(bar, Style::default().fg(theme.icon_selected).add_modifier(Modifier::BOLD))),
                Line::from(Span::styled(
                    format!(
                        " {done_sz} / {tot_sz}  ·  {}/{} files  ·  {spd}/s  ·  ETA {eta}{skip_str}",
                        progress.files_done, progress.files_total
                    ),
                    Style::default().fg(theme.fg_primary),
                )),
                Line::from(""),
                Line::from(Span::styled(
                    " [b] Background   [k] Stop & Keep   [Esc/c] Cancel & Rollback",
                    Style::default().fg(theme.fg_secondary),
                )),
            ];
            f.render_widget(
                Paragraph::new(lines).style(Style::default().bg(theme.bg_modal)).wrap(Wrap { trim: true }),
                inner,
            );
        }
        Modal::ImageViewer { path, dims, dims_px, rows, png, zoom, slideshow, .. } => {
            let box_area = centered_rect(94, 92, area);
            f.render_widget(Clear, box_area);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let slide_tag = if *slideshow { " · Slideshow ON" } else { "" };
            let block = Block::default()
                .title(Span::styled(
                    format!("   {name} · {dims} · {zoom}x{slide_tag} "),
                    Style::default().fg(theme.fg_primary).add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(theme.pane_border(true))
                .style(Style::default().bg(theme.bg_canvas));
            let inner = block.inner(box_area);
            f.render_widget(block, box_area);

            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(3), Constraint::Length(1)])
                .split(inner);

            if let Some(bytes) = png {
                if chunks[0].width > 4 && chunks[0].height > 2 {
                    let box_rect = Rect::new(
                        chunks[0].x + 1,
                        chunks[0].y,
                        chunks[0].width.saturating_sub(2),
                        chunks[0].height,
                    );
                    let r = fit_rect_aspect(box_rect, dims_px.0, dims_px.1);
                    app.kitty_target = Some((path.clone(), bytes.clone(), r));
                }
            } else {
                let lines: Vec<Line> = rows
                    .iter()
                    .take(chunks[0].height as usize)
                    .map(|row| {
                        let mut spans = Vec::with_capacity(row.len() + 1);
                        let pad = (chunks[0].width as usize).saturating_sub(row.len()) / 2;
                        if pad > 0 {
                            spans.push(Span::raw(" ".repeat(pad)));
                        }
                        for &(top, bot) in row {
                            spans.push(Span::styled("▀", Style::default().fg(top).bg(bot)));
                        }
                        Line::from(spans)
                    })
                    .collect();
                f.render_widget(Paragraph::new(lines), chunks[0]);
            }
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" ←/→ ", theme.badge_keyhint()),
                    Span::styled(" Prev/Next  ", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                    Span::styled(" s ", theme.badge_keyhint()),
                    Span::styled(" Slideshow  ", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                    Span::styled(" o ", theme.badge_keyhint()),
                    Span::styled(" External  ", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                    Span::styled(" Esc ", theme.badge_keyhint()),
                    Span::styled(" Close", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                ]))
                .style(theme.bar_style()),
                chunks[1],
            );
        }
        Modal::VideoPlayer { title, rows, position, duration, paused, muted, loop_play } => {
            let box_area = centered_rect(94, 92, area);
            f.render_widget(Clear, box_area);
            let st_txt = if *paused { "PAUSED" } else { "PLAYING" };
            let m_txt = if *muted { " · MUTED" } else { "" };
            let l_txt = if *loop_play { " · LOOP" } else { "" };
            let block = Block::default()
                .title(Span::styled(
                    format!("   {title} [{st_txt}{m_txt}{l_txt}] "),
                    Style::default().fg(theme.fg_primary).add_modifier(Modifier::BOLD),
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(theme.pane_border(true))
                .style(Style::default().bg(theme.bg_canvas));
            let inner = block.inner(box_area);
            f.render_widget(block, box_area);

            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(3), Constraint::Length(1), Constraint::Length(1)])
                .split(inner);

            if rows.is_empty() {
                f.render_widget(
                    Paragraph::new(Line::from(Span::styled(" Starting video decoder...", Style::default().fg(theme.fg_secondary)))),
                    chunks[0],
                );
            } else {
                let lines: Vec<Line> = rows
                    .iter()
                    .take(chunks[0].height as usize)
                    .map(|row| {
                        let mut spans = Vec::with_capacity(row.len() + 1);
                        let pad = (chunks[0].width as usize).saturating_sub(row.len()) / 2;
                        if pad > 0 {
                            spans.push(Span::raw(" ".repeat(pad)));
                        }
                        for &(top, bot) in row {
                            spans.push(Span::styled("▀", Style::default().fg(top).bg(bot)));
                        }
                        Line::from(spans)
                    })
                    .collect();
                f.render_widget(Paragraph::new(lines), chunks[0]);
            }

            let frac = if *duration > 0.0 { (*position / *duration).clamp(0.0, 1.0) } else { 0.0 };
            let bar_w = (chunks[1].width as usize).saturating_sub(18).max(8);
            let filled = ((bar_w as f64) * frac).round() as usize;
            let bar = format!(
                " {} [{}{}] {} ",
                fmt_secs(*position),
                "█".repeat(filled),
                "─".repeat(bar_w.saturating_sub(filled)),
                fmt_secs(*duration)
            );
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(bar, Style::default().fg(theme.accent)))),
                chunks[1],
            );

            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" Space ", theme.badge_keyhint()),
                    Span::styled(" Play/Pause  ", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                    Span::styled(" ←/→ ", theme.badge_keyhint()),
                    Span::styled(" Seek 5s  ", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                    Span::styled(" m ", theme.badge_keyhint()),
                    Span::styled(" Mute  ", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                    Span::styled(" r ", theme.badge_keyhint()),
                    Span::styled(" Loop  ", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                    Span::styled(" Esc ", theme.badge_keyhint()),
                    Span::styled(" Close", Style::default().fg(theme.fg_primary).bg(theme.bg_header_bar)),
                ]))
                .style(theme.bar_style()),
                chunks[2],
            );
        }
    }
}

fn fmt_secs(s: f64) -> String {
    let tot = s.max(0.0) as u64;
    format!("{:02}:{:02}", tot / 60, tot % 60)
}

fn draw_toasts(f: &mut Frame, area: Rect, app: &App, theme: &Theme) {
    let nerd = app.config.appearance.nerd_icons;
    for (i, t) in app.toasts.iter().rev().take(3).enumerate() {
        let icon = if t.is_error {
            if nerd { "󰅙 " } else { "! " }
        } else if nerd {
            "󰄬 "
        } else {
            "i "
        };
        let title = if t.is_error { " Error " } else { " Info " };
        let text = format!(" {icon}{}", t.message);
        let w = (text.chars().count() as u16 + 4)
            .max(title.len() as u16 + 4)
            .min(area.width.saturating_sub(4));
        let y = area.height.saturating_sub(5 + (i as u16) * 3);
        let x = area.width.saturating_sub(w + 2);
        let rect = Rect::new(x, y, w, 3);
        let color = if t.is_error { theme.error } else { theme.status_enabled };
        let inner = render_modal_frame(f, rect, title, false, color, theme);
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                text,
                Style::default().fg(color).bg(theme.bg_modal),
            ))),
            inner,
        );
    }
}

fn toggle_txt(v: bool) -> String {
    if v { "[x] Enabled".into() } else { "[ ] Disabled".into() }
}
