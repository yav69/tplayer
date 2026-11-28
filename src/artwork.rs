use std::{process::Stdio, time::Duration};

use ansi_to_tui::IntoText as _;
use anyhow::{bail, Context, Result};
use image::{codecs::png::PngEncoder, ExtendedColorType, ImageEncoder};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

use crate::model::{Artwork, RenderedArtwork};

pub async fn render_with_chafa(
    artwork: &Artwork,
    width: u16,
    height: u16,
) -> Result<RenderedArtwork> {
    let width = width.max(1);
    let height = height.max(1);
    let png = encode_png(artwork)?;
    let mut child = Command::new("chafa")
        .args([
            "--format=symbols",
            "--colors=256",
            "--color-space=din99d",
            "--dither=diffusion",
            "--dither-grain=1x1",
            "--symbols=all-wide",
            "--work=4",
            "--optimize=0",
            "--relative=off",
            "--polite=on",
            "--animate=off",
            "--scale=max",
            "--align=top,left",
        ])
        .arg(format!("--size={width}x{height}"))
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("Не найден chafa. Переустановите Tplayer или установите chafa")?;

    let mut stdin = child.stdin.take().context("chafa не открыл stdin")?;
    stdin
        .write_all(&png)
        .await
        .context("Не удалось передать обложку в chafa")?;
    stdin.shutdown().await.ok();
    drop(stdin);

    let output = timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .context("chafa не отрисовал обложку вовремя")?
        .context("Не удалось дождаться chafa")?;
    if !output.status.success() {
        let details = String::from_utf8_lossy(&output.stderr);
        bail!(
            "Ошибка chafa: {}",
            details.lines().next_back().unwrap_or("неизвестная ошибка")
        );
    }
    let mut text = output
        .stdout
        .into_text()
        .context("Не удалось разобрать ANSI-вывод chafa")?;
    if text.lines.last().is_some_and(|line| {
        line.spans
            .iter()
            .all(|span| span.content.as_ref().is_empty())
    }) {
        text.lines.pop();
    }
    if text.lines.is_empty() {
        bail!("chafa вернул пустую обложку");
    }

    Ok(RenderedArtwork {
        width,
        height,
        text,
    })
}

fn encode_png(artwork: &Artwork) -> Result<Vec<u8>> {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            &artwork.rgb_bytes(),
            artwork.width,
            artwork.height,
            ExtendedColorType::Rgb8,
        )
        .context("Не удалось подготовить обложку для chafa")?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_is_encoded_as_png() {
        let artwork = Artwork::from_rgb(1, 1, vec![10, 20, 30]).expect("artwork");
        let png = encode_png(&artwork).expect("png");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }

    #[tokio::test]
    #[ignore = "requires chafa"]
    async fn chafa_output_is_parsed_for_ratatui() {
        let artwork = Artwork::from_rgb(2, 2, vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0])
            .expect("artwork");
        let rendered = render_with_chafa(&artwork, 12, 6)
            .await
            .expect("chafa render");
        assert_eq!((rendered.width, rendered.height), (12, 6));
        assert!(!rendered.text.lines.is_empty());
        assert!(rendered.text.lines.iter().any(|line| {
            line.spans.iter().any(|span| {
                matches!(
                    span.style.fg.or(span.style.bg),
                    Some(ratatui::style::Color::Indexed(_))
                )
            })
        }));
    }
}
