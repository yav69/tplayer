use std::{
    env, fs,
    fs::OpenOptions,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const SETTING_COUNT: usize = 25;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HorizontalDock {
    Left,
    #[default]
    Right,
}

impl HorizontalDock {
    pub fn toggled(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum VerticalDock {
    Top,
    #[default]
    Bottom,
}

impl VerticalDock {
    pub fn toggled(self) -> Self {
        match self {
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct UiSettings {
    pub sidebar_dock: HorizontalDock,
    pub sidebar_width_percent: u16,
    pub artwork_dock: HorizontalDock,
    pub artwork_width_percent: u16,
    pub file_bar_dock: VerticalDock,
    pub file_bar_height: u16,
    pub message_dock: VerticalDock,
    pub message_height: u16,
    pub status_dock: VerticalDock,
    pub status_height: u16,
    pub side_header_dock: VerticalDock,
    pub side_header_height: u16,
    pub search_dock: VerticalDock,
    pub search_height: u16,
    pub audio_dock: VerticalDock,
    pub audio_height: u16,
    pub gutter_dock: HorizontalDock,
    pub gutter_width: u16,
    pub horizontal_padding: u16,
    pub vertical_padding: u16,
    pub spectrum_height: u16,
    pub transport_height: u16,
    pub track_row_height: u16,
    pub playlist_row_height: u16,
    pub artwork_max_height: u16,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            sidebar_dock: HorizontalDock::Right,
            sidebar_width_percent: 30,
            artwork_dock: HorizontalDock::Left,
            artwork_width_percent: 48,
            file_bar_dock: VerticalDock::Top,
            file_bar_height: 1,
            message_dock: VerticalDock::Bottom,
            message_height: 1,
            status_dock: VerticalDock::Bottom,
            status_height: 1,
            side_header_dock: VerticalDock::Top,
            side_header_height: 3,
            search_dock: VerticalDock::Top,
            search_height: 3,
            audio_dock: VerticalDock::Bottom,
            audio_height: 4,
            gutter_dock: HorizontalDock::Left,
            gutter_width: 6,
            horizontal_padding: 3,
            vertical_padding: 1,
            spectrum_height: 3,
            transport_height: 3,
            track_row_height: 3,
            playlist_row_height: 2,
            artwork_max_height: 30,
        }
    }
}

impl UiSettings {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn normalize(&mut self) {
        self.sidebar_width_percent = self.sidebar_width_percent.clamp(15, 60);
        self.artwork_width_percent = self.artwork_width_percent.min(75);
        self.file_bar_height = self.file_bar_height.min(3);
        self.message_height = self.message_height.min(3);
        self.status_height = self.status_height.min(3);
        self.side_header_height = self.side_header_height.min(6);
        self.search_height = self.search_height.min(6);
        self.audio_height = self.audio_height.min(10);
        self.gutter_width = self.gutter_width.min(14);
        self.horizontal_padding = self.horizontal_padding.min(8);
        self.vertical_padding = self.vertical_padding.min(4);
        self.spectrum_height = self.spectrum_height.min(10);
        self.transport_height = self.transport_height.min(6);
        self.track_row_height = self.track_row_height.clamp(2, 6);
        self.playlist_row_height = self.playlist_row_height.clamp(1, 5);
        self.artwork_max_height = self.artwork_max_height.clamp(4, 50);
    }

    pub fn label(index: usize) -> &'static str {
        const LABELS: [&str; SETTING_COUNT] = [
            "Sidebar position",
            "Sidebar width",
            "Artwork position",
            "Artwork width",
            "File bar position",
            "File bar height",
            "Message position",
            "Message height",
            "Status position",
            "Status height",
            "Tabs position",
            "Tabs height",
            "Search position",
            "Search height",
            "Audio panel position",
            "Audio panel height",
            "Gutter position",
            "Gutter width",
            "Horizontal padding",
            "Vertical padding",
            "Spectrum height",
            "Transport height",
            "Track row height",
            "Playlist row height",
            "Artwork max height",
        ];
        LABELS.get(index).copied().unwrap_or("Unknown")
    }

    pub fn value(&self, index: usize) -> String {
        match index {
            0 => self.sidebar_dock.label().to_owned(),
            1 => format!("{}%", self.sidebar_width_percent),
            2 => self.artwork_dock.label().to_owned(),
            3 => format!("{}%", self.artwork_width_percent),
            4 => self.file_bar_dock.label().to_owned(),
            5 => size_label(self.file_bar_height),
            6 => self.message_dock.label().to_owned(),
            7 => size_label(self.message_height),
            8 => self.status_dock.label().to_owned(),
            9 => size_label(self.status_height),
            10 => self.side_header_dock.label().to_owned(),
            11 => size_label(self.side_header_height),
            12 => self.search_dock.label().to_owned(),
            13 => size_label(self.search_height),
            14 => self.audio_dock.label().to_owned(),
            15 => size_label(self.audio_height),
            16 => self.gutter_dock.label().to_owned(),
            17 => size_label(self.gutter_width),
            18 => self.horizontal_padding.to_string(),
            19 => self.vertical_padding.to_string(),
            20 => size_label(self.spectrum_height),
            21 => size_label(self.transport_height),
            22 => self.track_row_height.to_string(),
            23 => self.playlist_row_height.to_string(),
            24 => self.artwork_max_height.to_string(),
            _ => "—".to_owned(),
        }
    }

    pub fn adjust(&mut self, index: usize, direction: i16) {
        let increase = direction >= 0;
        match index {
            0 => self.sidebar_dock = self.sidebar_dock.toggled(),
            1 => adjust(&mut self.sidebar_width_percent, increase, 15, 60, 1),
            2 => self.artwork_dock = self.artwork_dock.toggled(),
            3 => adjust(&mut self.artwork_width_percent, increase, 0, 75, 1),
            4 => self.file_bar_dock = self.file_bar_dock.toggled(),
            5 => adjust(&mut self.file_bar_height, increase, 0, 3, 1),
            6 => self.message_dock = self.message_dock.toggled(),
            7 => adjust(&mut self.message_height, increase, 0, 3, 1),
            8 => self.status_dock = self.status_dock.toggled(),
            9 => adjust(&mut self.status_height, increase, 0, 3, 1),
            10 => self.side_header_dock = self.side_header_dock.toggled(),
            11 => adjust(&mut self.side_header_height, increase, 0, 6, 1),
            12 => self.search_dock = self.search_dock.toggled(),
            13 => adjust(&mut self.search_height, increase, 0, 6, 1),
            14 => self.audio_dock = self.audio_dock.toggled(),
            15 => adjust(&mut self.audio_height, increase, 0, 10, 1),
            16 => self.gutter_dock = self.gutter_dock.toggled(),
            17 => adjust(&mut self.gutter_width, increase, 0, 14, 1),
            18 => adjust(&mut self.horizontal_padding, increase, 0, 8, 1),
            19 => adjust(&mut self.vertical_padding, increase, 0, 4, 1),
            20 => adjust(&mut self.spectrum_height, increase, 0, 10, 1),
            21 => adjust(&mut self.transport_height, increase, 0, 6, 1),
            22 => adjust(&mut self.track_row_height, increase, 2, 6, 1),
            23 => adjust(&mut self.playlist_row_height, increase, 1, 5, 1),
            24 => adjust(&mut self.artwork_max_height, increase, 4, 50, 1),
            _ => {}
        }
    }
}

pub fn load() -> Result<UiSettings> {
    let path = settings_path()?;
    match fs::read(&path) {
        Ok(contents) => {
            let mut settings: UiSettings = serde_json::from_slice(&contents)
                .with_context(|| format!("не удалось разобрать {}", path.display()))?;
            settings.normalize();
            Ok(settings)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(UiSettings::default()),
        Err(error) => {
            Err(error).with_context(|| format!("не удалось прочитать {}", path.display()))
        }
    }
}

pub fn save(settings: &UiSettings) -> Result<()> {
    save_to(&settings_path()?, settings)
}

fn save_to(path: &Path, settings: &UiSettings) -> Result<()> {
    let parent = path.parent().context("некорректный путь настроек")?;
    fs::create_dir_all(parent)?;
    let temporary = path.with_extension("json.tmp");
    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(&temporary)?;
    file.write_all(&serde_json::to_vec_pretty(settings)?)?;
    file.flush()?;
    fs::rename(temporary, path)?;
    Ok(())
}

fn settings_path() -> Result<PathBuf> {
    let config_home = env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .context("не удалось определить каталог конфигурации")?;
    Ok(config_home.join("tplayer").join("settings.json"))
}

fn adjust(value: &mut u16, increase: bool, minimum: u16, maximum: u16, step: u16) {
    *value = if increase {
        value.saturating_add(step).min(maximum)
    } else {
        value.saturating_sub(step).max(minimum)
    };
}

fn size_label(value: u16) -> String {
    if value == 0 {
        "hidden".to_owned()
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn settings_round_trip() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let directory = env::temp_dir().join(format!("tplayer-settings-{unique}"));
        let path = directory.join("settings.json");
        let mut settings = UiSettings::default();
        settings.sidebar_dock = HorizontalDock::Left;
        settings.sidebar_width_percent = 42;
        settings.artwork_width_percent = 0;

        save_to(&path, &settings).expect("save settings");
        let loaded: UiSettings =
            serde_json::from_slice(&fs::read(&path).expect("read settings")).expect("parse");
        assert_eq!(loaded, settings);

        fs::remove_dir_all(directory).expect("remove test settings");
    }

    #[test]
    fn values_are_clamped_and_zero_hides_elements() {
        let mut settings = UiSettings::default();
        for _ in 0..20 {
            settings.adjust(5, -1);
        }
        assert_eq!(settings.file_bar_height, 0);
        assert_eq!(settings.value(5), "hidden");
        for _ in 0..100 {
            settings.adjust(1, 1);
        }
        assert_eq!(settings.sidebar_width_percent, 60);
    }
}
