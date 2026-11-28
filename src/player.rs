use std::{
    path::PathBuf,
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, WriteHalf},
    net::UnixStream,
    process::{Child, Command},
    sync::mpsc::UnboundedSender,
    task::JoinHandle,
    time::{sleep, timeout},
};

use crate::events::{AppEvent, PlayerEvent};

pub struct MpvController {
    writer: WriteHalf<UnixStream>,
    child: Child,
    socket_path: PathBuf,
    audio_source: String,
    reader_task: JoinHandle<()>,
}

impl MpvController {
    pub async fn start(events: UnboundedSender<AppEvent>) -> Result<Self> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let socket_path = runtime_dir.join(format!("tplayer-{}-{nonce}.sock", std::process::id()));
        let audio_source = format!("tplayer-{}-{nonce}", std::process::id());
        let _ = fs::remove_file(&socket_path).await;

        let mut child = Command::new("mpv")
            .args([
                "--idle=yes",
                "--no-terminal",
                "--no-video",
                "--audio-display=no",
                "--force-window=no",
                "--ao=pipewire",
                "--ytdl=yes",
                "--ytdl-format=bestaudio/best",
                "--cache=yes",
                "--cache-secs=20",
                "--network-timeout=15",
                "--volume=70",
            ])
            .arg(format!("--audio-client-name={audio_source}"))
            .arg(format!("--input-ipc-server={}", socket_path.display()))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .context("Не найден mpv. Переустановите Tplayer или установите mpv")?;

        let stream = {
            let mut connected = None;
            let mut last_error = None;
            for _ in 0..60 {
                if let Some(status) = child.try_wait().context("Не удалось проверить mpv")?
                {
                    bail!("mpv завершился сразу после запуска: {status}");
                }
                match UnixStream::connect(&socket_path).await {
                    Ok(stream) => {
                        connected = Some(stream);
                        break;
                    }
                    Err(error) => last_error = Some(error),
                }
                sleep(Duration::from_millis(50)).await;
            }
            connected.with_context(|| format!("Не удалось подключиться к mpv: {last_error:?}"))?
        };

        let (reader, writer) = tokio::io::split(stream);
        let reader_task = tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(message) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let event = match message.get("event").and_then(Value::as_str) {
                    Some("property-change") => {
                        let Some(name) = message.get("name").and_then(Value::as_str) else {
                            continue;
                        };
                        PlayerEvent::PropertyChanged {
                            name: name.to_owned(),
                            value: message.get("data").cloned().unwrap_or(Value::Null),
                        }
                    }
                    Some("file-loaded") => PlayerEvent::FileLoaded,
                    Some("playback-restart") => PlayerEvent::PlaybackRestarted,
                    Some("end-file") => PlayerEvent::EndFile {
                        reason: message
                            .get("reason")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        error: message
                            .get("file_error")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    },
                    _ => continue,
                };
                if events.send(AppEvent::Player(event)).is_err() {
                    return;
                }
            }
            let _ = events.send(AppEvent::Player(PlayerEvent::Disconnected));
        });

        let mut controller = Self {
            writer,
            child,
            socket_path,
            audio_source,
            reader_task,
        };
        for (id, property) in [
            "time-pos",
            "duration",
            "volume",
            "pause",
            "idle-active",
            "media-title",
        ]
        .into_iter()
        .enumerate()
        {
            controller
                .send(json!(["observe_property", id + 1, property]))
                .await?;
        }
        Ok(controller)
    }

    pub async fn load(&mut self, url: &str) -> Result<()> {
        self.send(json!(["loadfile", url, "replace"])).await
    }

    pub fn visualizer_source(&self) -> &str {
        &self.audio_source
    }

    pub async fn toggle_pause(&mut self) -> Result<()> {
        self.send(json!(["cycle", "pause"])).await
    }

    pub async fn seek(&mut self, seconds: f64) -> Result<()> {
        self.send(json!(["seek", seconds, "relative+exact"])).await
    }

    pub async fn seek_to(&mut self, seconds: f64) -> Result<()> {
        self.send(json!(["seek", seconds.max(0.0), "absolute+exact"]))
            .await
    }

    pub async fn set_volume(&mut self, volume: f64) -> Result<()> {
        self.send(json!(["set_property", "volume", volume.clamp(0.0, 100.0)]))
            .await
    }

    pub async fn stop(&mut self) -> Result<()> {
        self.send(json!(["stop"])).await
    }

    pub async fn shutdown(mut self) {
        let _ = self.send(json!(["quit"])).await;
        if timeout(Duration::from_millis(1_500), self.child.wait())
            .await
            .is_err()
        {
            let _ = self.child.kill().await;
        }
        self.reader_task.abort();
        let _ = self.reader_task.await;
        let _ = fs::remove_file(&self.socket_path).await;
    }

    async fn send(&mut self, command: Value) -> Result<()> {
        let payload = serde_json::to_vec(&json!({ "command": command }))?;
        self.writer
            .write_all(&payload)
            .await
            .context("Соединение с mpv потеряно")?;
        self.writer
            .write_all(b"\n")
            .await
            .context("Соединение с mpv потеряно")?;
        self.writer.flush().await?;
        Ok(())
    }
}
