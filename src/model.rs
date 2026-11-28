use std::collections::HashSet;

use ratatui::text::Text;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: String,
    pub urn: Option<String>,
    pub title: String,
    pub artist: String,
    pub url: String,
    pub duration: Option<f64>,
    pub plays: Option<u64>,
    pub likes: Option<u64>,
    pub artwork_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub description: Option<String>,
    pub genre: Option<String>,
    pub uploader_url: Option<String>,
    pub user_liked: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SoundCloudPlaylist {
    pub id: String,
    pub title: String,
    pub url: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AccountProfile {
    pub username: String,
    pub plan: String,
    pub permalink_url: Option<String>,
    pub avatar_url: Option<String>,
    pub followers: Option<u64>,
    pub followings: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArtistProfile {
    pub id: String,
    pub username: String,
    pub display_name: Option<String>,
    pub permalink_url: String,
    pub avatar_url: Option<String>,
    pub description: Option<String>,
    pub followers: Option<u64>,
    pub followings: Option<u64>,
    pub track_count: Option<u64>,
    pub playlist_count: Option<u64>,
    pub country: Option<String>,
    pub verified: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArtistData {
    pub profile: ArtistProfile,
    pub tracks: Vec<Track>,
    pub playlists: Vec<SoundCloudPlaylist>,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Artwork {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 3]>,
}

#[derive(Clone, Debug)]
pub struct RenderedArtwork {
    pub width: u16,
    pub height: u16,
    pub text: Text<'static>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lyrics {
    pub track_name: String,
    pub artist_name: String,
    pub source: String,
    pub synced: bool,
    pub lines: Vec<LyricLine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    pub timestamp: Option<f64>,
    pub text: String,
}

impl Track {
    pub fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let id = match object.get("id")? {
            Value::String(value) => value.clone(),
            Value::Number(value) => value.to_string(),
            _ => return None,
        };
        let url = object
            .get("webpage_url")
            .or_else(|| object.get("original_url"))?
            .as_str()?;
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return None;
        }

        let artist = object
            .get("artists")
            .and_then(Value::as_array)
            .and_then(|artists| artists.first())
            .and_then(Value::as_str)
            .or_else(|| object.get("artist").and_then(Value::as_str))
            .or_else(|| object.get("creator").and_then(Value::as_str))
            .or_else(|| object.get("uploader").and_then(Value::as_str));

        Some(Self {
            urn: Some(format!("soundcloud:tracks:{id}")),
            id,
            title: clean_text(object.get("title").and_then(Value::as_str), "Без названия"),
            artist: clean_text(artist, "Неизвестный автор"),
            url: url.to_owned(),
            duration: number_as_f64(object.get("duration")),
            plays: number_as_u64(object.get("view_count")),
            likes: number_as_u64(object.get("like_count")),
            artwork_url: ytdlp_artwork_url(
                value,
                &["t500x500", "crop", "t300x300", "large", "original"],
            ),
            thumbnail_url: ytdlp_artwork_url(value, &["t67x67", "large", "small", "tiny"])
                .map(|url| soundcloud_artwork_size(&url, "t67x67")),
            description: optional_text(object.get("description")),
            genre: object
                .get("genre")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| {
                    object
                        .get("genres")
                        .and_then(Value::as_array)
                        .and_then(|genres| genres.first())
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                }),
            uploader_url: object
                .get("uploader_url")
                .and_then(Value::as_str)
                .map(str::to_owned),
            user_liked: false,
        })
    }

    pub fn from_api_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let urn = object.get("urn").and_then(Value::as_str)?.to_owned();
        let id = urn.rsplit(':').next()?.to_owned();
        let url = object.get("permalink_url")?.as_str()?.to_owned();
        let user = object.get("user").and_then(Value::as_object);
        let artist = object
            .get("metadata_artist")
            .and_then(Value::as_str)
            .filter(|artist| !artist.trim().is_empty())
            .or_else(|| {
                user.and_then(|user| user.get("username"))
                    .and_then(Value::as_str)
            });
        let source_artwork = object
            .get("artwork_url")
            .and_then(Value::as_str)
            .or_else(|| {
                user.and_then(|user| user.get("avatar_url"))
                    .and_then(Value::as_str)
            });

        Some(Self {
            id,
            urn: Some(urn),
            title: clean_text(object.get("title").and_then(Value::as_str), "Без названия"),
            artist: clean_text(artist, "Неизвестный автор"),
            url,
            duration: number_as_f64(object.get("duration")).map(|duration| duration / 1_000.0),
            plays: number_as_u64(object.get("playback_count")),
            likes: number_as_u64(object.get("favoritings_count")),
            artwork_url: source_artwork.map(|url| soundcloud_artwork_size(url, "t500x500")),
            thumbnail_url: source_artwork.map(|url| soundcloud_artwork_size(url, "t67x67")),
            description: optional_text(object.get("description")),
            genre: optional_text(object.get("genre")),
            uploader_url: user
                .and_then(|user| user.get("permalink_url"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            user_liked: object
                .get("user_favorite")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

impl Track {
    pub fn is_local(&self) -> bool {
        self.id.starts_with("local:")
            || self.url.starts_with('/')
            || self.url.starts_with("file://")
    }

    pub fn artist_url(&self) -> Option<String> {
        if let Some(url) = self.uploader_url.as_deref() {
            let url = url.trim_end_matches('/');
            if url.starts_with("https://") || url.starts_with("http://") {
                return Some(url.to_owned());
            }
        }

        let rest = self.url.split_once("://")?.1;
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = host.split('@').next_back()?.split(':').next()?;
        if !host.eq_ignore_ascii_case("soundcloud.com") && !host.ends_with(".soundcloud.com") {
            return None;
        }
        let slug = path.split('/').find(|part| !part.is_empty())?;
        if slug.is_empty() || slug.eq_ignore_ascii_case("search") {
            return None;
        }
        Some(format!("https://soundcloud.com/{slug}"))
    }
}

impl AccountProfile {
    pub fn from_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        Some(Self {
            username: clean_text(
                object.get("username").and_then(Value::as_str),
                "SoundCloud user",
            ),
            plan: clean_text(object.get("plan").and_then(Value::as_str), "unknown"),
            permalink_url: optional_text(object.get("permalink_url")),
            avatar_url: optional_text(object.get("avatar_url")),
            followers: number_as_u64(object.get("followers_count")),
            followings: number_as_u64(object.get("followings_count")),
        })
    }
}

impl ArtistProfile {
    pub fn from_api_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let id = match object.get("id")? {
            Value::String(value) => value.clone(),
            Value::Number(value) => value.to_string(),
            _ => return None,
        };
        let permalink_url = object.get("permalink_url")?.as_str()?.to_owned();
        Some(Self {
            id,
            username: clean_text(
                object.get("username").and_then(Value::as_str),
                "SoundCloud artist",
            ),
            display_name: optional_text(object.get("display_name")),
            permalink_url,
            avatar_url: optional_text(object.get("avatar_url")),
            description: object
                .get("description")
                .and_then(Value::as_str)
                .map(|value| clean_text(Some(value), ""))
                .filter(|value| !value.is_empty()),
            followers: number_as_u64(object.get("followers_count")),
            followings: number_as_u64(object.get("followings_count")),
            track_count: number_as_u64(object.get("track_count")),
            playlist_count: number_as_u64(object.get("playlist_count")),
            country: optional_text(object.get("country")),
            verified: object
                .get("verified")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }

    pub fn from_public(track: &Track, url: &str, tracks: &[Track]) -> Self {
        let slug = url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|slug| !slug.is_empty())
            .unwrap_or("artist");
        let username = if track.artist == "Неизвестный автор" {
            slug.to_owned()
        } else {
            track.artist.clone()
        };
        Self {
            id: slug.to_owned(),
            username,
            display_name: None,
            permalink_url: url.trim_end_matches('/').to_owned(),
            avatar_url: track.artwork_url.clone(),
            description: None,
            followers: None,
            followings: None,
            track_count: Some(tracks.len() as u64),
            playlist_count: None,
            country: None,
            verified: false,
        }
    }
}

impl SoundCloudPlaylist {
    pub fn from_value(value: &Value, kind: &str) -> Option<Self> {
        let object = value.as_object()?;
        let id = match object.get("id")? {
            Value::String(value) => value.clone(),
            Value::Number(value) => value.to_string(),
            _ => return None,
        };
        let url = object
            .get("webpage_url")
            .or_else(|| object.get("url"))
            .or_else(|| object.get("permalink_url"))?
            .as_str()?;
        Some(Self {
            id,
            title: clean_text(object.get("title").and_then(Value::as_str), "Без названия"),
            url: url.to_owned(),
            kind: kind.to_owned(),
        })
    }
}

impl Artwork {
    pub fn from_rgb(width: u32, height: u32, bytes: Vec<u8>) -> Option<Self> {
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(3)?;
        if width == 0 || height == 0 || bytes.len() != expected {
            return None;
        }
        let pixels = bytes.as_chunks::<3>().0.to_vec();
        Some(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        let x = x.min(self.width.saturating_sub(1));
        let y = y.min(self.height.saturating_sub(1));
        let index = usize::try_from(y.saturating_mul(self.width).saturating_add(x)).unwrap_or(0);
        self.pixels.get(index).copied().unwrap_or([0, 0, 0])
    }

    pub fn rgb_bytes(&self) -> Vec<u8> {
        self.pixels
            .iter()
            .flat_map(|pixel| pixel.iter().copied())
            .collect()
    }
}

impl Lyrics {
    pub fn from_lrclib(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let track_name = clean_text(
            object.get("trackName").and_then(Value::as_str),
            "Без названия",
        );
        let artist_name = clean_text(
            object.get("artistName").and_then(Value::as_str),
            "Неизвестный автор",
        );
        let synced_lines = object
            .get("syncedLyrics")
            .and_then(Value::as_str)
            .map(parse_lrc)
            .unwrap_or_default();
        if !synced_lines.is_empty() {
            return Some(Self {
                track_name,
                artist_name,
                source: "LRCLIB".to_owned(),
                synced: true,
                lines: synced_lines,
            });
        }

        let plain = object
            .get("plainLyrics")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|lyrics| !lyrics.is_empty());
        let instrumental = object
            .get("instrumental")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let lines = if let Some(plain) = plain {
            plain
                .lines()
                .map(|line| LyricLine {
                    timestamp: None,
                    text: display_lyric_line(line),
                })
                .collect()
        } else if instrumental {
            vec![LyricLine {
                timestamp: None,
                text: "♪ Инструментальная композиция ♪".to_owned(),
            }]
        } else {
            return None;
        };

        Some(Self {
            track_name,
            artist_name,
            source: "LRCLIB".to_owned(),
            synced: false,
            lines,
        })
    }

    pub fn from_description(track: &Track) -> Option<Self> {
        let description = track.description.as_deref()?.trim();
        let meaningful_lines = description
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        if meaningful_lines < 4 || description.chars().count() < 80 {
            return None;
        }
        Some(Self {
            track_name: track.title.clone(),
            artist_name: track.artist.clone(),
            source: "описание SoundCloud".to_owned(),
            synced: false,
            lines: description
                .lines()
                .map(|line| LyricLine {
                    timestamp: None,
                    text: display_lyric_line(line),
                })
                .collect(),
        })
    }

    pub fn active_line(&self, position: f64) -> Option<usize> {
        if !self.synced {
            return None;
        }
        self.lines.iter().rposition(|line| {
            line.timestamp
                .is_some_and(|timestamp| timestamp <= position.max(0.0))
        })
    }
}

fn clean_text(value: Option<&str>, fallback: &str) -> String {
    let cleaned = value
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        fallback.to_owned()
    } else {
        cleaned
    }
}

fn optional_text(value: Option<&Value>) -> Option<String> {
    let text = value?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn ytdlp_artwork_url(value: &Value, preferred_ids: &[&str]) -> Option<String> {
    let object = value.as_object()?;
    if let Some(thumbnails) = object.get("thumbnails").and_then(Value::as_array) {
        for preferred_id in preferred_ids {
            for thumbnail in thumbnails {
                let Some(thumbnail) = thumbnail.as_object() else {
                    continue;
                };
                if thumbnail.get("id").and_then(Value::as_str) == Some(*preferred_id) {
                    if let Some(url) = thumbnail.get("url").and_then(Value::as_str) {
                        return Some(url.to_owned());
                    }
                }
            }
        }
        if let Some(url) = thumbnails.iter().rev().find_map(|thumbnail| {
            thumbnail
                .get("url")
                .and_then(Value::as_str)
                .map(str::to_owned)
        }) {
            return Some(url);
        }
    }
    object
        .get("thumbnail")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn soundcloud_artwork_size(url: &str, size: &str) -> String {
    const VARIANTS: [&str; 10] = [
        "mini", "tiny", "small", "badge", "t67x67", "large", "t300x300", "crop", "t500x500",
        "original",
    ];
    for variant in VARIANTS {
        let marker = format!("-{variant}.");
        if let Some(index) = url.rfind(&marker) {
            let mut resized = url.to_owned();
            resized.replace_range(index..index + marker.len(), &format!("-{size}."));
            return resized;
        }
    }
    url.to_owned()
}

fn parse_lrc(value: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw_line in value.lines() {
        let mut rest = raw_line.trim();
        let mut timestamps = Vec::new();
        while let Some(tag) = rest.strip_prefix('[') {
            let Some(end) = tag.find(']') else {
                break;
            };
            if let Some(timestamp) = parse_lrc_timestamp(&tag[..end]) {
                timestamps.push(timestamp);
            }
            rest = &tag[end + 1..];
        }
        let text = display_lyric_line(rest);
        lines.extend(timestamps.into_iter().map(|timestamp| LyricLine {
            timestamp: Some(timestamp),
            text: text.clone(),
        }));
    }
    lines.sort_by(|left, right| {
        left.timestamp
            .partial_cmp(&right.timestamp)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lines
}

fn parse_lrc_timestamp(value: &str) -> Option<f64> {
    let (minutes, seconds) = value.split_once(':')?;
    let minutes = minutes.parse::<u64>().ok()?;
    let seconds = seconds.parse::<f64>().ok()?;
    (seconds < 60.0).then_some(minutes as f64 * 60.0 + seconds)
}

fn display_lyric_line(value: &str) -> String {
    let line = value.trim();
    if line.is_empty() {
        " ".to_owned()
    } else {
        line.to_owned()
    }
}

fn number_as_f64(value: Option<&Value>) -> Option<f64> {
    let number = match value? {
        Value::Number(number) => number.as_f64(),
        Value::String(number) => number.parse().ok(),
        _ => None,
    }?;
    Some(number.max(0.0))
}

fn number_as_u64(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number.as_u64(),
        Value::String(number) => number.parse().ok(),
        _ => None,
    }
}

pub fn parse_search_output(output: &[u8]) -> Vec<Track> {
    let text = String::from_utf8_lossy(output);
    let mut seen = HashSet::new();
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|value| Track::from_value(&value))
        .filter(|track| seen.insert(track.id.clone()))
        .collect()
}

pub fn parse_api_tracks(value: &Value) -> Vec<Track> {
    let entries = value
        .get("collection")
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    let Some(entries) = entries else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter_map(Track::from_api_value)
        .filter(|track| seen.insert(track.id.clone()))
        .collect()
}

pub fn parse_api_playlists(value: &Value, kind: &str) -> Vec<SoundCloudPlaylist> {
    let entries = value
        .get("collection")
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    let Some(entries) = entries else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter_map(|entry| SoundCloudPlaylist::from_value(entry, kind))
        .filter(|playlist| seen.insert(playlist.id.clone()))
        .collect()
}

pub fn parse_playlists_output(output: &[u8], kind: &str) -> Vec<SoundCloudPlaylist> {
    let text = String::from_utf8_lossy(output);
    let mut seen = HashSet::new();
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|value| SoundCloudPlaylist::from_value(&value, kind))
        .filter(|playlist| seen.insert(playlist.id.clone()))
        .collect()
}

pub fn format_duration(seconds: Option<f64>) -> String {
    let Some(seconds) = seconds else {
        return "--:--".to_owned();
    };
    let total = seconds.max(0.0).round() as u64;
    let hours = total / 3_600;
    let minutes = (total % 3_600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn compact_number(value: Option<u64>) -> String {
    let Some(value) = value else {
        return "—".to_owned();
    };
    for (threshold, suffix) in [(1_000_000_000, "B"), (1_000_000, "M"), (1_000, "K")] {
        if value >= threshold {
            let number = value as f64 / threshold as f64;
            return if number.fract() < 0.05 {
                format!("{number:.0}{suffix}")
            } else {
                format!("{number:.1}{suffix}")
            };
        }
    }
    value.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_is_parsed_from_ytdlp_json() {
        let value = serde_json::json!({
            "id": 42,
            "title": "  Night   Drive  ",
            "uploader": "Artist",
            "webpage_url": "https://soundcloud.com/artist/night-drive",
            "duration": "185.4",
            "view_count": "12500",
            "like_count": 900
            ,"description": "A midnight song",
            "genres": ["Ambient"],
            "thumbnail": "https://i1.sndcdn.com/artworks-test-t300x300.jpg",
            "uploader_url": "https://soundcloud.com/artist"
        });

        let track = Track::from_value(&value).expect("valid track");
        assert_eq!(track.id, "42");
        assert_eq!(track.urn.as_deref(), Some("soundcloud:tracks:42"));
        assert_eq!(track.title, "Night Drive");
        assert_eq!(track.artist, "Artist");
        assert_eq!(track.duration, Some(185.4));
        assert_eq!(track.plays, Some(12_500));
        assert_eq!(track.genre.as_deref(), Some("Ambient"));
        assert!(track
            .artwork_url
            .as_deref()
            .is_some_and(|url| url.contains("t300x300")));
        assert!(track
            .thumbnail_url
            .as_deref()
            .is_some_and(|url| url.contains("t67x67")));
    }

    #[test]
    fn track_is_parsed_from_official_api() {
        let value = serde_json::json!({
            "urn": "soundcloud:tracks:123",
            "title": "API Track",
            "permalink_url": "https://soundcloud.com/artist/api-track",
            "duration": 125000,
            "playback_count": 4200,
            "favoritings_count": 90,
            "artwork_url": "https://i1.sndcdn.com/artworks-test-large.jpg",
            "genre": "Electronic",
            "user_favorite": true,
            "user": {
                "username": "API Artist",
                "permalink_url": "https://soundcloud.com/artist"
            }
        });

        let track = Track::from_api_value(&value).expect("valid API track");
        assert_eq!(track.id, "123");
        assert_eq!(track.duration, Some(125.0));
        assert_eq!(track.artist, "API Artist");
        assert!(track.user_liked);
        assert!(track
            .thumbnail_url
            .as_deref()
            .is_some_and(|url| url.contains("t67x67")));
    }

    #[test]
    fn artist_url_is_derived_from_uploader_or_track_url() {
        let with_uploader = Track::from_value(&serde_json::json!({
            "id": "one",
            "title": "One",
            "webpage_url": "https://soundcloud.com/artist/one",
            "uploader_url": "https://soundcloud.com/artist/"
        }))
        .expect("track");
        assert_eq!(
            with_uploader.artist_url().as_deref(),
            Some("https://soundcloud.com/artist")
        );

        let from_track_url = Track::from_value(&serde_json::json!({
            "id": "two",
            "title": "Two",
            "webpage_url": "https://soundcloud.com/other/two?secret=1"
        }))
        .expect("track");
        assert_eq!(
            from_track_url.artist_url().as_deref(),
            Some("https://soundcloud.com/other")
        );
    }

    #[test]
    fn artist_profile_is_parsed_from_api_user() {
        let value = serde_json::json!({
            "id": 321,
            "username": "night-drive",
            "display_name": "Night Drive",
            "permalink_url": "https://soundcloud.com/night-drive",
            "avatar_url": "https://i1.sndcdn.com/avatars-test-large.jpg",
            "description": "  Ambient   radio  ",
            "followers_count": 12_500,
            "followings_count": 210,
            "track_count": 42,
            "playlist_count": 3,
            "country": "RU",
            "verified": true
        });
        let profile = ArtistProfile::from_api_value(&value).expect("artist profile");
        assert_eq!(profile.id, "321");
        assert_eq!(profile.username, "night-drive");
        assert_eq!(profile.display_name.as_deref(), Some("Night Drive"));
        assert_eq!(profile.followers, Some(12_500));
        assert_eq!(profile.track_count, Some(42));
        assert_eq!(profile.description.as_deref(), Some("Ambient radio"));
        assert!(profile.verified);
    }

    #[test]
    fn api_playlists_accept_permalink_url() {
        let value = serde_json::json!({
            "collection": [{
                "id": 7,
                "title": "Selected",
                "permalink_url": "https://soundcloud.com/artist/sets/selected",
                "playlist_type": "album"
            }]
        });
        let playlists = parse_api_playlists(&value, "album");
        assert_eq!(playlists.len(), 1);
        assert_eq!(
            playlists[0].url,
            "https://soundcloud.com/artist/sets/selected"
        );
        assert_eq!(playlists[0].kind, "album");
    }

    #[test]
    fn invalid_tracks_and_duplicates_are_ignored() {
        let output = br#"not json
{"id":"one","title":"First","uploader":"DJ","webpage_url":"https://soundcloud.com/a/one"}
{"id":"one","title":"Duplicate","uploader":"DJ","webpage_url":"https://soundcloud.com/a/one"}
{"id":"missing-url","title":"Invalid"}
"#;
        let tracks = parse_search_output(output);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "First");
    }

    #[test]
    fn display_helpers_format_values() {
        assert_eq!(format_duration(None), "--:--");
        assert_eq!(format_duration(Some(65.0)), "1:05");
        assert_eq!(format_duration(Some(3_661.0)), "1:01:01");
        assert_eq!(compact_number(Some(1_200)), "1.2K");
        assert_eq!(compact_number(Some(2_000_000)), "2M");
    }

    #[test]
    fn synced_lyrics_are_parsed_and_follow_playback() {
        let value = serde_json::json!({
            "trackName": "Night Drive",
            "artistName": "Artist",
            "syncedLyrics": "[00:01.25]First line\n[00:04.50]Second line",
            "plainLyrics": "First line\nSecond line"
        });
        let lyrics = Lyrics::from_lrclib(&value).expect("lyrics");
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines[0].timestamp, Some(1.25));
        assert_eq!(lyrics.active_line(4.6), Some(1));
    }

    #[test]
    fn artwork_rgb_data_is_validated() {
        assert!(Artwork::from_rgb(1, 1, vec![10, 20, 30]).is_some());
        assert!(Artwork::from_rgb(2, 2, vec![10, 20, 30]).is_none());
    }
}
