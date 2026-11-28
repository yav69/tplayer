use serde_json::Value;

use crate::model::{
    AccountProfile, ArtistData, Artwork, Lyrics, RenderedArtwork, SoundCloudPlaylist, Track,
};

#[derive(Debug)]
pub enum AppEvent {
    SearchFinished {
        generation: u64,
        query: String,
        result: Result<Vec<Track>, String>,
    },
    AccountFinished {
        result: Result<(AccountProfile, Vec<Track>), String>,
    },
    ArtistFinished {
        generation: u64,
        result: Result<ArtistData, String>,
    },
    ArtistPlaylistsFinished {
        generation: u64,
        result: Result<Vec<SoundCloudPlaylist>, String>,
    },
    ThumbnailFinished {
        track_id: String,
        result: Result<Option<Artwork>, String>,
    },
    LikeFinished {
        urn: String,
        liked: bool,
        result: Result<(), String>,
    },
    ArtworkFinished {
        generation: u64,
        result: Result<Option<Artwork>, String>,
    },
    ArtworkRendered {
        generation: u64,
        width: u16,
        height: u16,
        result: Result<RenderedArtwork, String>,
    },
    LyricsFinished {
        generation: u64,
        result: Result<Option<Lyrics>, String>,
    },
    RecommendationsFinished {
        generation: u64,
        result: Result<Vec<Track>, String>,
    },
    PlaylistsFinished {
        generation: u64,
        result: Result<Vec<SoundCloudPlaylist>, String>,
    },
    PlaylistTracksFinished {
        generation: u64,
        playlist_title: String,
        autoplay: bool,
        result: Result<Vec<Track>, String>,
    },
    Player(PlayerEvent),
    Spectrum(Vec<u16>),
    VisualizerStopped,
}

#[derive(Debug)]
pub enum PlayerEvent {
    PropertyChanged {
        name: String,
        value: Value,
    },
    FileLoaded,
    PlaybackRestarted,
    EndFile {
        reason: String,
        error: Option<String>,
    },
    Disconnected,
}
