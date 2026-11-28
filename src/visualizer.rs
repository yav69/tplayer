use std::{
    path::PathBuf,
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{bail, Context, Result};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::{Child, Command},
    sync::mpsc::UnboundedSender,
    task::JoinHandle,
    time::{sleep, timeout},
};

use crate::events::AppEvent;

pub const CAVA_MAX_VALUE: u16 = 1_000;

pub struct CavaVisualizer {
    child: Child,
    config_path: PathBuf,
    reader_task: JoinHandle<()>,
    stderr_task: JoinHandle<()>,
}

impl CavaVisualizer {
    pub async fn start(events: UnboundedSender<AppEvent>, player_source: &str) -> Result<Self> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let config_path =
            runtime_dir.join(format!("tplayer-cava-{}-{nonce}.conf", std::process::id()));
        fs::write(&config_path, cava_config(player_source))
            .await
            .context("Не удалось создать конфигурацию cava")?;

        let mut child = Command::new("cava")
            .arg("-p")
            .arg(&config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .context("Не найден cava. Переустановите Tplayer или установите cava")?;

        sleep(Duration::from_millis(150)).await;
        if let Some(status) = child.try_wait().context("Не удалось проверить cava")?
        {
            let mut details = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut details).await;
            }
            let _ = fs::remove_file(&config_path).await;
            let message = details
                .lines()
                .next_back()
                .unwrap_or("проверьте аудиосервер PipeWire/PulseAudio");
            bail!("cava завершился при запуске ({status}): {message}");
        }

        let stdout = child.stdout.take().context("cava не открыл stdout")?;
        let stderr = child.stderr.take().context("cava не открыл stderr")?;
        let reader_events = events.clone();
        let reader_task = tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let values = parse_cava_frame(&line);
                if !values.is_empty() && reader_events.send(AppEvent::Spectrum(values)).is_err() {
                    return;
                }
            }
            let _ = reader_events.send(AppEvent::VisualizerStopped);
        });
        let stderr_task = tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut sink = Vec::new();
            let _ = reader.read_to_end(&mut sink).await;
        });

        Ok(Self {
            child,
            config_path,
            reader_task,
            stderr_task,
        })
    }

    pub async fn shutdown(mut self) {
        // Stop the readers first so an intentional shutdown cannot enqueue a
        // stale VisualizerStopped event after a replacement CAVA has started.
        self.reader_task.abort();
        self.stderr_task.abort();
        let _ = self.reader_task.await;
        let _ = self.stderr_task.await;
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.start_kill();
            let _ = timeout(Duration::from_secs(1), self.child.wait()).await;
        }
        let _ = fs::remove_file(&self.config_path).await;
    }
}

fn cava_config(player_source: &str) -> String {
    let input_method = std::env::var("TPLAYER_CAVA_METHOD")
        .or_else(|_| std::env::var("SOUNDCLOUD_TUI_CAVA_METHOD"))
        .unwrap_or_else(|_| "pipewire".to_owned());
    let input_source = std::env::var("TPLAYER_CAVA_SOURCE")
        .or_else(|_| std::env::var("SOUNDCLOUD_TUI_CAVA_SOURCE"))
        .unwrap_or_else(|_| player_source.to_owned());
    let input_method = safe_config_value(&input_method, "pipewire");
    let input_source = safe_config_value(&input_source, player_source);

    format!(
        "[general]\n\
         framerate = 30\n\
         autosens = 1\n\
         bars = 128\n\
         lower_cutoff_freq = 50\n\
         higher_cutoff_freq = 12000\n\
         sleep_timer = 0\n\
         \n\
         [input]\n\
         method = {input_method}\n\
         source = {input_source}\n\
         active = 1\n\
         remix = 1\n\
         virtual = 1\n\
         \n\
         [output]\n\
         method = raw\n\
         channels = mono\n\
         mono_option = average\n\
         raw_target = /dev/stdout\n\
         data_format = ascii\n\
         ascii_max_range = {CAVA_MAX_VALUE}\n\
         bar_delimiter = 59\n\
         frame_delimiter = 10\n\
         \n\
         [smoothing]\n\
         monstercat = 1\n\
         waves = 0\n\
         noise_reduction = 65\n"
    )
}

fn safe_config_value<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        fallback
    } else {
        value
    }
}

pub fn parse_cava_frame(line: &str) -> Vec<u16> {
    line.split(|character: char| !character.is_ascii_digit())
        .filter(|value| !value.is_empty())
        .filter_map(|value| value.parse::<u16>().ok())
        .map(|value| value.min(CAVA_MAX_VALUE))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_frames_are_parsed_and_clamped() {
        assert_eq!(
            parse_cava_frame("0;15;999;1200;\n"),
            vec![0, 15, 999, 1_000]
        );
    }

    #[test]
    fn config_uses_raw_ascii_output() {
        let config = cava_config("tplayer-test");
        assert!(config.contains("method = raw"));
        assert!(config.contains("data_format = ascii"));
        assert!(config.contains("channels = mono"));
        assert!(config.contains("raw_target = /dev/stdout"));
        assert!(config.contains("method = pipewire"));
        assert!(config.contains("source = tplayer-test"));
    }
}
