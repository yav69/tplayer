use std::{
    env, fs,
    fs::OpenOptions,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

const APP_DIRECTORY: &str = "tplayer";
const LEGACY_APP_DIRECTORY: &str = "soundcloud-tui";
const HISTORY_FILE: &str = "search-history.txt";

pub fn load() -> Result<Vec<String>> {
    let path = history_path()?;
    migrate_legacy_history(&path)?;
    load_from(&path).with_context(|| format!("не удалось прочитать {}", path.display()))
}

pub fn append(query: &str) -> Result<()> {
    let path = history_path()?;
    append_to(&path, query).with_context(|| format!("не удалось записать {}", path.display()))
}

fn history_path() -> Result<PathBuf> {
    let state_home = env::var_os("XDG_STATE_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute());

    let base = match state_home {
        Some(path) => path,
        None => {
            let home = env::var_os("HOME").context("переменная HOME не задана")?;
            PathBuf::from(home).join(".local/state")
        }
    };

    Ok(base.join(APP_DIRECTORY).join(HISTORY_FILE))
}

fn migrate_legacy_history(path: &Path) -> Result<()> {
    if path.exists() {
        return Ok(());
    }
    let Some(state_home) = path.parent().and_then(Path::parent) else {
        return Ok(());
    };
    let legacy = state_home.join(LEGACY_APP_DIRECTORY).join(HISTORY_FILE);
    if !legacy.exists() {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(legacy, path)?;
    Ok(())
}

fn load_from(path: &Path) -> Result<Vec<String>> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };

    Ok(contents
        .lines()
        .filter(|query| !query.is_empty())
        .map(str::to_owned)
        .collect())
}

fn append_to(path: &Path, query: &str) -> Result<()> {
    if query.is_empty() {
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(format!("{query}\n").as_bytes())?;
    file.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn queries_are_appended_and_loaded_in_order() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos();
        let directory =
            env::temp_dir().join(format!("tplayer-history-{}-{unique}", std::process::id()));
        let path = directory.join(HISTORY_FILE);

        append_to(&path, "Massive Attack").expect("first query should be stored");
        append_to(&path, "русская музыка").expect("Unicode query should be stored");

        assert_eq!(
            load_from(&path).expect("history should be loaded"),
            vec!["Massive Attack", "русская музыка"]
        );

        fs::remove_dir_all(directory).expect("test history should be removed");
    }

    #[test]
    fn missing_history_is_empty() {
        let path = env::temp_dir().join(format!("missing-tplayer-history-{}", std::process::id()));
        assert!(load_from(&path)
            .expect("missing history should not be an error")
            .is_empty());
    }
}
