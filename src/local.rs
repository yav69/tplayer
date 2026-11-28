use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

use crate::model::Track;

const EXTENSIONS: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "m4a", "mp4", "aac", "wav", "wma", "aiff", "aif", "alac",
    "ape",
];
const MAX_DEPTH: usize = 8;

pub fn tracks_from_arguments(arguments: &[String]) -> Result<Vec<Track>> {
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    for argument in arguments.iter().skip(1) {
        if argument.starts_with('-') {
            continue;
        }
        collect(&PathBuf::from(argument), 0, &mut tracks, &mut seen)?;
    }
    tracks.sort_by(|left, right| {
        left.title
            .cmp(&right.title)
            .then_with(|| left.url.cmp(&right.url))
    });
    Ok(tracks)
}

pub fn tracks_from_path(path: &Path) -> Result<Vec<Track>> {
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    collect(path, 0, &mut tracks, &mut seen)?;
    Ok(tracks)
}

fn collect(
    path: &Path,
    depth: usize,
    tracks: &mut Vec<Track>,
    seen: &mut HashSet<String>,
) -> Result<()> {
    if depth > MAX_DEPTH {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(path)
        .with_context(|| format!("Не найден локальный файл: {}", path.display()))?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    let hidden = depth > 0
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with('.'));
    if hidden {
        return Ok(());
    }

    if metadata.is_dir() {
        let mut entries = fs::read_dir(path)
            .with_context(|| format!("Не удалось прочитать папку: {}", path.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        entries.sort();
        for entry in entries {
            collect(&entry, depth + 1, tracks, seen)?;
        }
        return Ok(());
    }

    if !metadata.is_file() || !is_audio(path) {
        return Ok(());
    }
    let track = track_from_path(path);
    if seen.insert(track.url.clone()) {
        tracks.push(track);
    }
    Ok(())
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

fn track_from_path(path: &Path) -> Track {
    let absolute = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let url = absolute.to_string_lossy().into_owned();
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("Без названия");
    let (title, performer) = split_performer_title(stem);
    let folder = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("Local files");
    Track {
        id: format!("local:{url}"),
        urn: None,
        title,
        artist: performer.unwrap_or_else(|| folder.to_owned()),
        url,
        duration: None,
        plays: None,
        likes: None,
        artwork_url: None,
        thumbnail_url: None,
        description: None,
        genre: None,
        uploader_url: None,
        user_liked: false,
    }
}

fn split_performer_title(stem: &str) -> (String, Option<String>) {
    if let Some((performer, title)) = stem.split_once(" - ") {
        let performer = performer.trim();
        let title = title.trim();
        let looks_like_track_number = performer
            .chars()
            .all(|character| character.is_ascii_digit() || character.is_whitespace());
        if !performer.is_empty() && !title.is_empty() && !looks_like_track_number {
            return (title.to_owned(), Some(performer.to_owned()));
        }
        if !title.is_empty() {
            return (title.to_owned(), None);
        }
    }
    (stem.trim().to_owned(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_extensions_are_detected() {
        assert!(is_audio(Path::new("song.MP3")));
        assert!(is_audio(Path::new("record.flac")));
        assert!(!is_audio(Path::new("cover.jpg")));
    }

    #[test]
    fn performer_title_is_split() {
        assert_eq!(
            split_performer_title("Massive Attack - Angel"),
            ("Angel".to_owned(), Some("Massive Attack".to_owned()))
        );
        assert_eq!(split_performer_title("Angel"), ("Angel".to_owned(), None));
    }

    #[test]
    fn folders_are_scanned_recursively() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("tplayer-local-{unique}"));
        let nested = root.join("album");
        fs::create_dir_all(&nested).expect("create test folders");
        fs::write(nested.join("01 - Intro.mp3"), b"").expect("write mp3");
        fs::write(nested.join("cover.jpg"), b"").expect("write cover");

        let tracks = tracks_from_path(&root).expect("scan folder");
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "Intro");
        assert_eq!(tracks[0].artist, "album");
        assert!(tracks[0].is_local());

        fs::remove_dir_all(root).expect("remove test folder");
    }
}
