use std::{
    collections::{HashMap, HashSet},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use anyhow::{bail, Context, Result};
use reqwest::Method;
use serde_json::Value;
use tokio::{
    process::Command,
    sync::RwLock,
    time::{sleep, timeout},
};

use crate::model::{
    parse_api_playlists, parse_api_tracks, parse_playlists_output, parse_search_output,
    AccountProfile, ArtistData, ArtistProfile, Artwork, Lyrics, SoundCloudPlaylist, Track,
};

#[derive(Clone, Debug)]
pub struct SoundCloudCatalogue {
    executable: String,
    limit: usize,
    timeout: Duration,
    http: reqwest::Client,
    access_token: Option<String>,
    search_cache: Arc<RwLock<HashMap<String, Vec<Track>>>>,
    artist_cache: Arc<RwLock<HashMap<String, ArtistData>>>,
    playlist_cache: Arc<RwLock<HashMap<String, Vec<Track>>>>,
    related_cache: Arc<RwLock<HashMap<String, Vec<Track>>>>,
    track_playlists_cache: Arc<RwLock<HashMap<String, Vec<SoundCloudPlaylist>>>>,
}

impl Default for SoundCloudCatalogue {
    fn default() -> Self {
        Self::with_access_token(None)
    }
}

impl SoundCloudCatalogue {
    pub fn with_access_token(access_token: Option<String>) -> Self {
        Self {
            executable: "yt-dlp".to_owned(),
            limit: 15,
            timeout: Duration::from_secs(30),
            http: reqwest::Client::builder()
                .user_agent(concat!("tplayer/", env!("CARGO_PKG_VERSION")))
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap_or_default(),
            access_token,
            search_cache: Arc::new(RwLock::new(HashMap::new())),
            artist_cache: Arc::new(RwLock::new(HashMap::new())),
            playlist_cache: Arc::new(RwLock::new(HashMap::new())),
            related_cache: Arc::new(RwLock::new(HashMap::new())),
            track_playlists_cache: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub fn is_authenticated(&self) -> bool {
        self.access_token.is_some()
    }

    pub async fn search(&self, query: &str) -> Result<Vec<Track>> {
        let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
        if query.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(tracks) = self.search_cache.read().await.get(&query).cloned() {
            return Ok(tracks);
        }
        let limit = self.limit.clamp(1, 50);
        let target = format!("scsearch{limit}:{query}");

        if self.access_token.is_none() {
            let output = self.run_yt_dlp(&target, limit, true).await?;
            let tracks = parse_search_output(&output);
            self.cache_search(query, &tracks).await;
            return Ok(tracks);
        }

        // Give the official API a short head start, but do not make the user
        // wait for it: if it is slow, the public `yt-dlp` search wins the race.
        let limit_value = limit.to_string();
        let query_params = [
            ("q", query.as_str()),
            ("access", "playable"),
            ("limit", limit_value.as_str()),
            ("linked_partitioning", "true"),
        ];
        let api = self.official_tracks("https://api.soundcloud.com/tracks", &query_params);
        let public = async {
            sleep(Duration::from_millis(350)).await;
            self.run_yt_dlp(&target, limit, true).await
        };
        tokio::pin!(api, public);
        let mut api_done = false;
        loop {
            tokio::select! {
                result = &mut api, if !api_done => {
                    api_done = true;
                    if let Ok(tracks) = result {
                        self.cache_search(query.clone(), &tracks).await;
                        return Ok(tracks);
                    }
                }
                output = &mut public => {
                    let output = output?;
                    let tracks = parse_search_output(&output);
                    self.cache_search(query.clone(), &tracks).await;
                    return Ok(tracks);
                }
            }
        }
    }

    pub async fn related(&self, track: &Track) -> Result<Vec<Track>> {
        if let Some(tracks) = self.related_cache.read().await.get(&track.url).cloned() {
            return Ok(tracks);
        }
        let target = relation_url(&track.url, "recommended");
        let output = self.run_yt_dlp(&target, 15, true).await?;
        let tracks = parse_search_output(&output);
        let mut cache = self.related_cache.write().await;
        if cache.len() >= 32 {
            cache.clear();
        }
        cache.insert(track.url.clone(), tracks.clone());
        Ok(tracks)
    }

    pub async fn playlists(&self, track: &Track) -> Result<Vec<SoundCloudPlaylist>> {
        if let Some(playlists) = self
            .track_playlists_cache
            .read()
            .await
            .get(&track.url)
            .cloned()
        {
            return Ok(playlists);
        }
        let sets_url = relation_url(&track.url, "sets");
        let albums_url = relation_url(&track.url, "albums");
        let (sets_result, albums_result) = tokio::join!(
            self.run_yt_dlp(&sets_url, 12, true),
            self.run_yt_dlp(&albums_url, 12, true)
        );

        if sets_result.is_err() && albums_result.is_err() {
            return sets_result
                .map(|_| Vec::new())
                .context("Не удалось загрузить плейлисты SoundCloud");
        }

        let mut playlists = Vec::new();
        if let Ok(output) = sets_result {
            playlists.extend(parse_playlists_output(&output, "playlist"));
        }
        if let Ok(output) = albums_result {
            playlists.extend(parse_playlists_output(&output, "album"));
        }
        let mut seen = HashSet::new();
        playlists.retain(|playlist| seen.insert(playlist.id.clone()));
        let mut cache = self.track_playlists_cache.write().await;
        if cache.len() >= 32 {
            cache.clear();
        }
        cache.insert(track.url.clone(), playlists.clone());
        Ok(playlists)
    }

    pub async fn playlist_tracks(&self, playlist: &SoundCloudPlaylist) -> Result<Vec<Track>> {
        if let Some(tracks) = self.playlist_cache.read().await.get(&playlist.url).cloned() {
            return Ok(tracks);
        }
        let output = self.run_yt_dlp(&playlist.url, 50, true).await?;
        let tracks = parse_search_output(&output);
        let mut cache = self.playlist_cache.write().await;
        if cache.len() >= 32 {
            cache.clear();
        }
        cache.insert(playlist.url.clone(), tracks.clone());
        Ok(tracks)
    }

    pub async fn artist(&self, track: &Track) -> Result<ArtistData> {
        let artist_url = track
            .artist_url()
            .context("У выбранного трека нет страницы исполнителя")?;
        if let Some(data) = self.artist_cache.read().await.get(&artist_url).cloned() {
            return Ok(data);
        }
        let data = if self.access_token.is_some() {
            match self.artist_from_api(&artist_url).await {
                Ok(data) => data,
                Err(error) => {
                    let mut data = self.artist_public(&artist_url).await?;
                    data.source = format!("yt-dlp · API недоступен: {error}");
                    data
                }
            }
        } else {
            self.artist_public(&artist_url).await?
        };
        let mut cache = self.artist_cache.write().await;
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert(artist_url, data.clone());
        Ok(data)
    }

    async fn artist_from_api(&self, artist_url: &str) -> Result<ArtistData> {
        let user = self
            .authorized_get("https://api.soundcloud.com/resolve", &[("url", artist_url)])
            .await?;
        let id = match user.get("id") {
            Some(Value::String(value)) => value.clone(),
            Some(Value::Number(value)) => value.to_string(),
            _ => anyhow::bail!("SoundCloud не вернул ID исполнителя"),
        };
        let profile = ArtistProfile::from_api_value(&user)
            .context("SoundCloud вернул неполный профиль исполнителя")?;
        let tracks_url = format!("https://api.soundcloud.com/users/{id}/tracks");
        let playlists_url = format!("https://api.soundcloud.com/users/{id}/playlists");
        let (tracks_value, playlists_value) = tokio::try_join!(
            self.authorized_get(
                &tracks_url,
                &[
                    ("limit", "50"),
                    ("access", "playable"),
                    ("linked_partitioning", "true"),
                ],
            ),
            self.authorized_get(
                &playlists_url,
                &[("limit", "20"), ("linked_partitioning", "true")],
            ),
        )?;
        Ok(ArtistData {
            profile,
            tracks: parse_api_tracks(&tracks_value),
            playlists: parse_api_playlists(&playlists_value, "playlist"),
            source: "SoundCloud API".to_owned(),
        })
    }

    async fn artist_public(&self, artist_url: &str) -> Result<ArtistData> {
        let output = self.run_yt_dlp(artist_url, 50, true).await?;
        let mut tracks = parse_search_output(&output);
        if tracks.is_empty() {
            anyhow::bail!("У исполнителя нет публичных треков");
        }
        let slug = artist_url
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("artist");
        let artist_name = if tracks[0].artist == "Неизвестный автор" {
            slug.to_owned()
        } else {
            tracks[0].artist.clone()
        };
        for track in &mut tracks {
            track.artist.clone_from(&artist_name);
            track.uploader_url = Some(artist_url.to_owned());
        }
        let profile = ArtistProfile::from_public(&tracks[0], artist_url, &tracks);
        Ok(ArtistData {
            profile,
            tracks,
            playlists: Vec::new(),
            source: "yt-dlp".to_owned(),
        })
    }

    pub async fn artist_playlists(&self, artist_url: &str) -> Result<Vec<SoundCloudPlaylist>> {
        if let Some(playlists) = self
            .track_playlists_cache
            .read()
            .await
            .get(artist_url)
            .cloned()
        {
            return Ok(playlists);
        }
        let sets_url = relation_url(artist_url, "sets");
        let albums_url = relation_url(artist_url, "albums");
        let (sets, albums) = tokio::join!(
            self.run_yt_dlp(&sets_url, 20, true),
            self.run_yt_dlp(&albums_url, 20, true),
        );
        let mut playlists = Vec::new();
        if let Ok(output) = sets {
            playlists.extend(parse_playlists_output(&output, "playlist"));
        }
        if let Ok(output) = albums {
            playlists.extend(parse_playlists_output(&output, "album"));
        }
        let mut seen = HashSet::new();
        playlists.retain(|playlist| seen.insert(playlist.id.clone()));
        let mut cache = self.track_playlists_cache.write().await;
        if cache.len() >= 32 {
            cache.clear();
        }
        cache.insert(artist_url.to_owned(), playlists.clone());
        Ok(playlists)
    }

    pub async fn artwork(&self, track: &Track) -> Result<Option<Artwork>> {
        let Some(url) = track.artwork_url.as_deref() else {
            return Ok(None);
        };
        self.artwork_from_url(url, 192).await
    }

    pub async fn thumbnail(&self, track: &Track) -> Result<Option<Artwork>> {
        let Some(url) = track
            .thumbnail_url
            .as_deref()
            .or(track.artwork_url.as_deref())
        else {
            return Ok(None);
        };
        self.artwork_from_url(url, 64).await
    }

    pub async fn account(&self) -> Result<(AccountProfile, Vec<Track>)> {
        let profile_request = self.authorized_get("https://api.soundcloud.com/me", &[]);
        let tracks_request = self.official_tracks(
            "https://api.soundcloud.com/me/likes/tracks",
            &[("limit", "50"), ("linked_partitioning", "true")],
        );
        let (profile, mut tracks) = tokio::try_join!(profile_request, tracks_request)?;
        for track in &mut tracks {
            track.user_liked = true;
        }
        let profile = AccountProfile::from_value(&profile)
            .context("SoundCloud вернул неполный профиль аккаунта")?;
        Ok((profile, tracks))
    }

    pub async fn set_like(&self, urn: &str, liked: bool) -> Result<()> {
        let token = self
            .access_token
            .as_deref()
            .context("Сначала подключите аккаунт: tp login")?;
        let mut url = reqwest::Url::parse("https://api.soundcloud.com/likes/tracks/")?;
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("Некорректный адрес SoundCloud API"))?
            .push(urn);
        self.http
            .request(if liked { Method::POST } else { Method::DELETE }, url)
            .header("Authorization", format!("OAuth {token}"))
            .send()
            .await
            .context("SoundCloud не ответил на изменение лайка")?
            .error_for_status()
            .context("SoundCloud не изменил лайк")?;
        Ok(())
    }

    async fn artwork_from_url(&self, url: &str, maximum_size: u32) -> Result<Option<Artwork>> {
        let response = self
            .http
            .get(url)
            .send()
            .await
            .context("Не удалось загрузить обложку SoundCloud")?
            .error_for_status()
            .context("SoundCloud не отдал обложку")?;
        if response
            .content_length()
            .is_some_and(|length| length > 10 * 1024 * 1024)
        {
            bail!("Обложка SoundCloud слишком большая");
        }
        let bytes = response
            .bytes()
            .await
            .context("Не удалось прочитать обложку SoundCloud")?;
        if bytes.len() > 10 * 1024 * 1024 {
            bail!("Обложка SoundCloud слишком большая");
        }
        let decoded = image::load_from_memory(&bytes).context("Неизвестный формат обложки")?;
        let resized = decoded.thumbnail(maximum_size, maximum_size).to_rgb8();
        let (width, height) = resized.dimensions();
        Ok(Artwork::from_rgb(width, height, resized.into_raw()))
    }

    async fn official_tracks(&self, url: &str, query: &[(&str, &str)]) -> Result<Vec<Track>> {
        let value = self.authorized_get(url, query).await?;
        Ok(parse_api_tracks(&value))
    }

    async fn authorized_get(&self, url: &str, query: &[(&str, &str)]) -> Result<Value> {
        let token = self
            .access_token
            .as_deref()
            .context("Аккаунт SoundCloud не подключён")?;
        self.http
            .get(url)
            .header("Authorization", format!("OAuth {token}"))
            .query(query)
            .send()
            .await
            .context("SoundCloud API не ответил")?
            .error_for_status()
            .context("SoundCloud API вернул ошибку")?
            .json::<Value>()
            .await
            .context("Не удалось разобрать ответ SoundCloud API")
    }

    async fn cache_search(&self, query: String, tracks: &[Track]) {
        let mut cache = self.search_cache.write().await;
        if cache.len() >= 64 {
            cache.clear();
        }
        cache.insert(query, tracks.to_vec());
    }

    pub async fn lyrics(&self, track: &Track) -> Result<Option<Lyrics>> {
        let fallback = Lyrics::from_description(track);
        let response = match self
            .http
            .get("https://lrclib.net/api/search")
            .query(&[("q", track.title.as_str())])
            .send()
            .await
        {
            Ok(response) => response,
            Err(_) if fallback.is_some() => return Ok(fallback),
            Err(error) => return Err(error).context("Сервис текстов песен не ответил"),
        };
        let response = match response.error_for_status() {
            Ok(response) => response,
            Err(_) if fallback.is_some() => return Ok(fallback),
            Err(error) => return Err(error).context("Сервис текстов песен вернул ошибку"),
        };
        let value: Value = match response.json().await {
            Ok(value) => value,
            Err(_) if fallback.is_some() => return Ok(fallback),
            Err(error) => return Err(error).context("Не удалось разобрать ответ сервиса текстов"),
        };
        let lyrics = value
            .as_array()
            .and_then(|candidates| best_lyrics_candidate(candidates, track))
            .and_then(Lyrics::from_lrclib)
            .or(fallback);
        Ok(lyrics)
    }

    async fn run_yt_dlp(&self, target: &str, limit: usize, flat: bool) -> Result<Vec<u8>> {
        let mut command = Command::new(&self.executable);
        command
            .args([
                "--ignore-config",
                "--quiet",
                "--no-warnings",
                "--skip-download",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if flat {
            command.arg("--flat-playlist");
        }
        command.args([
            "--playlist-end",
            &limit.clamp(1, 100).to_string(),
            "--socket-timeout",
            "8",
            "--extractor-retries",
            "2",
            "--dump-json",
            "--",
            target,
        ]);

        let output = timeout(self.timeout, command.output())
            .await
            .context("SoundCloud не ответил вовремя. Попробуйте ещё раз")?
            .with_context(|| {
                format!(
                    "Не найден {}. Переустановите Tplayer или установите yt-dlp",
                    self.executable
                )
            })?;

        if !output.status.success() && output.stdout.is_empty() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let details = stderr
                .lines()
                .next_back()
                .unwrap_or("неизвестная ошибка yt-dlp");
            bail!("Ошибка SoundCloud: {details}");
        }
        Ok(output.stdout)
    }
}

fn relation_url(track_url: &str, relation: &str) -> String {
    let (base, query) = track_url.split_once('?').unwrap_or((track_url, ""));
    let url = format!("{}/{relation}", base.trim_end_matches('/'));
    if query.is_empty() {
        url
    } else {
        format!("{url}?{query}")
    }
}

fn best_lyrics_candidate<'a>(candidates: &'a [Value], track: &Track) -> Option<&'a Value> {
    candidates
        .iter()
        .filter_map(|candidate| {
            let score = lyrics_match_score(candidate, track)?;
            Some((score, candidate))
        })
        .filter(|(score, _)| *score >= 45)
        .max_by_key(|(score, _)| *score)
        .map(|(_, candidate)| candidate)
}

fn lyrics_match_score(candidate: &Value, track: &Track) -> Option<i64> {
    let candidate_track = candidate.get("trackName")?.as_str()?;
    let candidate_artist = candidate
        .get("artistName")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let wanted_title = normalize_match_text(&track.title);
    let wanted_artist = normalize_match_text(&track.artist);
    let found_title = normalize_match_text(candidate_track);
    let found_artist = normalize_match_text(candidate_artist);
    if found_title.is_empty() {
        return None;
    }

    let mut score = 0;
    if wanted_title == found_title {
        score += 80;
    } else if wanted_title.contains(&found_title) || found_title.contains(&wanted_title) {
        score += 45;
    }
    if !found_artist.is_empty() && wanted_title.contains(&found_artist) {
        score += 45;
    }
    if !wanted_artist.is_empty()
        && !found_artist.is_empty()
        && (wanted_artist.contains(&found_artist) || found_artist.contains(&wanted_artist))
    {
        score += 35;
    }
    if let (Some(wanted), Some(found)) = (
        track.duration,
        candidate.get("duration").and_then(Value::as_f64),
    ) {
        let difference = (wanted - found).abs();
        score += if difference <= 3.0 {
            100
        } else if difference <= 10.0 {
            70
        } else if difference <= 25.0 {
            35
        } else if difference <= 60.0 {
            5
        } else {
            -40
        };
    }
    if candidate
        .get("syncedLyrics")
        .and_then(Value::as_str)
        .is_some_and(|lyrics| !lyrics.trim().is_empty())
    {
        score += 8;
    }
    Some(score)
}

fn normalize_match_text(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|character| character.is_alphanumeric())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relation_is_added_before_query_string() {
        assert_eq!(
            relation_url("https://soundcloud.com/a/b?secret_token=one", "recommended"),
            "https://soundcloud.com/a/b/recommended?secret_token=one"
        );
    }

    #[test]
    fn lyrics_candidate_uses_title_artist_and_duration() {
        let track = Track {
            id: "one".to_owned(),
            urn: Some("soundcloud:tracks:one".to_owned()),
            title: "Angel (Massive Attack)".to_owned(),
            artist: "Uploader".to_owned(),
            url: "https://soundcloud.com/a/b".to_owned(),
            duration: Some(379.0),
            plays: None,
            likes: None,
            artwork_url: None,
            thumbnail_url: None,
            description: None,
            genre: None,
            uploader_url: None,
            user_liked: false,
        };
        let wrong = serde_json::json!({
            "trackName": "Angel",
            "artistName": "Someone Else",
            "duration": 210.0
        });
        let right = serde_json::json!({
            "trackName": "Angel",
            "artistName": "Massive Attack",
            "duration": 380.0,
            "syncedLyrics": "[00:01.00]Line"
        });
        let values = vec![wrong, right.clone()];
        assert_eq!(best_lyrics_candidate(&values, &track), Some(&right));
    }
}
