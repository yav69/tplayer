use std::collections::{HashMap, HashSet};

use crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::{layout::Rect, widgets::TableState};

use crate::model::{
    AccountProfile, ArtistProfile, Artwork, Lyrics, RenderedArtwork, SoundCloudPlaylist, Track,
};
use crate::settings::{UiSettings, SETTING_COUNT};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Focus {
    #[default]
    Search,
    Results,
    Queue,
    Recommendations,
    Playlists,
    Account,
    Artist,
    ArtistPlaylists,
    Lyrics,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SideView {
    #[default]
    Queue,
    Results,
    Recommendations,
    Playlists,
    Account,
    Artist,
}

impl SideView {
    pub const ALL: [Self; 6] = [
        Self::Queue,
        Self::Results,
        Self::Recommendations,
        Self::Playlists,
        Self::Account,
        Self::Artist,
    ];

    fn focus(self) -> Focus {
        match self {
            Self::Queue => Focus::Queue,
            Self::Results => Focus::Results,
            Self::Recommendations => Focus::Recommendations,
            Self::Playlists => Focus::Playlists,
            Self::Account => Focus::Account,
            Self::Artist => Focus::Artist,
        }
    }

    fn shifted(self, direction: isize) -> Self {
        let current = Self::ALL.iter().position(|view| *view == self).unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        Self::ALL[(current + direction).rem_euclid(len) as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StatusLevel {
    #[default]
    Normal,
    Error,
    Success,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UiAreas {
    pub search_input: Rect,
    pub search_button: Rect,
    pub side_tabs: [Rect; 6],
    pub results_rows: Rect,
    pub queue_rows: Rect,
    pub recommendations_rows: Rect,
    pub playlists_rows: Rect,
    pub account_rows: Rect,
    pub artist_tracks_rows: Rect,
    pub artist_playlists_rows: Rect,
    pub lyrics_rows: Rect,
    pub controls: [Rect; 4],
    pub volume: Rect,
}

#[derive(Debug)]
pub enum Action {
    None,
    Quit,
    Search { query: String, generation: u64 },
    PlayResult(usize),
    AddResult(usize),
    PlayRecommendation(usize),
    AddRecommendation(usize),
    PlayPlaylist(usize),
    AddPlaylist(usize),
    PlayAccount(usize),
    AddAccount(usize),
    OpenArtist(Box<Track>),
    OpenArtistInBrowser,
    PlayArtist(usize),
    AddArtist(usize),
    PlayArtistPlaylist(usize),
    AddArtistPlaylist(usize),
    SetLike { urn: String, liked: bool },
    PlayQueue(usize),
    TogglePause,
    Next,
    Previous,
    Seek(f64),
    Volume(f64),
    SetVolume(f64),
    ToggleRepeat,
    RemoveQueue(usize),
    ClearQueue,
    OpenLocalPrompt,
    AddLocal { path: String },
    SaveSettings,
}

pub struct App {
    pub query: String,
    pub query_cursor: usize,
    pub local_prompt: Option<String>,
    pub local_prompt_cursor: usize,
    search_history: Vec<String>,
    search_history_cursor: Option<usize>,
    search_history_draft: String,
    pub focus: Focus,
    pub side_view: SideView,
    pub results: Vec<Track>,
    pub results_state: TableState,
    pub queue: Vec<Track>,
    pub queue_state: TableState,
    pub recommendations: Vec<Track>,
    pub recommendations_state: TableState,
    pub recommendations_loading: bool,
    pub recommendations_error: Option<String>,
    pub playlists: Vec<SoundCloudPlaylist>,
    pub playlists_state: TableState,
    pub playlists_loading: bool,
    pub playlists_error: Option<String>,
    pub playlist_loading: bool,
    pub playlist_generation: u64,
    pub account_profile: Option<AccountProfile>,
    pub account_tracks: Vec<Track>,
    pub account_state: TableState,
    pub account_loading: bool,
    pub account_error: Option<String>,
    pub artist_profile: Option<ArtistProfile>,
    pub artist_url: Option<String>,
    pub artist_tracks: Vec<Track>,
    pub artist_tracks_state: TableState,
    pub artist_playlists: Vec<SoundCloudPlaylist>,
    pub artist_playlists_state: TableState,
    pub artist_playlists_loading: bool,
    pub artist_loading: bool,
    pub artist_error: Option<String>,
    pub artist_generation: u64,
    pub authenticated: bool,
    pub thumbnails: HashMap<String, Artwork>,
    thumbnail_loading: HashSet<String>,
    thumbnail_failed: HashSet<String>,
    pub lyrics: Option<Lyrics>,
    pub lyrics_loading: bool,
    pub lyrics_error: Option<String>,
    pub lyrics_scroll: usize,
    pub lyrics_follow: bool,
    pub artwork: Option<Artwork>,
    pub rendered_artwork: Option<RenderedArtwork>,
    pub artwork_render_request: Option<(u64, u16, u16)>,
    pub artwork_rendering: Option<(u64, u16, u16)>,
    pub artwork_render_failed: Option<(u64, u16, u16)>,
    pub artwork_loading: bool,
    pub artwork_error: Option<String>,
    pub context_generation: u64,
    pub current_index: Option<usize>,
    pub searching: bool,
    pub search_generation: u64,
    pub status: String,
    pub status_level: StatusLevel,
    pub help_visible: bool,
    pub settings: UiSettings,
    pub settings_visible: bool,
    pub settings_selection: usize,
    pub should_quit: bool,
    pub player_available: bool,
    pub visualizer_available: bool,
    pub spectrum: Vec<u16>,
    pub position: f64,
    pub duration: Option<f64>,
    pub volume: f64,
    pub paused: bool,
    pub idle: bool,
    pub loading: bool,
    pub repeat: bool,
    pub playback_status: String,
    pub tick: u64,
    pub areas: UiAreas,
}

impl App {
    pub fn new(player_available: bool) -> Self {
        Self {
            query: String::new(),
            query_cursor: 0,
            local_prompt: None,
            local_prompt_cursor: 0,
            search_history: Vec::new(),
            search_history_cursor: None,
            search_history_draft: String::new(),
            focus: Focus::Search,
            side_view: SideView::Queue,
            results: Vec::new(),
            results_state: TableState::default(),
            queue: Vec::new(),
            queue_state: TableState::default(),
            recommendations: Vec::new(),
            recommendations_state: TableState::default(),
            recommendations_loading: false,
            recommendations_error: None,
            playlists: Vec::new(),
            playlists_state: TableState::default(),
            playlists_loading: false,
            playlists_error: None,
            playlist_loading: false,
            playlist_generation: 0,
            account_profile: None,
            account_tracks: Vec::new(),
            account_state: TableState::default(),
            account_loading: false,
            account_error: None,
            artist_profile: None,
            artist_url: None,
            artist_tracks: Vec::new(),
            artist_tracks_state: TableState::default(),
            artist_playlists: Vec::new(),
            artist_playlists_state: TableState::default(),
            artist_playlists_loading: false,
            artist_loading: false,
            artist_error: None,
            artist_generation: 0,
            authenticated: false,
            thumbnails: HashMap::new(),
            thumbnail_loading: HashSet::new(),
            thumbnail_failed: HashSet::new(),
            lyrics: None,
            lyrics_loading: false,
            lyrics_error: None,
            lyrics_scroll: 0,
            lyrics_follow: true,
            artwork: None,
            rendered_artwork: None,
            artwork_render_request: None,
            artwork_rendering: None,
            artwork_render_failed: None,
            artwork_loading: false,
            artwork_error: None,
            context_generation: 0,
            current_index: None,
            searching: false,
            search_generation: 0,
            status: "Введите запрос — результаты появятся здесь".to_owned(),
            status_level: StatusLevel::Normal,
            help_visible: false,
            settings: UiSettings::default(),
            settings_visible: false,
            settings_selection: 0,
            should_quit: false,
            player_available,
            visualizer_available: false,
            spectrum: Vec::new(),
            position: 0.0,
            duration: None,
            volume: 70.0,
            paused: false,
            idle: true,
            loading: false,
            repeat: false,
            playback_status: if player_available {
                "ГОТОВ"
            } else {
                "MPV НЕДОСТУПЕН"
            }
            .to_owned(),
            tick: 0,
            areas: UiAreas::default(),
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        if matches!(key.kind, KeyEventKind::Release) {
            return Action::None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Action::Quit;
        }
        if self.settings_visible {
            return self.handle_settings_key(key);
        }
        if self.help_visible {
            if matches!(key.code, KeyCode::Esc | KeyCode::F(1) | KeyCode::Enter) {
                self.help_visible = false;
            }
            return Action::None;
        }
        if key.code == KeyCode::F(1) {
            self.help_visible = true;
            return Action::None;
        }
        if key.code == KeyCode::F(2) {
            self.help_visible = false;
            self.settings_visible = true;
            return Action::None;
        }
        if self.local_prompt.is_some() {
            return self.handle_local_prompt_key(key);
        }
        if key.code == KeyCode::Char('/') && self.focus != Focus::Search {
            self.focus = Focus::Search;
            return Action::None;
        }

        if self.focus == Focus::Search {
            return self.handle_search_key(key);
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return match key.code {
                KeyCode::Left => Action::Seek(-10.0),
                KeyCode::Right => Action::Seek(10.0),
                KeyCode::Down => Action::Volume(-5.0),
                KeyCode::Up => Action::Volume(5.0),
                _ => Action::None,
            };
        }

        match key.code {
            KeyCode::Char('q' | 'Q') => Action::Quit,
            KeyCode::Char(' ') => Action::TogglePause,
            KeyCode::Char('n' | 'N') => Action::Next,
            KeyCode::Char('p' | 'P') => Action::Previous,
            KeyCode::Char('r' | 'R') => Action::ToggleRepeat,
            KeyCode::Char('m' | 'M') => Action::OpenLocalPrompt,
            KeyCode::Char('l' | 'L') => self.like_action(),
            KeyCode::Char('1') => {
                self.select_side_view(SideView::Queue);
                Action::None
            }
            KeyCode::Char('2') => {
                self.select_side_view(SideView::Results);
                Action::None
            }
            KeyCode::Char('3') => {
                self.select_side_view(SideView::Recommendations);
                Action::None
            }
            KeyCode::Char('4') => {
                self.select_side_view(SideView::Playlists);
                Action::None
            }
            KeyCode::Char('5') => {
                self.select_side_view(SideView::Account);
                Action::None
            }
            KeyCode::Char('6') => {
                self.select_side_view(SideView::Artist);
                Action::None
            }
            KeyCode::Char('7') => {
                self.focus = Focus::Lyrics;
                Action::None
            }
            KeyCode::Char('u' | 'U') => self.artist_action(),
            KeyCode::Char('o' | 'O')
                if matches!(self.focus, Focus::Artist | Focus::ArtistPlaylists) =>
            {
                Action::OpenArtistInBrowser
            }
            KeyCode::Char('[') => {
                self.select_side_view(self.side_view.shifted(-1));
                Action::None
            }
            KeyCode::Char(']') => {
                self.select_side_view(self.side_view.shifted(1));
                Action::None
            }
            KeyCode::Tab => {
                self.focus = match self.focus {
                    Focus::Artist => Focus::ArtistPlaylists,
                    _ => Focus::Search,
                };
                Action::None
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.move_selection(-1);
                Action::None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.move_selection(1);
                Action::None
            }
            KeyCode::PageUp => {
                self.move_selection(-8);
                Action::None
            }
            KeyCode::PageDown => {
                self.move_selection(8);
                Action::None
            }
            KeyCode::Enter if self.focus == Focus::Results => self
                .results_state
                .selected()
                .map(Action::PlayResult)
                .unwrap_or(Action::None),
            KeyCode::Enter if self.focus == Focus::Queue => self
                .queue_state
                .selected()
                .map(Action::PlayQueue)
                .unwrap_or(Action::None),
            KeyCode::Enter if self.focus == Focus::Recommendations => self
                .recommendations_state
                .selected()
                .map(Action::PlayRecommendation)
                .unwrap_or(Action::None),
            KeyCode::Enter if self.focus == Focus::Playlists => self
                .playlists_state
                .selected()
                .map(Action::PlayPlaylist)
                .unwrap_or(Action::None),
            KeyCode::Enter if self.focus == Focus::Account => self
                .account_state
                .selected()
                .map(Action::PlayAccount)
                .unwrap_or(Action::None),
            KeyCode::Enter if self.focus == Focus::Artist => self
                .artist_tracks_state
                .selected()
                .map(Action::PlayArtist)
                .unwrap_or(Action::None),
            KeyCode::Enter if self.focus == Focus::ArtistPlaylists => self
                .artist_playlists_state
                .selected()
                .map(Action::PlayArtistPlaylist)
                .unwrap_or(Action::None),
            KeyCode::Char('a' | 'A') if self.focus == Focus::Results => self
                .results_state
                .selected()
                .map(Action::AddResult)
                .unwrap_or(Action::None),
            KeyCode::Char('a' | 'A') if self.focus == Focus::Recommendations => self
                .recommendations_state
                .selected()
                .map(Action::AddRecommendation)
                .unwrap_or(Action::None),
            KeyCode::Char('a' | 'A') if self.focus == Focus::Playlists => self
                .playlists_state
                .selected()
                .map(Action::AddPlaylist)
                .unwrap_or(Action::None),
            KeyCode::Char('a' | 'A') if self.focus == Focus::Account => self
                .account_state
                .selected()
                .map(Action::AddAccount)
                .unwrap_or(Action::None),
            KeyCode::Char('a' | 'A') if self.focus == Focus::Artist => self
                .artist_tracks_state
                .selected()
                .map(Action::AddArtist)
                .unwrap_or(Action::None),
            KeyCode::Char('a' | 'A') if self.focus == Focus::ArtistPlaylists => self
                .artist_playlists_state
                .selected()
                .map(Action::AddArtistPlaylist)
                .unwrap_or(Action::None),
            KeyCode::Char('f' | 'F') if self.focus == Focus::Lyrics => {
                self.lyrics_follow = true;
                Action::None
            }
            KeyCode::Delete if self.focus == Focus::Queue => self
                .queue_state
                .selected()
                .map(Action::RemoveQueue)
                .unwrap_or(Action::None),
            KeyCode::Char('c' | 'C') if self.focus == Focus::Queue => Action::ClearQueue,
            _ => Action::None,
        }
    }

    fn handle_search_key(&mut self, key: KeyEvent) -> Action {
        match key.code {
            KeyCode::Enter => self.begin_search(),
            KeyCode::Esc => {
                self.focus = self.side_view.focus();
                Action::None
            }
            KeyCode::Up => {
                self.previous_search_query();
                Action::None
            }
            KeyCode::Down => {
                if !self.next_search_query() {
                    self.focus = self.side_view.focus();
                }
                Action::None
            }
            KeyCode::Tab => {
                self.focus = self.side_view.focus();
                Action::None
            }
            KeyCode::Backspace => {
                if self.query_cursor > 0 {
                    self.stop_browsing_search_history();
                    let previous = self.query[..self.query_cursor]
                        .char_indices()
                        .next_back()
                        .map(|(index, _)| index)
                        .unwrap_or(0);
                    self.query.replace_range(previous..self.query_cursor, "");
                    self.query_cursor = previous;
                }
                Action::None
            }
            KeyCode::Delete => {
                if self.query_cursor < self.query.len() {
                    self.stop_browsing_search_history();
                    let next = self.query[self.query_cursor..]
                        .char_indices()
                        .nth(1)
                        .map(|(index, _)| self.query_cursor + index)
                        .unwrap_or(self.query.len());
                    self.query.replace_range(self.query_cursor..next, "");
                }
                Action::None
            }
            KeyCode::Left => {
                if self.query_cursor > 0 {
                    self.query_cursor = self.query[..self.query_cursor]
                        .char_indices()
                        .next_back()
                        .map(|(index, _)| index)
                        .unwrap_or(0);
                }
                Action::None
            }
            KeyCode::Right => {
                if self.query_cursor < self.query.len() {
                    self.query_cursor = self.query[self.query_cursor..]
                        .char_indices()
                        .nth(1)
                        .map(|(index, _)| self.query_cursor + index)
                        .unwrap_or(self.query.len());
                }
                Action::None
            }
            KeyCode::Home => {
                self.query_cursor = 0;
                Action::None
            }
            KeyCode::End => {
                self.query_cursor = self.query.len();
                Action::None
            }
            KeyCode::Char(character)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                self.stop_browsing_search_history();
                self.query.insert(self.query_cursor, character);
                self.query_cursor += character.len_utf8();
                Action::None
            }
            _ => Action::None,
        }
    }

    fn handle_local_prompt_key(&mut self, key: KeyEvent) -> Action {
        let Some(path) = self.local_prompt.as_mut() else {
            return Action::None;
        };
        match key.code {
            KeyCode::Esc => {
                self.local_prompt = None;
                self.local_prompt_cursor = 0;
            }
            KeyCode::Enter => {
                let path = self.local_prompt.take().unwrap_or_default();
                self.local_prompt_cursor = 0;
                return Action::AddLocal { path };
            }
            KeyCode::Backspace => {
                if self.local_prompt_cursor > 0 {
                    let previous = path[..self.local_prompt_cursor]
                        .char_indices()
                        .next_back()
                        .map(|(index, _)| index)
                        .unwrap_or(0);
                    path.replace_range(previous..self.local_prompt_cursor, "");
                    self.local_prompt_cursor = previous;
                }
            }
            KeyCode::Delete => {
                if self.local_prompt_cursor < path.len() {
                    let next = path[self.local_prompt_cursor..]
                        .char_indices()
                        .nth(1)
                        .map(|(index, _)| self.local_prompt_cursor + index)
                        .unwrap_or(path.len());
                    path.replace_range(self.local_prompt_cursor..next, "");
                }
            }
            KeyCode::Left => {
                self.local_prompt_cursor = self.local_prompt_cursor.saturating_sub(1);
            }
            KeyCode::Right => {
                self.local_prompt_cursor = (self.local_prompt_cursor + 1).min(path.len());
            }
            KeyCode::Home => self.local_prompt_cursor = 0,
            KeyCode::End => self.local_prompt_cursor = path.len(),
            KeyCode::Char(character)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                path.insert(self.local_prompt_cursor, character);
                self.local_prompt_cursor += character.len_utf8();
            }
            _ => {}
        }
        Action::None
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Action {
        if self.settings_visible || self.help_visible {
            return Action::None;
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.focus_from_point(mouse.column, mouse.row);
                self.move_selection(-1);
                Action::None
            }
            MouseEventKind::ScrollDown => {
                self.focus_from_point(mouse.column, mouse.row);
                self.move_selection(1);
                Action::None
            }
            MouseEventKind::Down(MouseButton::Left) => {
                let (x, y) = (mouse.column, mouse.row);
                if contains(self.areas.search_input, x, y) {
                    self.focus = Focus::Search;
                    return Action::None;
                }
                if contains(self.areas.search_button, x, y) {
                    return self.begin_search();
                }
                for (index, area) in self.areas.side_tabs.into_iter().enumerate() {
                    if contains(area, x, y) {
                        self.select_side_view(SideView::ALL[index]);
                        return Action::None;
                    }
                }
                if contains(self.areas.results_rows, x, y) {
                    self.focus = Focus::Results;
                    self.side_view = SideView::Results;
                    let offset = self.results_state.offset();
                    let visual_row = usize::from(y - self.areas.results_rows.y)
                        / usize::from(self.settings.track_row_height.max(1));
                    let index = offset + visual_row;
                    if index < self.results.len() {
                        self.results_state.select(Some(index));
                    }
                    return Action::None;
                }
                if contains(self.areas.queue_rows, x, y) {
                    self.focus = Focus::Queue;
                    self.side_view = SideView::Queue;
                    let offset = self.queue_state.offset();
                    let visual_row = usize::from(y - self.areas.queue_rows.y)
                        / usize::from(self.settings.track_row_height.max(1));
                    let index = offset + visual_row;
                    if index < self.queue.len() {
                        self.queue_state.select(Some(index));
                    }
                    return Action::None;
                }
                if contains(self.areas.recommendations_rows, x, y) {
                    self.focus = Focus::Recommendations;
                    self.side_view = SideView::Recommendations;
                    let offset = self.recommendations_state.offset();
                    let visual_row = usize::from(y - self.areas.recommendations_rows.y)
                        / usize::from(self.settings.track_row_height.max(1));
                    let index = offset + visual_row;
                    if index < self.recommendations.len() {
                        self.recommendations_state.select(Some(index));
                    }
                    return Action::None;
                }
                if contains(self.areas.playlists_rows, x, y) {
                    self.focus = Focus::Playlists;
                    self.side_view = SideView::Playlists;
                    let offset = self.playlists_state.offset();
                    let visual_row = usize::from(y - self.areas.playlists_rows.y)
                        / usize::from(self.settings.playlist_row_height.max(1));
                    let index = offset + visual_row;
                    if index < self.playlists.len() {
                        self.playlists_state.select(Some(index));
                    }
                    return Action::None;
                }
                if contains(self.areas.account_rows, x, y) {
                    self.focus = Focus::Account;
                    self.side_view = SideView::Account;
                    let offset = self.account_state.offset();
                    let visual_row = usize::from(y - self.areas.account_rows.y)
                        / usize::from(self.settings.track_row_height.max(1));
                    let index = offset + visual_row;
                    if index < self.account_tracks.len() {
                        self.account_state.select(Some(index));
                    }
                    return Action::None;
                }
                if contains(self.areas.artist_tracks_rows, x, y) {
                    self.focus = Focus::Artist;
                    self.side_view = SideView::Artist;
                    let offset = self.artist_tracks_state.offset();
                    let visual_row = usize::from(y - self.areas.artist_tracks_rows.y)
                        / usize::from(self.settings.track_row_height.max(1));
                    let index = offset + visual_row;
                    if index < self.artist_tracks.len() {
                        self.artist_tracks_state.select(Some(index));
                    }
                    return Action::None;
                }
                if contains(self.areas.artist_playlists_rows, x, y) {
                    self.focus = Focus::ArtistPlaylists;
                    self.side_view = SideView::Artist;
                    let offset = self.artist_playlists_state.offset();
                    let visual_row = usize::from(y - self.areas.artist_playlists_rows.y)
                        / usize::from(self.settings.playlist_row_height.max(1));
                    let index = offset + visual_row;
                    if index < self.artist_playlists.len() {
                        self.artist_playlists_state.select(Some(index));
                    }
                    return Action::None;
                }
                if contains(self.areas.lyrics_rows, x, y) {
                    self.focus = Focus::Lyrics;
                    return Action::None;
                }
                for (index, area) in self.areas.controls.into_iter().enumerate() {
                    if contains(area, x, y) {
                        return match index {
                            0 => Action::Previous,
                            1 => Action::TogglePause,
                            2 => Action::Next,
                            3 => Action::ToggleRepeat,
                            _ => Action::None,
                        };
                    }
                }
                if contains(self.areas.volume, x, y) && self.areas.volume.width > 1 {
                    let offset = x.saturating_sub(self.areas.volume.x);
                    let ratio =
                        f64::from(offset) / f64::from(self.areas.volume.width.saturating_sub(1));
                    return Action::SetVolume((ratio * 100.0).clamp(0.0, 100.0));
                }
                Action::None
            }
            _ => Action::None,
        }
    }

    fn focus_from_point(&mut self, x: u16, y: u16) {
        if contains(self.areas.results_rows, x, y) {
            self.focus = Focus::Results;
            self.side_view = SideView::Results;
        } else if contains(self.areas.queue_rows, x, y) {
            self.focus = Focus::Queue;
            self.side_view = SideView::Queue;
        } else if contains(self.areas.recommendations_rows, x, y) {
            self.focus = Focus::Recommendations;
            self.side_view = SideView::Recommendations;
        } else if contains(self.areas.playlists_rows, x, y) {
            self.focus = Focus::Playlists;
            self.side_view = SideView::Playlists;
        } else if contains(self.areas.account_rows, x, y) {
            self.focus = Focus::Account;
            self.side_view = SideView::Account;
        } else if contains(self.areas.artist_tracks_rows, x, y) {
            self.focus = Focus::Artist;
            self.side_view = SideView::Artist;
        } else if contains(self.areas.artist_playlists_rows, x, y) {
            self.focus = Focus::ArtistPlaylists;
            self.side_view = SideView::Artist;
        } else if contains(self.areas.lyrics_rows, x, y) {
            self.focus = Focus::Lyrics;
        }
    }

    fn handle_settings_key(&mut self, key: KeyEvent) -> Action {
        match key.code {
            KeyCode::Esc | KeyCode::F(2) => {
                self.settings_visible = false;
                Action::SaveSettings
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.settings_selection = self.settings_selection.saturating_sub(1);
                Action::None
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.settings_selection =
                    (self.settings_selection + 1).min(SETTING_COUNT.saturating_sub(1));
                Action::None
            }
            KeyCode::Home => {
                self.settings_selection = 0;
                Action::None
            }
            KeyCode::End => {
                self.settings_selection = SETTING_COUNT.saturating_sub(1);
                Action::None
            }
            KeyCode::Left | KeyCode::Char('h') => {
                self.settings.adjust(self.settings_selection, -1);
                Action::SaveSettings
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter | KeyCode::Char(' ') => {
                self.settings.adjust(self.settings_selection, 1);
                Action::SaveSettings
            }
            KeyCode::Char('r' | 'R') => {
                self.settings.reset();
                Action::SaveSettings
            }
            _ => Action::None,
        }
    }

    fn begin_search(&mut self) -> Action {
        let query = self.query.split_whitespace().collect::<Vec<_>>().join(" ");
        if query.is_empty() {
            self.set_status("Введите название трека или исполнителя", StatusLevel::Error);
            return Action::None;
        }
        self.query.clone_from(&query);
        self.query_cursor = self.query.len();
        self.search_history.push(query.clone());
        self.search_history_cursor = None;
        self.search_history_draft.clear();
        self.search_generation += 1;
        self.searching = true;
        self.set_status(format!("Ищем «{query}» в SoundCloud…"), StatusLevel::Normal);
        Action::Search {
            query,
            generation: self.search_generation,
        }
    }

    pub fn set_search_history(&mut self, history: Vec<String>) {
        self.search_history = history
            .into_iter()
            .filter(|query| !query.is_empty())
            .collect();
        self.search_history_cursor = None;
        self.search_history_draft.clear();
    }

    fn previous_search_query(&mut self) {
        if self.search_history.is_empty() {
            return;
        }

        let index = match self.search_history_cursor {
            Some(index) => index.saturating_sub(1),
            None => {
                self.search_history_draft.clone_from(&self.query);
                self.search_history.len() - 1
            }
        };
        self.search_history_cursor = Some(index);
        self.query.clone_from(&self.search_history[index]);
        self.query_cursor = self.query.len();
    }

    fn next_search_query(&mut self) -> bool {
        let Some(index) = self.search_history_cursor else {
            return false;
        };

        if index + 1 < self.search_history.len() {
            let next = index + 1;
            self.search_history_cursor = Some(next);
            self.query.clone_from(&self.search_history[next]);
        } else {
            self.search_history_cursor = None;
            self.query = std::mem::take(&mut self.search_history_draft);
        }
        self.query_cursor = self.query.len();
        true
    }

    fn stop_browsing_search_history(&mut self) {
        self.search_history_cursor = None;
        self.search_history_draft.clear();
    }

    fn move_selection(&mut self, direction: isize) {
        match self.focus {
            Focus::Results => {
                move_table_selection(&mut self.results_state, self.results.len(), direction)
            }
            Focus::Queue => {
                move_table_selection(&mut self.queue_state, self.queue.len(), direction)
            }
            Focus::Recommendations => move_table_selection(
                &mut self.recommendations_state,
                self.recommendations.len(),
                direction,
            ),
            Focus::Playlists => {
                move_table_selection(&mut self.playlists_state, self.playlists.len(), direction)
            }
            Focus::Account => move_table_selection(
                &mut self.account_state,
                self.account_tracks.len(),
                direction,
            ),
            Focus::Artist => move_table_selection(
                &mut self.artist_tracks_state,
                self.artist_tracks.len(),
                direction,
            ),
            Focus::ArtistPlaylists => move_table_selection(
                &mut self.artist_playlists_state,
                self.artist_playlists.len(),
                direction,
            ),
            Focus::Lyrics => {
                if self.lyrics_follow {
                    self.lyrics_scroll = self
                        .lyrics
                        .as_ref()
                        .and_then(|lyrics| lyrics.active_line(self.position))
                        .unwrap_or(0)
                        .saturating_sub(3);
                    self.lyrics_follow = false;
                }
                let maximum = self
                    .lyrics
                    .as_ref()
                    .map(|lyrics| lyrics.lines.len().saturating_sub(1))
                    .unwrap_or(0);
                if direction < 0 {
                    self.lyrics_scroll =
                        self.lyrics_scroll.saturating_sub(direction.unsigned_abs());
                } else {
                    self.lyrics_scroll = self
                        .lyrics_scroll
                        .saturating_add(direction as usize)
                        .min(maximum);
                }
            }
            Focus::Search => {}
        }
    }

    pub fn select_side_view(&mut self, view: SideView) {
        self.side_view = view;
        self.focus = view.focus();
    }

    pub fn request_artwork_render(&mut self, width: u16, height: u16) {
        if self.artwork.is_none() || width == 0 || height == 0 {
            return;
        }
        let request = (self.context_generation, width, height);
        if self
            .rendered_artwork
            .as_ref()
            .is_some_and(|artwork| artwork.width == width && artwork.height == height)
            || self.artwork_render_request == Some(request)
            || self.artwork_rendering == Some(request)
            || self.artwork_render_failed == Some(request)
        {
            return;
        }
        self.artwork_render_request = Some(request);
    }

    pub fn take_artwork_render_request(&mut self) -> Option<(u64, u16, u16, Artwork)> {
        let (generation, width, height) = self.artwork_render_request.take()?;
        let artwork = self.artwork.clone()?;
        self.artwork_rendering = Some((generation, width, height));
        Some((generation, width, height, artwork))
    }

    pub fn begin_track_context(&mut self) -> u64 {
        self.context_generation = self.context_generation.wrapping_add(1);
        self.artwork = None;
        self.rendered_artwork = None;
        self.artwork_render_request = None;
        self.artwork_rendering = None;
        self.artwork_render_failed = None;
        self.artwork_loading = true;
        self.artwork_error = None;
        self.lyrics = None;
        self.lyrics_loading = true;
        self.lyrics_error = None;
        self.lyrics_scroll = 0;
        self.lyrics_follow = true;
        self.recommendations.clear();
        self.recommendations_state.select(None);
        self.recommendations_loading = true;
        self.recommendations_error = None;
        self.playlists.clear();
        self.playlists_state.select(None);
        self.playlists_loading = true;
        self.playlists_error = None;
        self.context_generation
    }

    pub fn begin_local_context(&mut self) -> u64 {
        self.context_generation = self.context_generation.wrapping_add(1);
        self.artwork = None;
        self.rendered_artwork = None;
        self.artwork_render_request = None;
        self.artwork_rendering = None;
        self.artwork_render_failed = None;
        self.artwork_loading = false;
        self.artwork_error = None;
        self.lyrics = None;
        self.lyrics_loading = false;
        self.lyrics_error = None;
        self.lyrics_scroll = 0;
        self.lyrics_follow = true;
        self.recommendations.clear();
        self.recommendations_state.select(None);
        self.recommendations_loading = false;
        self.recommendations_error = None;
        self.playlists.clear();
        self.playlists_state.select(None);
        self.playlists_loading = false;
        self.playlists_error = None;
        self.context_generation
    }

    pub fn begin_playlist_request(&mut self) -> u64 {
        self.playlist_generation = self.playlist_generation.wrapping_add(1);
        self.playlist_loading = true;
        self.playlist_generation
    }

    pub fn begin_artist_request(&mut self) -> u64 {
        self.artist_generation = self.artist_generation.wrapping_add(1);
        self.artist_loading = true;
        self.artist_error = None;
        self.artist_profile = None;
        self.artist_tracks.clear();
        self.artist_tracks_state.select(None);
        self.artist_playlists.clear();
        self.artist_playlists_state.select(None);
        self.artist_playlists_loading = false;
        self.artist_generation
    }

    pub fn begin_thumbnail_request(&mut self, track: &Track) -> bool {
        if track.thumbnail_url.is_none()
            || self.thumbnails.contains_key(&track.id)
            || self.thumbnail_loading.contains(&track.id)
            || self.thumbnail_failed.contains(&track.id)
        {
            return false;
        }
        self.thumbnail_loading.insert(track.id.clone());
        true
    }

    pub fn finish_thumbnail_request(
        &mut self,
        track_id: String,
        result: Result<Option<Artwork>, String>,
    ) {
        self.thumbnail_loading.remove(&track_id);
        match result {
            Ok(Some(artwork)) => {
                self.thumbnails.insert(track_id, artwork);
            }
            Ok(None) | Err(_) => {
                self.thumbnail_failed.insert(track_id);
            }
        }
    }

    pub fn set_status(&mut self, status: impl Into<String>, level: StatusLevel) {
        self.status = status.into();
        self.status_level = level;
    }

    pub fn set_track_liked(&mut self, urn: &str, liked: bool) {
        for track in self
            .results
            .iter_mut()
            .chain(self.queue.iter_mut())
            .chain(self.recommendations.iter_mut())
            .chain(self.account_tracks.iter_mut())
            .chain(self.artist_tracks.iter_mut())
        {
            if track.urn.as_deref() == Some(urn) {
                track.user_liked = liked;
            }
        }
    }

    fn like_action(&self) -> Action {
        let track = match self.focus {
            Focus::Results => self
                .results_state
                .selected()
                .and_then(|index| self.results.get(index)),
            Focus::Queue => self
                .queue_state
                .selected()
                .and_then(|index| self.queue.get(index)),
            Focus::Recommendations => self
                .recommendations_state
                .selected()
                .and_then(|index| self.recommendations.get(index)),
            Focus::Account => self
                .account_state
                .selected()
                .and_then(|index| self.account_tracks.get(index)),
            Focus::Artist => self
                .artist_tracks_state
                .selected()
                .and_then(|index| self.artist_tracks.get(index)),
            Focus::Lyrics => self.current_track(),
            Focus::Search | Focus::Playlists | Focus::ArtistPlaylists => None,
        };
        let Some(track) = track else {
            return Action::None;
        };
        let Some(urn) = track.urn.clone() else {
            return Action::None;
        };
        Action::SetLike {
            urn,
            liked: !track.user_liked,
        }
    }

    fn artist_action(&self) -> Action {
        let track = match self.focus {
            Focus::Results => self
                .results_state
                .selected()
                .and_then(|index| self.results.get(index)),
            Focus::Queue => self
                .queue_state
                .selected()
                .and_then(|index| self.queue.get(index)),
            Focus::Recommendations => self
                .recommendations_state
                .selected()
                .and_then(|index| self.recommendations.get(index)),
            Focus::Account => self
                .account_state
                .selected()
                .and_then(|index| self.account_tracks.get(index)),
            Focus::Artist => self
                .artist_tracks_state
                .selected()
                .and_then(|index| self.artist_tracks.get(index)),
            Focus::Lyrics => self.current_track(),
            Focus::Search | Focus::Playlists | Focus::ArtistPlaylists => None,
        };
        match track {
            Some(track) if track.artist_url().is_some() => {
                Action::OpenArtist(Box::new(track.clone()))
            }
            _ => Action::None,
        }
    }

    pub fn current_track(&self) -> Option<&Track> {
        self.current_index.and_then(|index| self.queue.get(index))
    }

    pub fn reset_player(&mut self) {
        self.context_generation = self.context_generation.wrapping_add(1);
        self.current_index = None;
        self.position = 0.0;
        self.duration = None;
        self.paused = false;
        self.idle = true;
        self.loading = false;
        self.artwork = None;
        self.rendered_artwork = None;
        self.artwork_render_request = None;
        self.artwork_rendering = None;
        self.artwork_render_failed = None;
        self.artwork_loading = false;
        self.artwork_error = None;
        self.lyrics = None;
        self.lyrics_loading = false;
        self.lyrics_error = None;
        self.recommendations.clear();
        self.recommendations_state.select(None);
        self.recommendations_loading = false;
        self.recommendations_error = None;
        self.playlists.clear();
        self.playlists_state.select(None);
        self.playlists_loading = false;
        self.playlists_error = None;
        self.playback_status = "ГОТОВ".to_owned();
    }
}

fn move_table_selection(state: &mut TableState, len: usize, direction: isize) {
    if len == 0 {
        state.select(None);
        return;
    }
    let current = state.selected().unwrap_or(0);
    let next = if direction < 0 {
        current.saturating_sub(direction.unsigned_abs())
    } else {
        current.saturating_add(direction as usize).min(len - 1)
    };
    state.select(Some(next));
}

fn contains(area: Rect, x: u16, y: u16) -> bool {
    x >= area.x
        && x < area.x.saturating_add(area.width)
        && y >= area.y
        && y < area.y.saturating_add(area.height)
}

#[cfg(test)]
mod tests {
    use crossterm::event::KeyEvent;

    use super::*;

    #[test]
    fn unicode_search_input_can_be_edited() {
        let mut app = App::new(true);
        app.handle_key(KeyEvent::new(KeyCode::Char('м'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('у'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(app.query, "м");
        assert_eq!(app.query_cursor, "м".len());
    }

    #[test]
    fn empty_search_is_rejected() {
        let mut app = App::new(true);
        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            Action::None
        ));
        assert_eq!(app.status_level, StatusLevel::Error);
    }

    #[test]
    fn search_history_can_be_recalled_and_restores_the_draft() {
        let mut app = App::new(true);
        app.set_search_history(vec!["first query".to_owned(), "второй запрос".to_owned()]);
        app.query = "unfinished".to_owned();
        app.query_cursor = app.query.len();

        app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.query, "второй запрос");
        app.handle_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(app.query, "first query");
        app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.query, "второй запрос");
        app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.query, "unfinished");
        assert_eq!(app.focus, Focus::Search);
    }

    #[test]
    fn submitted_search_is_added_to_history() {
        let mut app = App::new(true);
        app.query = "  Massive   Attack  ".to_owned();
        app.query_cursor = app.query.len();

        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            Action::Search { query, .. } if query == "Massive Attack"
        ));
        assert_eq!(app.query, "Massive Attack");
        assert_eq!(app.search_history, vec!["Massive Attack"]);
    }

    #[test]
    fn lyrics_focus_does_not_replace_the_side_view() {
        let mut app = App::new(true);
        app.focus = Focus::Queue;
        app.handle_key(KeyEvent::new(KeyCode::Char('7'), KeyModifiers::NONE));
        assert_eq!(app.focus, Focus::Lyrics);
        assert_eq!(app.side_view, SideView::Queue);
    }

    #[test]
    fn artist_view_and_profile_action_are_available() {
        let mut app = App::new(true);
        app.focus = Focus::Queue;
        app.handle_key(KeyEvent::new(KeyCode::Char('6'), KeyModifiers::NONE));
        assert_eq!(app.side_view, SideView::Artist);
        assert_eq!(app.focus, Focus::Artist);

        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(app.focus, Focus::ArtistPlaylists);

        app.results.push(Track {
            id: "one".to_owned(),
            urn: None,
            title: "One".to_owned(),
            artist: "Artist".to_owned(),
            url: "https://soundcloud.com/artist/one".to_owned(),
            duration: None,
            plays: None,
            likes: None,
            artwork_url: None,
            thumbnail_url: None,
            description: None,
            genre: None,
            uploader_url: Some("https://soundcloud.com/artist".to_owned()),
            user_liked: false,
        });
        app.results_state.select(Some(0));
        app.select_side_view(SideView::Results);
        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE)),
            Action::OpenArtist(track) if track.id == "one"
        ));
    }

    #[test]
    fn layout_settings_are_edited_and_reset_from_f2() {
        let mut app = App::new(true);
        app.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE));
        assert!(app.settings_visible);

        let original = app.settings.sidebar_dock;
        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE)),
            Action::SaveSettings
        ));
        assert_ne!(app.settings.sidebar_dock, original);

        app.handle_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
        assert_eq!(app.settings, UiSettings::default());
        assert!(matches!(
            app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
            Action::SaveSettings
        ));
        assert!(!app.settings_visible);
    }
}
