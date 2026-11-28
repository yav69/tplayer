mod app;
mod artwork;
mod auth;
mod catalogue;
mod events;
mod history;
mod local;
mod model;
mod player;
mod settings;
mod ui;
mod visualizer;

use std::{io, panic, path::PathBuf, time::Duration};

use anyhow::{Context, Result};
use app::{Action, App, Focus, SideView, StatusLevel};
use catalogue::SoundCloudCatalogue;
use crossterm::{
    event::{DisableMouseCapture, EnableMouseCapture, Event, EventStream},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use events::{AppEvent, PlayerEvent};
use futures_util::StreamExt;
use player::MpvController;
use ratatui::{backend::CrosstermBackend, Terminal};
use tokio::{
    sync::mpsc,
    time::{Instant, MissedTickBehavior},
};
use visualizer::CavaVisualizer;

#[tokio::main]
async fn main() -> Result<()> {
    let arguments = std::env::args().collect::<Vec<_>>();
    if auth::is_auth_command(&arguments) {
        return auth::run_command(&arguments).await;
    }
    install_panic_hook();

    let auth_http = reqwest::Client::builder()
        .user_agent(concat!("tplayer/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Не удалось создать HTTP-клиент")?;
    let (session, history, settings) = tokio::join!(
        auth::load_session(&auth_http),
        async { history::load() },
        async { settings::load() },
    );
    let (access_token, auth_error) = match session {
        Ok(session) => (session.map(|session| session.access_token), None),
        Err(error) => (None, Some(format!("Аккаунт SoundCloud: {error}"))),
    };
    let catalogue = SoundCloudCatalogue::with_access_token(access_token);

    let (event_tx, mut event_rx) = mpsc::unbounded_channel();
    let (mut player, player_error) = match MpvController::start(event_tx.clone()).await {
        Ok(player) => (Some(player), None),
        Err(error) => (None, Some(error.to_string())),
    };
    let mut visualizer = None;
    let mut app = App::new(player.is_some());
    app.authenticated = catalogue.is_authenticated();
    if app.authenticated {
        app.account_loading = true;
        load_account(catalogue.clone(), event_tx.clone());
    } else {
        app.account_error = Some("account offline · run: tp login".to_owned());
    }
    let mut startup_errors = player_error.into_iter().collect::<Vec<_>>();
    startup_errors.extend(auth_error);
    match history {
        Ok(search_history) => app.set_search_history(search_history),
        Err(error) => startup_errors.push(format!("История поиска недоступна: {error}")),
    }
    match settings {
        Ok(loaded) => app.settings = loaded,
        Err(error) => startup_errors.push(format!("Настройки интерфейса недоступны: {error}")),
    }
    let local_tracks = match local::tracks_from_arguments(&arguments) {
        Ok(tracks) => tracks,
        Err(error) => {
            startup_errors.push(format!("Локальная музыка: {error}"));
            Vec::new()
        }
    };
    if !startup_errors.is_empty() {
        app.set_status(startup_errors.join(" · "), StatusLevel::Error);
    }

    let mut terminal = init_terminal()?;
    if !local_tracks.is_empty() {
        app.queue = local_tracks;
        app.queue_state.select(Some(0));
        play_queue_index(0, &mut app, &mut player, &catalogue, &event_tx).await;
    }
    let run_result = run_app(
        &mut terminal,
        &mut app,
        &mut player,
        &mut visualizer,
        &catalogue,
        event_tx,
        &mut event_rx,
    )
    .await;
    restore_terminal()?;
    if let Some(player) = player {
        player.shutdown().await;
    }
    if let Some(visualizer) = visualizer {
        visualizer.shutdown().await;
    }
    run_result
}

fn init_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
    enable_raw_mode().context("Не удалось включить raw mode терминала")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout))?;
    terminal.clear()?;
    Ok(terminal)
}

fn restore_terminal() -> Result<()> {
    disable_raw_mode()?;
    execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture)?;
    Ok(())
}

fn install_panic_hook() {
    let original = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let _ = restore_terminal();
        original(info);
    }));
}

async fn run_app(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    player: &mut Option<MpvController>,
    visualizer: &mut Option<CavaVisualizer>,
    catalogue: &SoundCloudCatalogue,
    event_tx: mpsc::UnboundedSender<AppEvent>,
    event_rx: &mut mpsc::UnboundedReceiver<AppEvent>,
) -> Result<()> {
    let mut terminal_events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(120));
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut dirty = true;
    let mut last_query = app.query.clone();
    let mut prefetch_deadline: Option<Instant> = None;
    let mut prefetched_query = String::new();
    loop {
        if dirty {
            terminal.draw(|frame| ui::draw(frame, app))?;
            start_artwork_render(app, &event_tx);
            start_visible_thumbnail_loads(app, catalogue, &event_tx);
            dirty = false;
        }
        tokio::select! {
            maybe_event = terminal_events.next() => {
                match maybe_event {
                    Some(Ok(Event::Key(key))) => {
                        let action = app.handle_key(key);
                        execute_action(action, app, player, catalogue, &event_tx).await;
                        dirty = true;
                    }
                    Some(Ok(Event::Mouse(mouse))) => {
                        let action = app.handle_mouse(mouse);
                        execute_action(action, app, player, catalogue, &event_tx).await;
                        dirty = true;
                    }
                    Some(Ok(Event::Resize(_, _))) => dirty = true,
                    Some(Ok(_)) => {}
                    Some(Err(error)) => return Err(error.into()),
                    None => break,
                }
            }
            Some(event) = event_rx.recv() => {
                handle_app_event(
                    event,
                    app,
                    player,
                    visualizer,
                    catalogue,
                    &event_tx,
                ).await;
                dirty = true;
            }
            _ = tick.tick() => {
                app.tick = app.tick.wrapping_add(1);
                dirty = app.searching
                    || app.artwork_loading
                    || app.artist_loading
                    || app.artist_playlists_loading
                    || app.account_loading
                    || app.playlist_loading
                    || app.recommendations_loading
                    || app.visualizer_available;
            }
        }
        if app.query != last_query {
            last_query.clone_from(&app.query);
            prefetch_deadline =
                if app.focus == Focus::Search && app.query.trim().chars().count() >= 3 {
                    Some(Instant::now() + Duration::from_millis(400))
                } else {
                    None
                };
        }
        if let Some(deadline) = prefetch_deadline {
            if Instant::now() >= deadline {
                prefetch_deadline = None;
                let query = app.query.clone();
                if query != prefetched_query {
                    prefetched_query.clone_from(&query);
                    let catalogue = catalogue.clone();
                    tokio::spawn(async move {
                        let _ = catalogue.search(&query).await;
                    });
                }
            }
        }
        if app.should_quit {
            break;
        }
    }
    Ok(())
}

async fn execute_action(
    action: Action,
    app: &mut App,
    player: &mut Option<MpvController>,
    catalogue: &SoundCloudCatalogue,
    event_tx: &mpsc::UnboundedSender<AppEvent>,
) {
    match action {
        Action::None => {}
        Action::Quit => app.should_quit = true,
        Action::Search { query, generation } => {
            let history_error = history::append(&query).err();
            let catalogue = catalogue.clone();
            let events = event_tx.clone();
            tokio::spawn(async move {
                let result = catalogue
                    .search(&query)
                    .await
                    .map_err(|error| error.to_string());
                let _ = events.send(AppEvent::SearchFinished {
                    generation,
                    query,
                    result,
                });
            });
            if let Some(error) = history_error {
                app.set_status(
                    format!("Поиск запущен, но история не сохранена: {error}"),
                    StatusLevel::Error,
                );
            }
        }
        Action::PlayResult(index) => {
            if let Some(track) = app.results.get(index).cloned() {
                app.queue.push(track);
                let queue_index = app.queue.len() - 1;
                play_queue_index(queue_index, app, player, catalogue, event_tx).await;
            }
        }
        Action::AddResult(index) => {
            if let Some(track) = app.results.get(index).cloned() {
                let title = track.title.clone();
                app.queue.push(track);
                app.queue_state.select(Some(app.queue.len() - 1));
                app.set_status(
                    format!("Добавлено в очередь: {title}"),
                    StatusLevel::Success,
                );
            }
        }
        Action::PlayRecommendation(index) => {
            if let Some(track) = app.recommendations.get(index).cloned() {
                app.queue.push(track);
                let queue_index = app.queue.len() - 1;
                play_queue_index(queue_index, app, player, catalogue, event_tx).await;
            }
        }
        Action::AddRecommendation(index) => {
            if let Some(track) = app.recommendations.get(index).cloned() {
                let title = track.title.clone();
                app.queue.push(track);
                app.queue_state.select(Some(app.queue.len() - 1));
                app.set_status(
                    format!("Добавлено из рекомендаций: {title}"),
                    StatusLevel::Success,
                );
            }
        }
        Action::PlayPlaylist(index) => {
            load_playlist(index, true, app, catalogue, event_tx);
        }
        Action::AddPlaylist(index) => {
            load_playlist(index, false, app, catalogue, event_tx);
        }
        Action::PlayAccount(index) => {
            if let Some(track) = app.account_tracks.get(index).cloned() {
                app.queue.push(track);
                let queue_index = app.queue.len() - 1;
                play_queue_index(queue_index, app, player, catalogue, event_tx).await;
            }
        }
        Action::AddAccount(index) => {
            if let Some(track) = app.account_tracks.get(index).cloned() {
                let title = track.title.clone();
                app.queue.push(track);
                app.queue_state.select(Some(app.queue.len() - 1));
                app.set_status(
                    format!("Добавлено из аккаунта: {title}"),
                    StatusLevel::Success,
                );
            }
        }
        Action::OpenArtist(track) => {
            app.artist_url = track.artist_url();
            let generation = app.begin_artist_request();
            let label = if track.artist == "Неизвестный автор" {
                track.url.clone()
            } else {
                track.artist.clone()
            };
            app.set_status(
                format!("Загружаем профиль исполнителя: {label}…"),
                StatusLevel::Normal,
            );
            let catalogue = catalogue.clone();
            let events = event_tx.clone();
            tokio::spawn(async move {
                let result = catalogue
                    .artist(&track)
                    .await
                    .map_err(|error| error.to_string());
                let _ = events.send(AppEvent::ArtistFinished { generation, result });
            });
        }
        Action::OpenArtistInBrowser => {
            let Some(url) = app
                .artist_profile
                .as_ref()
                .map(|profile| profile.permalink_url.clone())
            else {
                app.set_status("Профиль исполнителя ещё не загружен", StatusLevel::Normal);
                return;
            };
            auth::open_browser(&url).await;
            app.set_status(format!("Открыта страница: {url}"), StatusLevel::Success);
        }
        Action::PlayArtist(index) => {
            if let Some(track) = app.artist_tracks.get(index).cloned() {
                app.queue.push(track);
                let queue_index = app.queue.len() - 1;
                play_queue_index(queue_index, app, player, catalogue, event_tx).await;
            }
        }
        Action::AddArtist(index) => {
            if let Some(track) = app.artist_tracks.get(index).cloned() {
                let title = track.title.clone();
                app.queue.push(track);
                app.queue_state.select(Some(app.queue.len() - 1));
                app.set_status(
                    format!("Добавлено от исполнителя: {title}"),
                    StatusLevel::Success,
                );
            }
        }
        Action::PlayArtistPlaylist(index) => {
            load_artist_playlist(index, true, app, catalogue, event_tx);
        }
        Action::AddArtistPlaylist(index) => {
            load_artist_playlist(index, false, app, catalogue, event_tx);
        }
        Action::SetLike { urn, liked } => {
            let catalogue = catalogue.clone();
            let events = event_tx.clone();
            app.set_status(
                if liked {
                    "Добавляем лайк…"
                } else {
                    "Убираем лайк…"
                },
                StatusLevel::Normal,
            );
            tokio::spawn(async move {
                let result = catalogue
                    .set_like(&urn, liked)
                    .await
                    .map_err(|error| error.to_string());
                let _ = events.send(AppEvent::LikeFinished { urn, liked, result });
            });
        }
        Action::PlayQueue(index) => play_queue_index(index, app, player, catalogue, event_tx).await,
        Action::TogglePause => {
            if app.current_index.is_none() {
                app.set_status("Сначала выберите трек", StatusLevel::Normal);
            } else if let Some(player) = player {
                if let Err(error) = player.toggle_pause().await {
                    player_error(app, error);
                }
            }
        }
        Action::Next => play_next(app, player, catalogue, event_tx).await,
        Action::Previous => {
            if app.position > 5.0 {
                if let Some(player) = player {
                    if let Err(error) = player.seek_to(0.0).await {
                        player_error(app, error);
                    }
                }
            } else if let Some(index) = app.current_index {
                if index > 0 {
                    play_queue_index(index - 1, app, player, catalogue, event_tx).await;
                } else if let Some(player) = player {
                    let _ = player.seek_to(0.0).await;
                }
            }
        }
        Action::Seek(seconds) => {
            if app.current_index.is_some() {
                if let Some(player) = player {
                    if let Err(error) = player.seek(seconds).await {
                        player_error(app, error);
                    }
                }
            }
        }
        Action::Volume(delta) => {
            let target = (app.volume + delta).clamp(0.0, 100.0);
            if let Some(player) = player {
                if let Err(error) = player.set_volume(target).await {
                    player_error(app, error);
                } else {
                    app.volume = target;
                }
            }
        }
        Action::SetVolume(target) => {
            if let Some(player) = player {
                if let Err(error) = player.set_volume(target).await {
                    player_error(app, error);
                } else {
                    app.volume = target;
                }
            }
        }
        Action::ToggleRepeat => {
            app.repeat = !app.repeat;
            let state = if app.repeat {
                "включён"
            } else {
                "выключен"
            };
            app.set_status(format!("Повтор трека {state}"), StatusLevel::Normal);
        }
        Action::RemoveQueue(index) => {
            remove_queue_item(index, app, player, catalogue, event_tx).await
        }
        Action::ClearQueue => {
            app.queue.clear();
            app.queue_state.select(None);
            app.reset_player();
            if let Some(player) = player {
                let _ = player.stop().await;
            }
            app.set_status("Очередь очищена", StatusLevel::Normal);
        }
        Action::OpenLocalPrompt => {
            app.local_prompt = Some(String::new());
            app.local_prompt_cursor = 0;
        }
        Action::AddLocal { path } => {
            let path = PathBuf::from(path.trim());
            if path.as_os_str().is_empty() {
                app.set_status("Введите путь к файлу или папке", StatusLevel::Error);
                return;
            }
            match local::tracks_from_path(&path) {
                Ok(tracks) if tracks.is_empty() => {
                    app.set_status(
                        "В указанном пути нет поддерживаемых аудиофайлов",
                        StatusLevel::Normal,
                    );
                }
                Ok(tracks) => {
                    let count = tracks.len();
                    let first = app.queue.len();
                    app.queue.extend(tracks);
                    app.queue_state.select(Some(first));
                    app.set_status(
                        format!("Добавлено локальных треков: {count}"),
                        StatusLevel::Success,
                    );
                }
                Err(error) => app.set_status(error.to_string(), StatusLevel::Error),
            }
        }
        Action::SaveSettings => match settings::save(&app.settings) {
            Ok(()) => app.set_status("Настройки интерфейса сохранены", StatusLevel::Success),
            Err(error) => app.set_status(
                format!("Не удалось сохранить настройки: {error}"),
                StatusLevel::Error,
            ),
        },
    }
}

async fn play_queue_index(
    index: usize,
    app: &mut App,
    player: &mut Option<MpvController>,
    catalogue: &SoundCloudCatalogue,
    event_tx: &mpsc::UnboundedSender<AppEvent>,
) {
    let Some(track) = app.queue.get(index).cloned() else {
        return;
    };
    let Some(player) = player else {
        app.set_status("Проигрыватель mpv недоступен", StatusLevel::Error);
        return;
    };
    app.current_index = Some(index);
    app.queue_state.select(Some(index));
    app.position = 0.0;
    app.duration = track.duration;
    app.loading = true;
    app.idle = false;
    app.paused = false;
    app.playback_status = "ПОДКЛЮЧЕНИЕ…".to_owned();
    if let Err(error) = player.load(&track.url).await {
        app.loading = false;
        app.playback_status = "ОШИБКА".to_owned();
        player_error(app, error);
    } else if track.is_local() {
        app.begin_local_context();
    } else {
        let generation = app.begin_track_context();
        load_track_context(catalogue.clone(), track, generation, event_tx.clone());
    }
}

async fn play_next(
    app: &mut App,
    player: &mut Option<MpvController>,
    catalogue: &SoundCloudCatalogue,
    event_tx: &mpsc::UnboundedSender<AppEvent>,
) {
    let Some(index) = app.current_index else {
        app.set_status("Очередь пуста", StatusLevel::Normal);
        return;
    };
    if index + 1 < app.queue.len() {
        play_queue_index(index + 1, app, player, catalogue, event_tx).await;
    } else {
        app.playback_status = "ЗАВЕРШЕНО".to_owned();
        app.set_status("Это последний трек в очереди", StatusLevel::Normal);
    }
}

async fn remove_queue_item(
    index: usize,
    app: &mut App,
    player: &mut Option<MpvController>,
    catalogue: &SoundCloudCatalogue,
    event_tx: &mpsc::UnboundedSender<AppEvent>,
) {
    if index >= app.queue.len() {
        return;
    }
    let removing_current = app.current_index == Some(index);
    app.queue.remove(index);
    match app.current_index {
        Some(current) if index < current => app.current_index = Some(current - 1),
        Some(_) if removing_current && !app.queue.is_empty() => {
            let next = index.min(app.queue.len() - 1);
            play_queue_index(next, app, player, catalogue, event_tx).await;
            return;
        }
        Some(_) if removing_current => {
            app.reset_player();
            if let Some(player) = player {
                let _ = player.stop().await;
            }
        }
        _ => {}
    }
    if app.queue.is_empty() {
        app.queue_state.select(None);
    } else {
        app.queue_state.select(Some(index.min(app.queue.len() - 1)));
    }
}

fn load_track_context(
    catalogue: SoundCloudCatalogue,
    track: crate::model::Track,
    generation: u64,
    events: mpsc::UnboundedSender<AppEvent>,
) {
    let artwork_catalogue = catalogue.clone();
    let artwork_track = track.clone();
    let artwork_events = events.clone();
    tokio::spawn(async move {
        let result = artwork_catalogue
            .artwork(&artwork_track)
            .await
            .map_err(|error| error.to_string());
        let _ = artwork_events.send(AppEvent::ArtworkFinished { generation, result });
    });

    let lyrics_catalogue = catalogue.clone();
    let lyrics_track = track.clone();
    let lyrics_events = events.clone();
    tokio::spawn(async move {
        let result = lyrics_catalogue
            .lyrics(&lyrics_track)
            .await
            .map_err(|error| error.to_string());
        let _ = lyrics_events.send(AppEvent::LyricsFinished { generation, result });
    });

    let recommendations_catalogue = catalogue.clone();
    let recommendations_track = track.clone();
    let recommendations_events = events.clone();
    tokio::spawn(async move {
        let result = recommendations_catalogue
            .related(&recommendations_track)
            .await
            .map_err(|error| error.to_string());
        let _ =
            recommendations_events.send(AppEvent::RecommendationsFinished { generation, result });
    });

    tokio::spawn(async move {
        let result = catalogue
            .playlists(&track)
            .await
            .map_err(|error| error.to_string());
        let _ = events.send(AppEvent::PlaylistsFinished { generation, result });
    });
}

fn load_artist_playlist(
    index: usize,
    autoplay: bool,
    app: &mut App,
    catalogue: &SoundCloudCatalogue,
    event_tx: &mpsc::UnboundedSender<AppEvent>,
) {
    let Some(playlist) = app.artist_playlists.get(index).cloned() else {
        return;
    };
    let generation = app.begin_playlist_request();
    let playlist_title = playlist.title.clone();
    let catalogue = catalogue.clone();
    let events = event_tx.clone();
    app.set_status(
        format!("Загружаем плейлист «{playlist_title}»…"),
        StatusLevel::Normal,
    );
    tokio::spawn(async move {
        let result = catalogue
            .playlist_tracks(&playlist)
            .await
            .map_err(|error| error.to_string());
        let _ = events.send(AppEvent::PlaylistTracksFinished {
            generation,
            playlist_title,
            autoplay,
            result,
        });
    });
}

fn load_account(catalogue: SoundCloudCatalogue, events: mpsc::UnboundedSender<AppEvent>) {
    tokio::spawn(async move {
        let result = catalogue.account().await.map_err(|error| error.to_string());
        let _ = events.send(AppEvent::AccountFinished { result });
    });
}

fn start_visible_thumbnail_loads(
    app: &mut App,
    catalogue: &SoundCloudCatalogue,
    events: &mpsc::UnboundedSender<AppEvent>,
) {
    let (tracks, offset, height) = match app.side_view {
        SideView::Queue => (
            &app.queue,
            app.queue_state.offset(),
            app.areas.queue_rows.height,
        ),
        SideView::Results => (
            &app.results,
            app.results_state.offset(),
            app.areas.results_rows.height,
        ),
        SideView::Recommendations => (
            &app.recommendations,
            app.recommendations_state.offset(),
            app.areas.recommendations_rows.height,
        ),
        SideView::Account => (
            &app.account_tracks,
            app.account_state.offset(),
            app.areas.account_rows.height,
        ),
        SideView::Artist => (
            &app.artist_tracks,
            app.artist_tracks_state.offset(),
            app.areas.artist_tracks_rows.height,
        ),
        SideView::Playlists => return,
    };
    let visible = tracks
        .iter()
        .skip(offset)
        .take(
            usize::from(height / app.settings.track_row_height.max(1))
                .saturating_add(2)
                .max(4),
        )
        .cloned()
        .collect::<Vec<_>>();

    for track in visible {
        if !app.begin_thumbnail_request(&track) {
            continue;
        }
        let catalogue = catalogue.clone();
        let events = events.clone();
        tokio::spawn(async move {
            let track_id = track.id.clone();
            let result = catalogue
                .thumbnail(&track)
                .await
                .map_err(|error| error.to_string());
            let _ = events.send(AppEvent::ThumbnailFinished { track_id, result });
        });
    }
}

fn start_artwork_render(app: &mut App, event_tx: &mpsc::UnboundedSender<AppEvent>) {
    let Some((generation, width, height, artwork)) = app.take_artwork_render_request() else {
        return;
    };
    let events = event_tx.clone();
    tokio::spawn(async move {
        let result = crate::artwork::render_with_chafa(&artwork, width, height)
            .await
            .map_err(|error| error.to_string());
        let _ = events.send(AppEvent::ArtworkRendered {
            generation,
            width,
            height,
            result,
        });
    });
}

fn load_playlist(
    index: usize,
    autoplay: bool,
    app: &mut App,
    catalogue: &SoundCloudCatalogue,
    event_tx: &mpsc::UnboundedSender<AppEvent>,
) {
    let Some(playlist) = app.playlists.get(index).cloned() else {
        return;
    };
    let generation = app.begin_playlist_request();
    let playlist_title = playlist.title.clone();
    let catalogue = catalogue.clone();
    let events = event_tx.clone();
    app.set_status(
        format!("Загружаем плейлист «{playlist_title}»…"),
        StatusLevel::Normal,
    );
    tokio::spawn(async move {
        let result = catalogue
            .playlist_tracks(&playlist)
            .await
            .map_err(|error| error.to_string());
        let _ = events.send(AppEvent::PlaylistTracksFinished {
            generation,
            playlist_title,
            autoplay,
            result,
        });
    });
}

async fn handle_app_event(
    event: AppEvent,
    app: &mut App,
    player: &mut Option<MpvController>,
    visualizer: &mut Option<CavaVisualizer>,
    catalogue: &SoundCloudCatalogue,
    event_tx: &mpsc::UnboundedSender<AppEvent>,
) {
    match event {
        AppEvent::SearchFinished {
            generation,
            query,
            result,
        } => {
            if generation != app.search_generation {
                return;
            }
            app.searching = false;
            match result {
                Ok(tracks) => {
                    app.results = tracks;
                    app.results_state
                        .select((!app.results.is_empty()).then_some(0));
                    app.select_side_view(SideView::Results);
                    if app.results.is_empty() {
                        app.set_status(
                            format!("По запросу «{query}» ничего не найдено"),
                            StatusLevel::Normal,
                        );
                    } else {
                        app.set_status(
                            "Enter — слушать  ·  A — добавить  ·  ↑↓ — выбрать",
                            StatusLevel::Success,
                        );
                    }
                }
                Err(error) => app.set_status(error, StatusLevel::Error),
            }
        }
        AppEvent::AccountFinished { result } => {
            app.account_loading = false;
            match result {
                Ok((profile, tracks)) => {
                    let username = profile.username.clone();
                    app.account_profile = Some(profile);
                    app.account_tracks = tracks;
                    app.account_state
                        .select((!app.account_tracks.is_empty()).then_some(0));
                    app.account_error = None;
                    app.set_status(
                        format!("SoundCloud account: {username}"),
                        StatusLevel::Success,
                    );
                }
                Err(error) => app.account_error = Some(error),
            }
        }
        AppEvent::ArtistFinished { generation, result } => {
            if generation != app.artist_generation {
                return;
            }
            app.artist_loading = false;
            match result {
                Ok(data) => {
                    let name = data
                        .profile
                        .display_name
                        .clone()
                        .unwrap_or_else(|| data.profile.username.clone());
                    let counts = format!("{} tracks · {}", data.tracks.len(), data.source);
                    let needs_playlists =
                        data.playlists.is_empty() && data.source.starts_with("yt-dlp");
                    app.artist_profile = Some(data.profile);
                    app.artist_tracks = data.tracks;
                    app.artist_tracks_state
                        .select((!app.artist_tracks.is_empty()).then_some(0));
                    app.artist_playlists = data.playlists;
                    app.artist_playlists_state
                        .select((!app.artist_playlists.is_empty()).then_some(0));
                    app.artist_error = None;
                    app.set_status(format!("Профиль «{name}»: {counts}"), StatusLevel::Success);
                    if needs_playlists {
                        if let Some(artist_url) = app.artist_url.clone() {
                            app.artist_playlists_loading = true;
                            let catalogue = catalogue.clone();
                            let events = event_tx.clone();
                            tokio::spawn(async move {
                                let result = catalogue
                                    .artist_playlists(&artist_url)
                                    .await
                                    .map_err(|error| error.to_string());
                                let _ = events
                                    .send(AppEvent::ArtistPlaylistsFinished { generation, result });
                            });
                        }
                    }
                }
                Err(error) => {
                    app.artist_error = Some(error.clone());
                    app.set_status(error, StatusLevel::Error);
                }
            }
        }
        AppEvent::ArtistPlaylistsFinished { generation, result } => {
            if generation != app.artist_generation {
                return;
            }
            app.artist_playlists_loading = false;
            match result {
                Ok(playlists) => {
                    app.artist_playlists = playlists;
                    app.artist_playlists_state
                        .select((!app.artist_playlists.is_empty()).then_some(0));
                }
                Err(error) => app.artist_error = Some(error),
            }
        }
        AppEvent::ThumbnailFinished { track_id, result } => {
            app.finish_thumbnail_request(track_id, result);
        }
        AppEvent::LikeFinished { urn, liked, result } => match result {
            Ok(()) => {
                app.set_track_liked(&urn, liked);
                app.set_status(
                    if liked {
                        "Лайк добавлен"
                    } else {
                        "Лайк убран"
                    },
                    StatusLevel::Success,
                );
            }
            Err(error) => app.set_status(error, StatusLevel::Error),
        },
        AppEvent::ArtworkFinished { generation, result } => {
            if generation != app.context_generation {
                return;
            }
            app.artwork_loading = false;
            match result {
                Ok(artwork) => {
                    app.artwork = artwork;
                    app.rendered_artwork = None;
                    app.artwork_render_request = None;
                    app.artwork_rendering = None;
                    app.artwork_render_failed = None;
                }
                Err(error) => app.artwork_error = Some(error),
            }
        }
        AppEvent::ArtworkRendered {
            generation,
            width,
            height,
            result,
        } => {
            if generation != app.context_generation {
                return;
            }
            let request = (generation, width, height);
            if app.artwork_rendering == Some(request) {
                app.artwork_rendering = None;
            }
            match result {
                Ok(artwork) => {
                    app.rendered_artwork = Some(artwork);
                    app.artwork_render_failed = None;
                }
                Err(_) => app.artwork_render_failed = Some(request),
            }
        }
        AppEvent::LyricsFinished { generation, result } => {
            if generation != app.context_generation {
                return;
            }
            app.lyrics_loading = false;
            match result {
                Ok(lyrics) => app.lyrics = lyrics,
                Err(error) => app.lyrics_error = Some(error),
            }
        }
        AppEvent::RecommendationsFinished { generation, result } => {
            if generation != app.context_generation {
                return;
            }
            app.recommendations_loading = false;
            match result {
                Ok(tracks) => {
                    app.recommendations = tracks;
                    app.recommendations_state
                        .select((!app.recommendations.is_empty()).then_some(0));
                }
                Err(error) => app.recommendations_error = Some(error),
            }
        }
        AppEvent::PlaylistsFinished { generation, result } => {
            if generation != app.context_generation {
                return;
            }
            app.playlists_loading = false;
            match result {
                Ok(playlists) => {
                    app.playlists = playlists;
                    app.playlists_state
                        .select((!app.playlists.is_empty()).then_some(0));
                }
                Err(error) => app.playlists_error = Some(error),
            }
        }
        AppEvent::PlaylistTracksFinished {
            generation,
            playlist_title,
            autoplay,
            result,
        } => {
            if generation != app.playlist_generation {
                return;
            }
            app.playlist_loading = false;
            match result {
                Ok(tracks) if tracks.is_empty() => app.set_status(
                    format!("В плейлисте «{playlist_title}» нет доступных треков"),
                    StatusLevel::Normal,
                ),
                Ok(tracks) => {
                    let first = app.queue.len();
                    let count = tracks.len();
                    app.queue.extend(tracks);
                    app.queue_state.select(Some(first));
                    app.set_status(
                        format!("Плейлист «{playlist_title}»: добавлено {count}"),
                        StatusLevel::Success,
                    );
                    if autoplay {
                        play_queue_index(first, app, player, catalogue, event_tx).await;
                    }
                }
                Err(error) => app.set_status(error, StatusLevel::Error),
            }
        }
        AppEvent::Player(event) => match event {
            PlayerEvent::PropertyChanged { name, value } => match name.as_str() {
                "time-pos" => app.position = value.as_f64().unwrap_or(0.0),
                "duration" => app.duration = value.as_f64(),
                "volume" => app.volume = value.as_f64().unwrap_or(app.volume),
                "pause" => {
                    app.paused = value.as_bool().unwrap_or(false);
                    if !app.loading && app.current_index.is_some() {
                        app.playback_status = if app.paused {
                            "ПАУЗА"
                        } else {
                            "ИГРАЕТ"
                        }
                        .to_owned();
                    }
                }
                "idle-active" => app.idle = value.as_bool().unwrap_or(true),
                _ => {}
            },
            PlayerEvent::FileLoaded => {
                app.loading = false;
                app.idle = false;
                app.playback_status = if app.paused {
                    "ПАУЗА"
                } else {
                    "ИГРАЕТ"
                }
                .to_owned();
                stop_visualizer(app, visualizer).await;
            }
            PlayerEvent::PlaybackRestarted => {
                app.loading = false;
                app.idle = false;
                app.playback_status = if app.paused {
                    "ПАУЗА"
                } else {
                    "ИГРАЕТ"
                }
                .to_owned();
                ensure_visualizer(app, player, visualizer, event_tx).await;
            }
            PlayerEvent::EndFile { reason, error: _ } if reason == "eof" => {
                stop_visualizer(app, visualizer).await;
                app.loading = false;
                if app.repeat {
                    if let Some(index) = app.current_index {
                        play_queue_index(index, app, player, catalogue, event_tx).await;
                    }
                } else {
                    play_next(app, player, catalogue, event_tx).await;
                }
            }
            PlayerEvent::EndFile { reason, error } if reason == "error" => {
                stop_visualizer(app, visualizer).await;
                app.loading = false;
                app.set_status(
                    format!(
                        "Ошибка потока: {}",
                        error.unwrap_or_else(|| "трек недоступен".to_owned())
                    ),
                    StatusLevel::Error,
                );
                play_next(app, player, catalogue, event_tx).await;
            }
            PlayerEvent::EndFile { .. } => {
                stop_visualizer(app, visualizer).await;
            }
            PlayerEvent::Disconnected if !app.should_quit => {
                stop_visualizer(app, visualizer).await;
                app.player_available = false;
                app.playback_status = "MPV НЕДОСТУПЕН".to_owned();
                app.set_status("Соединение с mpv закрыто", StatusLevel::Error);
            }
            PlayerEvent::Disconnected => {}
        },
        AppEvent::Spectrum(values) => {
            app.visualizer_available = true;
            app.spectrum = values;
        }
        AppEvent::VisualizerStopped if !app.should_quit => {
            stop_visualizer(app, visualizer).await;
            app.set_status(
                "cava остановлен — проверьте аудиосервер или источник",
                StatusLevel::Error,
            );
        }
        AppEvent::VisualizerStopped => {}
    }
}

async fn stop_visualizer(app: &mut App, visualizer: &mut Option<CavaVisualizer>) {
    if let Some(running) = visualizer.take() {
        running.shutdown().await;
    }
    app.visualizer_available = false;
    app.spectrum.clear();
}

async fn ensure_visualizer(
    app: &mut App,
    player: &Option<MpvController>,
    visualizer: &mut Option<CavaVisualizer>,
    event_tx: &mpsc::UnboundedSender<AppEvent>,
) {
    if visualizer.is_some() {
        return;
    }
    let Some(source) = player
        .as_ref()
        .map(|player| player.visualizer_source().to_owned())
    else {
        return;
    };
    match CavaVisualizer::start(event_tx.clone(), &source).await {
        Ok(started) => {
            *visualizer = Some(started);
            app.visualizer_available = true;
        }
        Err(error) => {
            app.visualizer_available = false;
            app.set_status(
                format!("Не удалось подключить CAVA к потоку плеера: {error}"),
                StatusLevel::Error,
            );
        }
    }
}

fn player_error(app: &mut App, error: anyhow::Error) {
    app.set_status(error.to_string(), StatusLevel::Error);
    app.playback_status = "ОШИБКА".to_owned();
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires network access and yt-dlp"]
    async fn soundcloud_context_is_available() {
        let catalogue = SoundCloudCatalogue::default();
        let tracks = catalogue
            .search("Massive Attack Angel")
            .await
            .expect("SoundCloud search should work");
        let track = tracks.first().expect("search should return a track");
        let (artwork, thumbnail, lyrics, recommendations, playlists) = tokio::join!(
            catalogue.artwork(track),
            catalogue.thumbnail(track),
            catalogue.lyrics(track),
            catalogue.related(track),
            catalogue.playlists(track),
        );

        assert!(artwork.expect("artwork request").is_some());
        assert!(thumbnail.expect("thumbnail request").is_some());
        assert!(lyrics.expect("lyrics request").is_some());
        assert!(!recommendations.expect("recommendations request").is_empty());
        assert!(!playlists.expect("playlists request").is_empty());
    }

    #[tokio::test]
    #[ignore = "requires network access and yt-dlp"]
    async fn artist_profile_loads_public_tracks() {
        let catalogue = SoundCloudCatalogue::default();
        let tracks = catalogue
            .search("Massive Attack Angel")
            .await
            .expect("SoundCloud search should work");
        let track = tracks.first().expect("search should return a track");
        let artist_url = track
            .artist_url()
            .expect("track should have an artist page");
        let data = catalogue
            .artist(track)
            .await
            .expect("public artist profile should load");
        assert_eq!(data.profile.permalink_url, artist_url);
        assert!(!data.tracks.is_empty());
        assert!(data.source.starts_with("yt-dlp"));
    }

    #[tokio::test]
    #[ignore = "requires network access, yt-dlp, mpv and cava"]
    async fn soundcloud_stream_reaches_mpv() {
        let tracks = SoundCloudCatalogue::default()
            .search("Massive Attack")
            .await
            .expect("SoundCloud search should work");
        let track = tracks.first().expect("search should return a track");

        let (events, mut event_rx) = mpsc::unbounded_channel();
        let mut player = MpvController::start(events.clone())
            .await
            .expect("mpv should start");
        let visualizer_source = player.visualizer_source().to_owned();
        player.set_volume(0.0).await.expect("volume command");
        player.load(&track.url).await.expect("load command");

        let playback_started = tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(event) = event_rx.recv().await {
                if matches!(event, AppEvent::Player(PlayerEvent::PlaybackRestarted)) {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        let visualizer = CavaVisualizer::start(events, &visualizer_source)
            .await
            .expect("cava should capture the mpv PipeWire node");
        let spectrum_received = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(event) = event_rx.recv().await {
                if matches!(event, AppEvent::Spectrum(values) if !values.is_empty()) {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);

        player.shutdown().await;
        visualizer.shutdown().await;
        assert!(
            playback_started,
            "mpv did not start the SoundCloud audio stream"
        );
        assert!(spectrum_received, "cava did not produce spectrum frames");
    }
}
