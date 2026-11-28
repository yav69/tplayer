use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Constraint, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Cell, Clear, Padding, Paragraph, Row, Table, Widget, Wrap},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::{
    app::{App, Focus, SideView, StatusLevel, UiAreas},
    model::{compact_number, format_duration, Artwork, Track},
    settings::{HorizontalDock, UiSettings, VerticalDock, SETTING_COUNT},
    visualizer::CAVA_MAX_VALUE,
};

// The interface chrome follows the terminal's ANSI palette. Chafa artwork is
// parsed separately and may use the extended 256-color palette.
const ACCENT: Color = Color::Cyan;
const SECONDARY: Color = Color::Green;
const WARNING: Color = Color::Yellow;
const MUTED: Color = Color::DarkGray;
const ERROR: Color = Color::Red;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    app.areas = UiAreas::default();
    frame.render_widget(
        Block::new().style(Style::default().fg(Color::Reset).bg(Color::Reset)),
        area,
    );

    if area.width < 88 || area.height < 24 {
        draw_too_small(frame, area);
        return;
    }

    let settings = app.settings.clone();
    let mut workspace = area;
    let mut file_bar = Rect::default();
    let mut message = Rect::default();
    let mut status = Rect::default();

    if settings.file_bar_dock == VerticalDock::Top {
        file_bar = take_vertical(&mut workspace, settings.file_bar_height, VerticalDock::Top);
    }
    if settings.status_dock == VerticalDock::Top {
        status = take_vertical(&mut workspace, settings.status_height, VerticalDock::Top);
    }
    if settings.message_dock == VerticalDock::Top {
        message = take_vertical(&mut workspace, settings.message_height, VerticalDock::Top);
    }
    if settings.file_bar_dock == VerticalDock::Bottom {
        file_bar = take_vertical(
            &mut workspace,
            settings.file_bar_height,
            VerticalDock::Bottom,
        );
    }
    if settings.status_dock == VerticalDock::Bottom {
        status = take_vertical(&mut workspace, settings.status_height, VerticalDock::Bottom);
    }
    if settings.message_dock == VerticalDock::Bottom {
        message = take_vertical(
            &mut workspace,
            settings.message_height,
            VerticalDock::Bottom,
        );
    }

    if !file_bar.is_empty() {
        draw_file_bar(frame, app, file_bar);
    }
    draw_workspace(frame, app, workspace);
    if !message.is_empty() {
        draw_message_line(frame, app, message);
    }
    if !status.is_empty() {
        draw_status_line(frame, app, status);
    }

    if app.local_prompt.is_some() {
        draw_local_prompt(frame, app, area);
    }
    if app.help_visible {
        draw_help(frame, area);
    }
    if app.settings_visible {
        draw_settings(frame, app, area);
    }
}

fn draw_file_bar(frame: &mut Frame, app: &App, area: Rect) {
    let columns = Layout::horizontal([Constraint::Min(24), Constraint::Length(28)]).split(area);
    let bar_style = Style::default()
        .fg(Color::Reset)
        .bg(Color::Reset)
        .add_modifier(Modifier::REVERSED);
    frame.render_widget(
        Paragraph::new(" Tplayer/music/playlist.m3u").style(bar_style),
        columns[0],
    );

    let state = if !app.player_available {
        "mpv offline"
    } else if app.loading {
        "loading"
    } else if app.current_track().is_none() {
        "stopped"
    } else if app.paused {
        "paused"
    } else {
        "playing"
    };
    let marker = if app.queue.is_empty() {
        "[saved]"
    } else {
        "[modified]"
    };
    frame.render_widget(
        Paragraph::new(format!("{state} {marker} "))
            .alignment(Alignment::Right)
            .style(bar_style),
        columns[1],
    );
}

fn draw_workspace(frame: &mut Frame, app: &mut App, area: Rect) {
    let sidebar_width = area
        .width
        .saturating_mul(app.settings.sidebar_width_percent.min(100))
        / 100;
    let (player, sidebar) = split_horizontal(area, sidebar_width, app.settings.sidebar_dock);
    draw_player_buffer(frame, app, player);
    draw_side_buffer(frame, app, sidebar);
}

fn draw_player_buffer(frame: &mut Frame, app: &mut App, area: Rect) {
    let mut editor = area;
    let audio = take_vertical(
        &mut editor,
        app.settings.audio_height,
        app.settings.audio_dock,
    );
    draw_editor(frame, app, editor);
    if !audio.is_empty() {
        draw_audio_info(frame, app, audio);
    }
}

fn draw_editor(frame: &mut Frame, app: &mut App, area: Rect) {
    let (content, gutter) =
        split_horizontal(area, app.settings.gutter_width, app.settings.gutter_dock);
    if !gutter.is_empty() {
        draw_gutter(frame, gutter, app.settings.gutter_dock);
    }

    let body = content.inner(Margin::new(
        app.settings.horizontal_padding,
        app.settings.vertical_padding,
    ));
    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(2),
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(app.settings.spectrum_height),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(app.settings.transport_height),
    ])
    .split(body);

    let queue_len = app.queue.len();
    let track_number = app.current_index.map(|index| index + 1);
    let (title, artist, metadata) = app
        .current_track()
        .map(|track| {
            (
                track.title.clone(),
                track.artist.clone(),
                format!(
                    "  ·  {}  ·  ▶ {}  ·  ♥ {}",
                    track.genre.as_deref().unwrap_or("—"),
                    compact_number(track.plays),
                    compact_number(track.likes)
                ),
            )
        })
        .unwrap_or_else(|| {
            (
                "no track selected".to_owned(),
                "press / to find music".to_owned(),
                String::new(),
            )
        });
    let duration = app
        .duration
        .or_else(|| app.current_track().and_then(|track| track.duration));
    let ratio = duration
        .filter(|duration| *duration > 0.0)
        .map(|duration| (app.position / duration).clamp(0.0, 1.0))
        .unwrap_or(0.0);

    let number = track_number
        .map(|number| format!("{number:02}"))
        .unwrap_or_else(|| "--".to_owned());
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("track ", Style::default().fg(MUTED)),
            Span::styled(number, Style::default().fg(WARNING)),
            Span::styled(format!(" / {queue_len:02}"), Style::default().fg(MUTED)),
        ])),
        rows[0],
    );

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("# ", Style::default().fg(ACCENT)),
            Span::styled(
                title.clone(),
                Style::default()
                    .fg(Color::Reset)
                    .add_modifier(Modifier::BOLD),
            ),
        ])),
        rows[2],
    );

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("artist = ", Style::default().fg(MUTED)),
            Span::styled(artist, Style::default().fg(SECONDARY)),
            Span::styled("  /  SoundCloud", Style::default().fg(MUTED)),
            Span::styled(metadata, Style::default().fg(MUTED)),
        ])),
        rows[3],
    );

    draw_track_context(frame, app, rows[4]);
    if !rows[5].is_empty() {
        frame.render_widget(Spectrum::new(&app.spectrum), rows[5]);
    }
    frame.render_widget(Paragraph::new(progress_line(rows[6].width, ratio)), rows[6]);
    draw_time_line(frame, app.position, duration, ratio, rows[7]);
    draw_transport(frame, app, rows[8]);
}

fn draw_gutter(frame: &mut Frame, area: Rect, dock: HorizontalDock) {
    let lines = (1..=area.height)
        .map(|line| {
            let style = if line == 3 {
                Style::default().fg(ACCENT)
            } else {
                Style::default().fg(MUTED)
            };
            Line::from(Span::styled(format!("{:>3} ", line), style))
        })
        .collect::<Vec<_>>();
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(if dock == HorizontalDock::Left {
                    Borders::RIGHT
                } else {
                    Borders::LEFT
                })
                .border_style(Style::default().fg(MUTED)),
        ),
        area,
    );
}

fn draw_track_context(frame: &mut Frame, app: &mut App, area: Rect) {
    if app.current_track().is_none() {
        frame.render_widget(
            Paragraph::new("~ artwork and lyrics will appear here")
                .style(Style::default().fg(MUTED)),
            area,
        );
        return;
    }

    if area.height < 4 || area.width < 36 {
        let text = if app.lyrics_loading {
            "◐ searching lyrics…".to_owned()
        } else if let Some(lyrics) = app.lyrics.as_ref() {
            let active = lyrics.active_line(app.position).unwrap_or(0);
            lyrics
                .lines
                .get(active)
                .map(|line| line.text.clone())
                .unwrap_or_else(|| "~ lyrics not found".to_owned())
        } else {
            "~ lyrics not found".to_owned()
        };
        frame.render_widget(Paragraph::new(text).style(Style::default().fg(MUTED)), area);
        return;
    }

    if app.settings.artwork_width_percent == 0 {
        draw_lyrics(frame, app, area);
        return;
    }

    let art_width = area
        .height
        .min(app.settings.artwork_max_height)
        .saturating_mul(2)
        .min(
            area.width
                .saturating_mul(app.settings.artwork_width_percent.min(100))
                / 100,
        )
        .max(1);
    let art_height = art_width.div_ceil(2).min(area.height).max(1);
    let (lyrics_area, artwork_column) =
        split_horizontal(area, art_width.saturating_add(1), app.settings.artwork_dock);
    let art_area = Rect::new(
        artwork_column
            .x
            .saturating_add((app.settings.artwork_dock == HorizontalDock::Right) as u16),
        artwork_column.y + artwork_column.height.saturating_sub(art_height) / 2,
        art_width.min(artwork_column.width),
        art_height,
    );

    app.request_artwork_render(art_area.width, art_area.height);
    let requested = (app.context_generation, art_area.width, art_area.height);
    if let Some(rendered) = app
        .rendered_artwork
        .as_ref()
        .filter(|rendered| rendered.width == art_area.width && rendered.height == art_area.height)
    {
        frame.render_widget(Paragraph::new(rendered.text.clone()), art_area);
    } else if app.artwork_render_failed == Some(requested) {
        if let Some(artwork) = app.artwork.as_ref() {
            frame.render_widget(ArtworkWidget::new(artwork), art_area);
        }
    } else if app.artwork.is_some() {
        frame.render_widget(
            Paragraph::new("◐ chafa…")
                .alignment(Alignment::Center)
                .style(Style::default().fg(MUTED)),
            art_area,
        );
    } else {
        let message = if app.artwork_loading {
            "┌ loading cover…"
        } else if app.artwork_error.is_some() {
            "┌ cover unavailable"
        } else {
            "┌ no cover"
        };
        frame.render_widget(
            Paragraph::new(message)
                .style(Style::default().fg(MUTED))
                .block(
                    Block::default()
                        .borders(Borders::LEFT | Borders::BOTTOM)
                        .border_style(Style::default().fg(MUTED)),
                ),
            art_area,
        );
    }

    draw_lyrics(frame, app, lyrics_area);
}

fn draw_time_line(frame: &mut Frame, position: f64, duration: Option<f64>, ratio: f64, area: Rect) {
    let columns = Layout::horizontal([
        Constraint::Length(9),
        Constraint::Min(4),
        Constraint::Length(10),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(format_duration(Some(position))).style(Style::default().fg(MUTED)),
        columns[0],
    );
    frame.render_widget(
        Paragraph::new(format!("{:.0}%", ratio * 100.0))
            .alignment(Alignment::Center)
            .style(Style::default().fg(MUTED)),
        columns[1],
    );
    let remaining = duration
        .map(|duration| format!("-{}", format_duration(Some((duration - position).max(0.0)))))
        .unwrap_or_else(|| "--:--".to_owned());
    frame.render_widget(
        Paragraph::new(remaining)
            .alignment(Alignment::Right)
            .style(Style::default().fg(MUTED)),
        columns[2],
    );
}

fn draw_transport(frame: &mut Frame, app: &mut App, area: Rect) {
    let buttons = Layout::horizontal([
        Constraint::Length(9),
        Constraint::Length(9),
        Constraint::Length(9),
        Constraint::Min(2),
        Constraint::Length(11),
    ])
    .spacing(1)
    .split(area);
    let labels = [
        "PREV",
        if app.paused || app.idle {
            "PLAY"
        } else {
            "PAUSE"
        },
        "NEXT",
        if app.repeat { "RPT ON" } else { "RPT OFF" },
    ];
    let areas = [buttons[0], buttons[1], buttons[2], buttons[4]];
    for (index, (label, button_area)) in labels.into_iter().zip(areas).enumerate() {
        let color = if index == 1 {
            ACCENT
        } else if index == 3 && app.repeat {
            WARNING
        } else {
            MUTED
        };
        frame.render_widget(
            Paragraph::new(label)
                .alignment(Alignment::Center)
                .style(Style::default().fg(color))
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_style(Style::default().fg(color)),
                ),
            button_area,
        );
        app.areas.controls[index] = button_area;
    }
}

fn draw_audio_info(frame: &mut Frame, app: &mut App, area: Rect) {
    let block = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(MUTED));
    let inner = block.inner(area).inner(Margin::new(3, 0));
    frame.render_widget(block, area);
    let columns =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).split(inner);

    let volume_rows =
        Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).split(columns[0]);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("VOLUME", Style::default().fg(MUTED)),
            Span::styled(
                format!("  {:.0}%", app.volume),
                Style::default().fg(Color::Reset),
            ),
        ])),
        volume_rows[0],
    );
    frame.render_widget(
        Paragraph::new(slider_line(volume_rows[1].width, app.volume / 100.0)),
        volume_rows[1],
    );
    app.areas.volume = volume_rows[1];

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("128 BARS", Style::default().fg(MUTED)),
            Span::styled("  /  ", Style::default().fg(MUTED)),
            Span::styled(
                if app.visualizer_available {
                    "CAVA LIVE"
                } else {
                    "CAVA OFF"
                },
                Style::default().fg(if app.visualizer_available {
                    SECONDARY
                } else {
                    ERROR
                }),
            ),
        ]))
        .alignment(Alignment::Center)
        .block(
            Block::default()
                .borders(Borders::LEFT)
                .border_style(Style::default().fg(MUTED)),
        ),
        columns[1],
    );
}

fn draw_side_buffer(frame: &mut Frame, app: &mut App, area: Rect) {
    let outer = Block::default()
        .borders(if app.settings.sidebar_dock == HorizontalDock::Left {
            Borders::RIGHT
        } else {
            Borders::LEFT
        })
        .border_style(Style::default().fg(MUTED));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    let mut list_area = inner;
    let mut header = Rect::default();
    let mut search = Rect::default();
    if app.settings.side_header_dock == VerticalDock::Top {
        header = take_vertical(
            &mut list_area,
            app.settings.side_header_height,
            VerticalDock::Top,
        );
    }
    if app.settings.search_dock == VerticalDock::Top {
        search = take_vertical(
            &mut list_area,
            app.settings.search_height,
            VerticalDock::Top,
        );
    }
    if app.settings.side_header_dock == VerticalDock::Bottom {
        header = take_vertical(
            &mut list_area,
            app.settings.side_header_height,
            VerticalDock::Bottom,
        );
    }
    if app.settings.search_dock == VerticalDock::Bottom {
        search = take_vertical(
            &mut list_area,
            app.settings.search_height,
            VerticalDock::Bottom,
        );
    }
    if !header.is_empty() {
        draw_side_header(frame, app, header);
    }
    if !search.is_empty() {
        draw_side_search(frame, app, search);
    }
    match app.side_view {
        SideView::Queue => draw_track_list(frame, app, list_area, TrackListKind::Queue),
        SideView::Results => draw_track_list(frame, app, list_area, TrackListKind::Results),
        SideView::Recommendations => {
            draw_track_list(frame, app, list_area, TrackListKind::Recommendations)
        }
        SideView::Playlists => draw_playlist_list(frame, app, list_area),
        SideView::Account => draw_track_list(frame, app, list_area, TrackListKind::Account),
        SideView::Artist => draw_artist_view(frame, app, list_area),
    }
}

fn draw_side_header(frame: &mut Frame, app: &mut App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Length(2)]).split(area);
    let tabs = Layout::horizontal([
        Constraint::Ratio(1, 6),
        Constraint::Ratio(1, 6),
        Constraint::Ratio(1, 6),
        Constraint::Ratio(1, 6),
        Constraint::Ratio(1, 6),
        Constraint::Ratio(1, 6),
    ])
    .split(rows[0]);
    let labels = ["1 Q", "2 S", "3 R", "4 P", "5 A", "6 U"];
    for (index, ((view, label), area)) in SideView::ALL
        .into_iter()
        .zip(labels)
        .zip(tabs.iter().copied())
        .enumerate()
    {
        frame.render_widget(
            Paragraph::new(label)
                .alignment(Alignment::Center)
                .style(tab_style(app.side_view == view)),
            area,
        );
        app.areas.side_tabs[index] = area;
    }

    let (title, count, loading) = match app.side_view {
        SideView::Queue => ("queue.m3u", app.queue.len(), false),
        SideView::Results => ("search.m3u", app.results.len(), app.searching),
        SideView::Recommendations => (
            "recommended.m3u",
            app.recommendations.len(),
            app.recommendations_loading,
        ),
        SideView::Playlists => (
            "playlists.sc",
            app.playlists.len(),
            app.playlists_loading || app.playlist_loading,
        ),
        SideView::Account => (
            app.account_profile
                .as_ref()
                .map(|profile| profile.username.as_str())
                .unwrap_or("account.sc"),
            app.account_tracks.len(),
            app.account_loading,
        ),
        SideView::Artist => (
            app.artist_profile
                .as_ref()
                .map(|profile| profile.username.as_str())
                .unwrap_or("artist.sc"),
            app.artist_tracks.len() + app.artist_playlists.len(),
            app.artist_loading,
        ),
    };
    let summary = Layout::horizontal([Constraint::Min(8), Constraint::Length(9)]).split(rows[1]);
    frame.render_widget(
        Paragraph::new(format!(" {title}"))
            .style(Style::default().fg(Color::Reset))
            .block(
                Block::default()
                    .borders(Borders::BOTTOM)
                    .border_style(Style::default().fg(MUTED)),
            ),
        summary[0],
    );
    frame.render_widget(
        Paragraph::new(if loading {
            "loading ".to_owned()
        } else {
            format!("{count} ln ")
        })
        .alignment(Alignment::Right)
        .style(Style::default().fg(if loading { WARNING } else { MUTED }))
        .block(
            Block::default()
                .borders(Borders::BOTTOM)
                .border_style(Style::default().fg(MUTED)),
        ),
        summary[1],
    );
}

fn tab_style(active: bool) -> Style {
    if active {
        Style::default()
            .fg(Color::Reset)
            .add_modifier(Modifier::REVERSED | Modifier::BOLD)
    } else {
        Style::default().fg(MUTED)
    }
}

fn draw_side_search(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::Search;
    let block = Block::default()
        .borders(Borders::BOTTOM)
        .border_style(Style::default().fg(if focused { ACCENT } else { MUTED }));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let columns = Layout::horizontal([
        Constraint::Length(2),
        Constraint::Min(2),
        Constraint::Length(8),
    ])
    .split(inner);

    let prompt = if app.searching {
        const FRAMES: [&str; 4] = ["◐", "◓", "◑", "◒"];
        FRAMES[app.tick as usize % FRAMES.len()]
    } else {
        ">"
    };
    frame.render_widget(
        Paragraph::new(prompt).style(Style::default().fg(ACCENT)),
        columns[0],
    );

    let cursor_width = UnicodeWidthStr::width(&app.query[..app.query_cursor]);
    let visible_width = usize::from(columns[1].width.saturating_sub(1)).max(1);
    let scroll = cursor_width.saturating_sub(visible_width);
    if app.query.is_empty() && !focused {
        frame.render_widget(
            Paragraph::new("find track...").style(Style::default().fg(MUTED)),
            columns[1],
        );
    } else {
        frame.render_widget(
            Paragraph::new(app.query.as_str()).scroll((0, scroll.min(u16::MAX as usize) as u16)),
            columns[1],
        );
    }
    frame.render_widget(
        Paragraph::new("[enter]")
            .alignment(Alignment::Right)
            .style(Style::default().fg(MUTED)),
        columns[2],
    );
    app.areas.search_input = Rect::new(
        columns[0].x,
        columns[0].y,
        columns[0].width + columns[1].width,
        columns[0].height,
    );
    app.areas.search_button = columns[2];

    if focused && !app.help_visible && !app.settings_visible {
        let cursor_x = columns[1]
            .x
            .saturating_add((cursor_width.saturating_sub(scroll)) as u16)
            .min(columns[1].right().saturating_sub(1));
        frame.set_cursor_position((cursor_x, columns[1].y));
    }
}

#[derive(Clone, Copy)]
enum TrackListKind {
    Queue,
    Results,
    Recommendations,
    Account,
    Artist,
}

fn draw_track_list(frame: &mut Frame, app: &mut App, area: Rect, kind: TrackListKind) {
    match kind {
        TrackListKind::Queue => app.areas.queue_rows = area,
        TrackListKind::Results => app.areas.results_rows = area,
        TrackListKind::Recommendations => app.areas.recommendations_rows = area,
        TrackListKind::Account => app.areas.account_rows = area,
        TrackListKind::Artist => app.areas.artist_tracks_rows = area,
    }
    let (tracks, loading, error) = match kind {
        TrackListKind::Queue => (&app.queue, false, None),
        TrackListKind::Results => (&app.results, app.searching, None),
        TrackListKind::Recommendations => (
            &app.recommendations,
            app.recommendations_loading,
            app.recommendations_error.as_deref(),
        ),
        TrackListKind::Account => (
            &app.account_tracks,
            app.account_loading,
            app.account_error.as_deref(),
        ),
        TrackListKind::Artist => (
            &app.artist_tracks,
            app.artist_loading,
            app.artist_error.as_deref(),
        ),
    };
    if loading && tracks.is_empty() {
        draw_empty_panel(frame, area, "◐ loading SoundCloud…", WARNING);
        return;
    }
    if let Some(error) = error {
        draw_empty_panel(frame, area, error, ERROR);
        return;
    }
    if tracks.is_empty() {
        let label = match kind {
            TrackListKind::Queue => "~ queue is empty\n~ add tracks from search.m3u",
            TrackListKind::Results => "~ no search results\n~ press / and type a query",
            TrackListKind::Recommendations => "~ no recommendations\n~ select a SoundCloud track",
            TrackListKind::Account => "~ account library is empty\n~ run: tp login",
            TrackListKind::Artist => "~ artist has no public tracks",
        };
        draw_empty_panel(frame, area, label, MUTED);
        return;
    }

    let search_result = !matches!(kind, TrackListKind::Queue);
    let row_height = app.settings.track_row_height.max(2);
    let rows = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| {
            track_row(
                track,
                index,
                matches!(kind, TrackListKind::Queue) && app.current_index == Some(index),
                search_result,
                row_height,
            )
        })
        .collect::<Vec<_>>();
    let table = Table::new(
        rows,
        [
            Constraint::Length(6),
            Constraint::Min(8),
            Constraint::Length(7),
        ],
    )
    .column_spacing(1)
    .row_highlight_style(
        Style::default()
            .fg(Color::Reset)
            .add_modifier(Modifier::REVERSED),
    );

    match kind {
        TrackListKind::Queue => frame.render_stateful_widget(table, area, &mut app.queue_state),
        TrackListKind::Results => frame.render_stateful_widget(table, area, &mut app.results_state),
        TrackListKind::Recommendations => {
            frame.render_stateful_widget(table, area, &mut app.recommendations_state)
        }
        TrackListKind::Account => frame.render_stateful_widget(table, area, &mut app.account_state),
        TrackListKind::Artist => {
            frame.render_stateful_widget(table, area, &mut app.artist_tracks_state)
        }
    }

    let offset = match kind {
        TrackListKind::Queue => app.queue_state.offset(),
        TrackListKind::Results => app.results_state.offset(),
        TrackListKind::Recommendations => app.recommendations_state.offset(),
        TrackListKind::Account => app.account_state.offset(),
        TrackListKind::Artist => app.artist_tracks_state.offset(),
    };
    draw_track_thumbnails(frame, area, tracks, &app.thumbnails, offset, row_height);
}

fn track_row(
    track: &Track,
    index: usize,
    current: bool,
    search_result: bool,
    row_height: u16,
) -> Row<'static> {
    let number = if current {
        ">".to_owned()
    } else {
        format!("{:02}", index + 1)
    };
    let base_style = if current {
        Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Reset)
    };
    let details = Text::from(vec![
        Line::from(Span::styled(track.title.clone(), base_style)),
        Line::from(Span::styled(
            track.artist.clone(),
            Style::default().fg(MUTED),
        )),
    ]);
    let secondary = if search_result {
        format!(
            "{}{}",
            if track.user_liked { "♥" } else { "" },
            compact_number(track.plays)
        )
    } else {
        String::new()
    };
    let timing = Text::from(vec![
        Line::from(format_duration(track.duration)).alignment(Alignment::Right),
        Line::from(Span::styled(secondary, Style::default().fg(MUTED))).alignment(Alignment::Right),
    ]);
    let mut number_lines = (1..row_height).map(|_| Line::raw("")).collect::<Vec<_>>();
    number_lines.push(Line::from(number));
    let number = Text::from(number_lines);
    Row::new(vec![
        Cell::from(number).style(if current {
            Style::default().fg(ACCENT)
        } else {
            Style::default().fg(MUTED)
        }),
        Cell::from(details),
        Cell::from(timing),
    ])
    .height(row_height)
}

fn draw_track_thumbnails(
    frame: &mut Frame,
    area: Rect,
    tracks: &[Track],
    thumbnails: &std::collections::HashMap<String, Artwork>,
    offset: usize,
    row_height: u16,
) {
    let visible_rows = usize::from(area.height / row_height.max(1));
    for (visual_index, track) in tracks.iter().skip(offset).take(visible_rows).enumerate() {
        let thumbnail_area = Rect::new(
            area.x,
            area.y
                .saturating_add((visual_index * usize::from(row_height)) as u16),
            5.min(area.width),
            row_height.saturating_sub(1).max(1).min(area.height),
        );
        if let Some(artwork) = thumbnails.get(&track.id) {
            frame.render_widget(ArtworkWidget::new(artwork), thumbnail_area);
        } else if track.thumbnail_url.is_some() {
            frame.render_widget(
                Paragraph::new(" ▒▒ ")
                    .alignment(Alignment::Center)
                    .style(Style::default().fg(MUTED)),
                thumbnail_area,
            );
        }
    }
}

fn draw_playlist_list(frame: &mut Frame, app: &mut App, area: Rect) {
    app.areas.playlists_rows = area;
    if app.playlists_loading && app.playlists.is_empty() {
        draw_empty_panel(frame, area, "◐ loading playlists…", WARNING);
        return;
    }
    if let Some(error) = app.playlists_error.as_deref() {
        draw_empty_panel(frame, area, error, ERROR);
        return;
    }
    if app.playlists.is_empty() {
        draw_empty_panel(frame, area, "~ track is not in public playlists", MUTED);
        return;
    }
    let rows = app
        .playlists
        .iter()
        .enumerate()
        .map(|(index, playlist)| {
            Row::new(vec![
                Cell::from(format!("{:02}", index + 1)).style(Style::default().fg(MUTED)),
                Cell::from(Text::from(vec![
                    Line::from(playlist.title.clone()),
                    Line::from(Span::styled(
                        playlist.kind.clone(),
                        Style::default().fg(MUTED),
                    )),
                ])),
            ])
            .height(app.settings.playlist_row_height.max(1))
        })
        .collect::<Vec<_>>();
    let table = Table::new(rows, [Constraint::Length(4), Constraint::Min(8)])
        .column_spacing(1)
        .row_highlight_style(
            Style::default()
                .fg(Color::Reset)
                .add_modifier(Modifier::REVERSED),
        );
    frame.render_stateful_widget(table, area, &mut app.playlists_state);
}

fn draw_artist_view(frame: &mut Frame, app: &mut App, area: Rect) {
    if app.artist_loading && app.artist_profile.is_none() {
        draw_empty_panel(frame, area, "◐ loading artist profile…", WARNING);
        return;
    }
    if let Some(error) = app.artist_error.as_deref() {
        draw_empty_panel(frame, area, error, ERROR);
        return;
    }
    let Some(profile) = app.artist_profile.as_ref() else {
        draw_empty_panel(frame, area, "~ select a track and press U", MUTED);
        return;
    };
    let name = profile
        .display_name
        .as_deref()
        .unwrap_or(profile.username.as_str());
    let followers = compact_number(profile.followers);
    let tracks = compact_number(profile.track_count);
    let summary = format!(" {name}  ·  {followers} followers  ·  {tracks} tracks  ·  O browser");
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(3),
        Constraint::Length(6),
    ])
    .split(area);
    frame.render_widget(
        Paragraph::new(summary)
            .style(Style::default().fg(SECONDARY))
            .block(
                Block::default()
                    .borders(Borders::BOTTOM)
                    .border_style(Style::default().fg(MUTED)),
            ),
        rows[0],
    );
    draw_track_list(frame, app, rows[1], TrackListKind::Artist);
    draw_artist_playlists(frame, app, rows[2]);
}

fn draw_artist_playlists(frame: &mut Frame, app: &mut App, area: Rect) {
    app.areas.artist_playlists_rows = area;
    let focused = app.focus == Focus::ArtistPlaylists;
    let block = Block::default()
        .title(" playlists ")
        .borders(Borders::TOP)
        .border_style(Style::default().fg(if focused { ACCENT } else { MUTED }));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    if app.artist_playlists_loading && app.artist_playlists.is_empty() {
        draw_empty_panel(frame, inner, "◐ loading playlists…", WARNING);
        return;
    }
    if app.artist_playlists.is_empty() {
        draw_empty_panel(
            frame,
            inner,
            "~ no public playlists  ·  Tab — tracks",
            MUTED,
        );
        return;
    }
    let row_height = app.settings.playlist_row_height.max(1);
    let rows = app
        .artist_playlists
        .iter()
        .enumerate()
        .map(|(index, playlist)| {
            Row::new(vec![
                Cell::from(format!("{:02}", index + 1)).style(Style::default().fg(MUTED)),
                Cell::from(Text::from(vec![
                    Line::from(playlist.title.clone()),
                    Line::from(Span::styled(
                        playlist.kind.clone(),
                        Style::default().fg(MUTED),
                    )),
                ])),
            ])
            .height(row_height)
        })
        .collect::<Vec<_>>();
    let table = Table::new(rows, [Constraint::Length(4), Constraint::Min(8)])
        .column_spacing(1)
        .row_highlight_style(
            Style::default()
                .fg(Color::Reset)
                .add_modifier(Modifier::REVERSED),
        );
    frame.render_stateful_widget(table, inner, &mut app.artist_playlists_state);
}

fn draw_lyrics(frame: &mut Frame, app: &mut App, area: Rect) {
    app.areas.lyrics_rows = area;
    let focused = app.focus == Focus::Lyrics;
    let block = Block::default()
        .title(" 7 lyrics.lrc ")
        .borders(
            Borders::TOP
                | if app.settings.artwork_dock == HorizontalDock::Left {
                    Borders::LEFT
                } else {
                    Borders::RIGHT
                },
        )
        .border_style(Style::default().fg(if focused { ACCENT } else { MUTED }));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    if app.lyrics_loading {
        draw_empty_panel(frame, inner, "◐ searching lyrics…", WARNING);
        return;
    }
    if let Some(error) = app.lyrics_error.as_deref() {
        draw_empty_panel(frame, inner, error, ERROR);
        return;
    }
    let Some(lyrics) = app.lyrics.as_ref() else {
        draw_empty_panel(frame, inner, "~ lyrics not found", MUTED);
        return;
    };
    let rows = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).split(inner);
    let mode = if lyrics.synced {
        if app.lyrics_follow {
            "SYNC · follow"
        } else {
            "SYNC · manual"
        }
    } else {
        "PLAIN"
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                format!("{}  ", lyrics.source),
                Style::default().fg(SECONDARY),
            ),
            Span::styled(mode, Style::default().fg(MUTED)),
            Span::styled("  ·  F follow", Style::default().fg(MUTED)),
        ]))
        .block(
            Block::default()
                .borders(Borders::BOTTOM)
                .border_style(Style::default().fg(MUTED)),
        ),
        rows[0],
    );

    let active = lyrics.active_line(app.position);
    let viewport = usize::from(rows[1].height.max(1));
    let offset = if app.lyrics_follow {
        active.unwrap_or(0).saturating_sub(viewport / 3)
    } else {
        app.lyrics_scroll
    }
    .min(lyrics.lines.len().saturating_sub(1));
    let lines = lyrics
        .lines
        .iter()
        .enumerate()
        .skip(offset)
        .take(viewport)
        .map(|(index, lyric)| {
            let timing = lyric
                .timestamp
                .map(|timestamp| format!("{} ", format_duration(Some(timestamp))))
                .unwrap_or_default();
            let style = if Some(index) == active {
                Style::default().fg(ACCENT).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(if index < active.unwrap_or(0) {
                    MUTED
                } else {
                    Color::Reset
                })
            };
            Line::from(vec![
                Span::styled(timing, Style::default().fg(MUTED)),
                Span::styled(lyric.text.clone(), style),
            ])
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), rows[1]);
}

fn draw_empty_panel(frame: &mut Frame, area: Rect, message: &str, color: Color) {
    frame.render_widget(
        Paragraph::new(message.to_owned())
            .wrap(Wrap { trim: true })
            .style(Style::default().fg(color))
            .block(Block::default().padding(Padding::new(2, 1, 1, 0))),
        area,
    );
}

fn draw_message_line(frame: &mut Frame, app: &App, area: Rect) {
    let color = match app.status_level {
        StatusLevel::Normal => MUTED,
        StatusLevel::Error => ERROR,
        StatusLevel::Success => SECONDARY,
    };
    let columns = Layout::horizontal([Constraint::Min(20), Constraint::Length(30)]).split(area);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("> ", Style::default().fg(color)),
            Span::styled(app.status.as_str(), Style::default().fg(color)),
        ])),
        columns[0],
    );
    frame.render_widget(
        Paragraph::new("1-6 views   F1 help   F2 settings   ^Q quit")
            .alignment(Alignment::Right)
            .style(Style::default().fg(MUTED)),
        columns[1],
    );
}

fn draw_status_line(frame: &mut Frame, app: &App, area: Rect) {
    let style = Style::default()
        .fg(Color::Reset)
        .bg(Color::Reset)
        .add_modifier(Modifier::REVERSED);
    frame.render_widget(Block::new().style(style), area);
    let columns = Layout::horizontal([
        Constraint::Percentage(38),
        Constraint::Min(20),
        Constraint::Length(18),
    ])
    .split(area);
    let mode = if app.focus == Focus::Search {
        "FIND"
    } else if app.current_track().is_none() {
        "STOP"
    } else if app.paused {
        "PAUSE"
    } else {
        "PLAY"
    };
    let title = app
        .current_track()
        .map(|track| track.title.as_str())
        .unwrap_or("untitled");
    frame.render_widget(
        Paragraph::new(format!(" {mode}  {title}")).style(style.add_modifier(Modifier::BOLD)),
        columns[0],
    );
    frame.render_widget(
        Paragraph::new("/ find   1-5 views   F2 layout   j/k move")
            .alignment(Alignment::Center)
            .style(style),
        columns[1],
    );
    let position = format_duration(Some(app.position));
    let index = app.current_index.map(|index| index + 1).unwrap_or(0);
    frame.render_widget(
        Paragraph::new(format!("{position}   {index}/{} ", app.queue.len()))
            .alignment(Alignment::Right)
            .style(style),
        columns[2],
    );
}

struct ArtworkWidget<'a> {
    artwork: &'a Artwork,
}

impl<'a> ArtworkWidget<'a> {
    fn new(artwork: &'a Artwork) -> Self {
        Self { artwork }
    }
}

impl Widget for ArtworkWidget<'_> {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        if area.is_empty() || self.artwork.width == 0 || self.artwork.height == 0 {
            return;
        }
        let available_width = u32::from(area.width);
        let available_height = u32::from(area.height).saturating_mul(2);
        let width_from_height = self
            .artwork
            .width
            .saturating_mul(available_height)
            .checked_div(self.artwork.height)
            .unwrap_or(available_width);
        let target_width = available_width.min(width_from_height).max(1);
        let target_height = self
            .artwork
            .height
            .saturating_mul(target_width)
            .checked_div(self.artwork.width)
            .unwrap_or(available_height)
            .min(available_height)
            .max(1);
        let cell_height = target_height.div_ceil(2).min(u32::from(area.height));
        let offset_x = (available_width.saturating_sub(target_width) / 2) as u16;
        let offset_y = (u32::from(area.height).saturating_sub(cell_height) / 2) as u16;

        for cell_y in 0..cell_height {
            for cell_x in 0..target_width {
                let source_x = cell_x.saturating_mul(self.artwork.width) / target_width;
                let top_y = (cell_y * 2).saturating_mul(self.artwork.height) / target_height;
                let bottom_y = ((cell_y * 2 + 1).min(target_height - 1))
                    .saturating_mul(self.artwork.height)
                    / target_height;
                let top = ansi_color(self.artwork.pixel(source_x, top_y));
                let bottom = ansi_color(self.artwork.pixel(source_x, bottom_y));
                buffer[(
                    area.x + offset_x + cell_x as u16,
                    area.y + offset_y + cell_y as u16,
                )]
                    .set_symbol("▀")
                    .set_style(Style::default().fg(top).bg(bottom));
            }
        }
    }
}

fn ansi_color(pixel: [u8; 3]) -> Color {
    const PALETTE: [(Color, [u8; 3]); 16] = [
        (Color::Black, [0, 0, 0]),
        (Color::Red, [205, 0, 0]),
        (Color::Green, [0, 205, 0]),
        (Color::Yellow, [205, 205, 0]),
        (Color::Blue, [0, 0, 238]),
        (Color::Magenta, [205, 0, 205]),
        (Color::Cyan, [0, 205, 205]),
        (Color::Gray, [229, 229, 229]),
        (Color::DarkGray, [127, 127, 127]),
        (Color::LightRed, [255, 0, 0]),
        (Color::LightGreen, [0, 255, 0]),
        (Color::LightYellow, [255, 255, 0]),
        (Color::LightBlue, [92, 92, 255]),
        (Color::LightMagenta, [255, 0, 255]),
        (Color::LightCyan, [0, 255, 255]),
        (Color::White, [255, 255, 255]),
    ];
    PALETTE
        .into_iter()
        .min_by_key(|(_, candidate)| {
            pixel
                .into_iter()
                .zip(*candidate)
                .map(|(left, right)| {
                    let difference = i32::from(left) - i32::from(right);
                    difference * difference
                })
                .sum::<i32>()
        })
        .map(|(color, _)| color)
        .unwrap_or(Color::Reset)
}

struct Spectrum<'a> {
    values: &'a [u16],
}

impl<'a> Spectrum<'a> {
    fn new(values: &'a [u16]) -> Self {
        Self { values }
    }
}

impl Widget for Spectrum<'_> {
    fn render(self, area: Rect, buffer: &mut Buffer) {
        const LEVELS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
        if area.is_empty() || self.values.is_empty() {
            return;
        }

        let width = usize::from(area.width);
        let source_len = self.values.len();
        let max_height = u32::from(area.height) * 8;
        for column in 0..width {
            let start = column * source_len / width;
            let mut end = (column + 1) * source_len / width;
            if end <= start {
                end = (start + 1).min(source_len);
            }
            let value = self.values[start..end].iter().copied().max().unwrap_or(0);
            let filled =
                (u32::from(value) * max_height / u32::from(CAVA_MAX_VALUE)).min(max_height);

            for row in 0..area.height {
                let from_bottom = u32::from(area.height - row - 1) * 8;
                let level = filled.saturating_sub(from_bottom).min(8) as usize;
                buffer[(area.x + column as u16, area.y + row)]
                    .set_symbol(LEVELS[level])
                    .set_style(Style::default().fg(Color::Reset));
            }
        }
    }
}

fn progress_line(width: u16, ratio: f64) -> Line<'static> {
    let active = (f64::from(width.saturating_sub(1)) * ratio).round() as u16;
    let spans = (0..width)
        .map(|index| {
            if index == active {
                Span::styled("◆", Style::default().fg(ACCENT))
            } else if index < active {
                Span::styled("━", Style::default().fg(ACCENT))
            } else {
                Span::styled("─", Style::default().fg(MUTED))
            }
        })
        .collect::<Vec<_>>();
    Line::from(spans)
}

fn slider_line(width: u16, ratio: f64) -> Line<'static> {
    let marker = (f64::from(width.saturating_sub(1)) * ratio.clamp(0.0, 1.0)).round() as u16;
    let spans = (0..width)
        .map(|index| {
            if index == marker {
                Span::styled("■", Style::default().fg(ACCENT))
            } else if index < marker {
                Span::styled("─", Style::default().fg(ACCENT))
            } else {
                Span::styled("─", Style::default().fg(MUTED))
            }
        })
        .collect::<Vec<_>>();
    Line::from(spans)
}

fn draw_local_prompt(frame: &mut Frame, app: &mut App, area: Rect) {
    let popup = centered_rect(72, 8, area);
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(" add local music ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().fg(Color::Reset).bg(Color::Reset))
        .padding(Padding::new(2, 2, 1, 0));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).split(inner);
    frame.render_widget(
        Paragraph::new("Файл или папка с музыкой · Enter — добавить · Esc — отмена")
            .style(Style::default().fg(MUTED)),
        rows[0],
    );
    let path = app.local_prompt.as_deref().unwrap_or_default();
    let cursor = app.local_prompt_cursor.min(path.len());
    frame.render_widget(
        Paragraph::new(path).style(Style::default().fg(Color::Reset)),
        rows[1],
    );
    let cursor_x = rows[1]
        .x
        .saturating_add(cursor.min(rows[1].width.saturating_sub(1) as usize) as u16);
    frame.set_cursor_position((cursor_x, rows[1].y));
}

fn draw_help(frame: &mut Frame, area: Rect) {
    let popup = centered_rect(66, 28, area);
    frame.render_widget(Clear, popup);
    let help = Paragraph::new(vec![
        Line::from(Span::styled(
            "keybindings.json",
            Style::default().fg(ACCENT).add_modifier(Modifier::BOLD),
        )),
        Line::raw(""),
        help_line("/", "focus search prompt"),
        help_line("↑ / ↓ (search)", "previous / next saved query"),
        help_line("Tab", "search / artist tracks / playlists"),
        help_line(
            "1..6 / [ ]",
            "queue, search, related, playlists, account, artist",
        ),
        help_line("7", "focus lyrics next to the cover"),
        help_line("U", "open artist profile of selected track"),
        help_line("O", "open artist page in browser"),
        help_line("Enter", "search or play selected track"),
        help_line("A", "append track or playlist to queue"),
        help_line("L", "like / unlike selected track"),
        help_line("M", "add local audio file or folder"),
        help_line("F", "resume automatic lyrics following"),
        help_line("Space", "pause / resume"),
        help_line("N / P", "next / previous track"),
        help_line("R", "toggle track repeat"),
        help_line("Ctrl+← / Ctrl+→", "seek by 10 seconds"),
        help_line("Ctrl+↓ / Ctrl+↑", "change volume"),
        help_line("Delete", "remove queue entry"),
        help_line("C", "clear queue"),
        help_line("F2", "open layout settings"),
        help_line("F1 / Esc", "close this buffer"),
        help_line("Q / Ctrl+C", "quit"),
    ])
    .wrap(Wrap { trim: false })
    .block(
        Block::default()
            .title(" help ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(ACCENT))
            .style(Style::default().fg(Color::Reset).bg(Color::Reset))
            .padding(Padding::new(3, 3, 1, 1)),
    );
    frame.render_widget(help, popup);
}

fn help_line<'a>(key: &'a str, description: &'a str) -> Line<'a> {
    Line::from(vec![
        Span::styled(
            format!("{key:<20}"),
            Style::default().fg(WARNING).add_modifier(Modifier::BOLD),
        ),
        Span::raw(description),
    ])
}

fn draw_settings(frame: &mut Frame, app: &App, area: Rect) {
    let popup = centered_rect(76, area.height.saturating_sub(4).min(32), area);
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(" Tplayer · layout settings ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(ACCENT))
        .style(Style::default().fg(Color::Reset).bg(Color::Reset))
        .padding(Padding::new(2, 2, 1, 1));
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let rows = Layout::vertical([
        Constraint::Length(2),
        Constraint::Min(4),
        Constraint::Length(2),
    ])
    .split(inner);
    frame.render_widget(
        Paragraph::new("Every change is applied live and saved automatically.")
            .style(Style::default().fg(MUTED))
            .block(
                Block::default()
                    .borders(Borders::BOTTOM)
                    .border_style(Style::default().fg(MUTED)),
            ),
        rows[0],
    );

    let viewport = usize::from(rows[1].height.max(1));
    let offset = app
        .settings_selection
        .saturating_sub(viewport.saturating_sub(1))
        .min(SETTING_COUNT.saturating_sub(viewport));
    let lines = (offset..SETTING_COUNT)
        .take(viewport)
        .map(|index| {
            let selected = index == app.settings_selection;
            let style = if selected {
                Style::default()
                    .fg(Color::Reset)
                    .add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::default().fg(Color::Reset)
            };
            Line::from(vec![
                Span::styled(
                    format!(
                        "{} {:<34}",
                        if selected { ">" } else { " " },
                        UiSettings::label(index)
                    ),
                    style,
                ),
                Span::styled(format!("{:>14}", app.settings.value(index)), style),
            ])
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines), rows[1]);
    frame.render_widget(
        Paragraph::new("↑↓ select  ·  ←→ change  ·  R reset  ·  F2/Esc close")
            .alignment(Alignment::Center)
            .style(Style::default().fg(WARNING))
            .block(
                Block::default()
                    .borders(Borders::TOP)
                    .border_style(Style::default().fg(MUTED)),
            ),
        rows[2],
    );
}

fn draw_too_small(frame: &mut Frame, area: Rect) {
    frame.render_widget(
        Paragraph::new("terminal too small\n\nminimum size: 88 x 24")
            .alignment(Alignment::Center)
            .style(Style::default().fg(WARNING))
            .block(
                Block::default()
                    .title(" music/playlist.m3u ")
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(MUTED)),
            ),
        centered_rect(48, 7, area),
    );
}

fn take_vertical(area: &mut Rect, requested: u16, dock: VerticalDock) -> Rect {
    let height = requested.min(area.height);
    if height == 0 {
        return Rect::new(area.x, area.y, area.width, 0);
    }
    match dock {
        VerticalDock::Top => {
            let taken = Rect::new(area.x, area.y, area.width, height);
            area.y = area.y.saturating_add(height);
            area.height = area.height.saturating_sub(height);
            taken
        }
        VerticalDock::Bottom => {
            area.height = area.height.saturating_sub(height);
            Rect::new(
                area.x,
                area.y.saturating_add(area.height),
                area.width,
                height,
            )
        }
    }
}

fn split_horizontal(area: Rect, requested: u16, dock: HorizontalDock) -> (Rect, Rect) {
    let width = requested.min(area.width);
    match dock {
        HorizontalDock::Left => (
            Rect::new(
                area.x.saturating_add(width),
                area.y,
                area.width.saturating_sub(width),
                area.height,
            ),
            Rect::new(area.x, area.y, width, area.height),
        ),
        HorizontalDock::Right => (
            Rect::new(
                area.x,
                area.y,
                area.width.saturating_sub(width),
                area.height,
            ),
            Rect::new(
                area.x.saturating_add(area.width.saturating_sub(width)),
                area.y,
                width,
                area.height,
            ),
        ),
    }
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use ratatui::{backend::TestBackend, Terminal};

    use super::*;

    #[test]
    fn interface_renders_at_normal_and_minimum_sizes() {
        for (width, height) in [(120, 40), (88, 24), (50, 12)] {
            let backend = TestBackend::new(width, height);
            let mut terminal = Terminal::new(backend).expect("test terminal");
            let mut app = App::new(true);
            app.help_visible = width >= 88 && height >= 24;
            terminal
                .draw(|frame| draw(frame, &mut app))
                .expect("interface should render");
        }
    }

    #[test]
    fn customized_and_hidden_layout_elements_render() {
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        let mut app = App::new(true);
        app.settings.sidebar_dock = HorizontalDock::Left;
        app.settings.sidebar_width_percent = 45;
        app.settings.artwork_dock = HorizontalDock::Right;
        app.settings.file_bar_dock = VerticalDock::Bottom;
        app.settings.message_height = 0;
        app.settings.status_dock = VerticalDock::Top;
        app.settings.side_header_dock = VerticalDock::Bottom;
        app.settings.search_dock = VerticalDock::Bottom;
        app.settings.audio_dock = VerticalDock::Top;
        app.settings.gutter_dock = HorizontalDock::Right;
        app.settings.spectrum_height = 0;
        app.settings.track_row_height = 5;
        app.settings_visible = true;

        terminal
            .draw(|frame| draw(frame, &mut app))
            .expect("customized interface should render");
    }

    #[test]
    fn interface_chrome_uses_no_hardcoded_truecolor_values() {
        let source = include_str!("ui.rs");
        assert!(!source.contains(&["Color::", "Rgb"].concat()));
    }

    #[test]
    fn player_buffer_contains_editor_chrome_and_track_data() {
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        let mut app = App::new(true);
        app.queue.push(Track {
            id: "soft-static".to_owned(),
            urn: Some("soundcloud:tracks:soft-static".to_owned()),
            title: "Soft Static".to_owned(),
            artist: "Mori".to_owned(),
            url: "https://soundcloud.com/mori/soft-static".to_owned(),
            duration: Some(247.0),
            plays: Some(12_000),
            likes: Some(500),
            artwork_url: None,
            thumbnail_url: None,
            description: None,
            genre: Some("Ambient".to_owned()),
            uploader_url: None,
            user_liked: false,
        });
        app.current_index = Some(0);
        app.position = 49.0;
        app.idle = false;
        app.artwork = Artwork::from_rgb(2, 2, vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0]);
        app.lyrics = Some(crate::model::Lyrics {
            track_name: "Soft Static".to_owned(),
            artist_name: "Mori".to_owned(),
            source: "LRCLIB".to_owned(),
            synced: true,
            lines: vec![crate::model::LyricLine {
                timestamp: Some(10.0),
                text: "Lyrics beside cover".to_owned(),
            }],
        });
        terminal
            .draw(|frame| draw(frame, &mut app))
            .expect("interface should render");

        let rendered = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(rendered.contains("music/playlist.m3u"));
        assert!(rendered.contains("queue.m3u"));
        assert!(rendered.contains("Soft Static"));
        assert!(rendered.contains("Mori"));
        assert!(rendered.contains("RPT OFF"));
        assert!(rendered.contains("Lyrics beside cover"));
        assert!(rendered.contains("chafa"));
        assert!(app.artwork_render_request.is_some());
    }
}
