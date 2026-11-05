use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::media::image_input;
use super::{ToolCallContext, ToolRegistry};

impl ToolRegistry {
    pub(super) async fn video_analyze(
        &self,
        arguments: &Value,
        context: &ToolCallContext,
    ) -> Result<Value, String> {
        let path = arguments
            .get("path")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let url = arguments
            .get("url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if path.is_some() == url.is_some() {
            return Err("provide exactly one of path or url".into());
        }
        let max_frames = arguments
            .get("max_frames")
            .and_then(Value::as_u64)
            .unwrap_or(6)
            .clamp(1, 8) as usize;
        let prompt = arguments
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("Describe what is happening, including people, objects, text, scene changes and any notable events.")
            .chars()
            .take(4_000)
            .collect::<String>();
        let scope = context.executor_scope();
        let mut cleanup: Vec<String> = Vec::new();
        let video_path = if let Some(path) = path {
            path.to_string()
        } else {
            let (mime, data) = self
                .fetch_media(url.unwrap_or_default(), 64 * 1024 * 1024, true)
                .await?;
            let extension = match mime.as_str() {
                "video/webm" => "webm",
                "video/quicktime" => "mov",
                "video/x-matroska" => "mkv",
                _ => "mp4",
            };
            let name = format!(".wency-media/{}.{extension}", uuid::Uuid::new_v4().simple());
            self.context
                .executor
                .write_base64(&scope, &name, &STANDARD.encode(&data))
                .await?;
            cleanup.push(name.clone());
            name
        };
        // Canonicalize through the executor guard before handing the path to
        // ffmpeg. Shell quoting alone does not stop `../`, symlinks to another
        // tenant, or an `http://` input that ffmpeg would treat as a URL.
        let video_path = match self
            .context
            .executor
            .resolve_path(&scope, &video_path, true)
            .await
        {
            Ok(path) => path,
            Err(error) => {
                self.cleanup_media(&scope, &cleanup).await;
                return Err(error);
            }
        };
        let probe = self
            .context
            .executor
            .exec(
                &scope,
                &format!(
                    "ffprobe -protocol_whitelist file -v error -show_entries format=duration,size -of json -- {}",
                    Self::shell_quote(&video_path)
                ),
                None,
                60,
            )
            .await
            .map_err(|error| format!("ffprobe failed: {error}"))?;
        if probe.get("exit_code").and_then(Value::as_i64) != Some(0) {
            self.cleanup_media(&scope, &cleanup).await;
            return Err(format!(
                "ffprobe failed: {}",
                probe
                    .get("stderr")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
            ));
        }
        let metadata: Value = probe
            .get("stdout")
            .and_then(Value::as_str)
            .and_then(|value| serde_json::from_str(value).ok())
            .unwrap_or_else(|| json!({}));
        let duration: f64 = metadata
            .get("format")
            .and_then(|format| format.get("duration"))
            .and_then(Value::as_str)
            .and_then(|value| value.parse().ok())
            .unwrap_or(0.0);
        let directory = format!(".wency-frames/{}", uuid::Uuid::new_v4().simple());
        let fps = if duration > 0.0 {
            (max_frames as f64 / duration).clamp(0.05, 1.0)
        } else {
            0.5
        };
        let command = format!(
            "mkdir -p {dir} && ffmpeg -protocol_whitelist file -v error -y -i {video} -vf {filter} -frames:v {frames} {dir}/frame-%02d.jpg",
            dir = Self::shell_quote(&directory),
            video = Self::shell_quote(&video_path),
            filter = Self::shell_quote(&format!("fps={fps:.4}")),
            frames = max_frames,
        );
        let extracted = self
            .context
            .executor
            .exec(&scope, &command, None, 180)
            .await
            .map_err(|error| format!("ffmpeg failed: {error}"))?;
        cleanup.push(directory.clone());
        if extracted.get("exit_code").and_then(Value::as_i64) != Some(0) {
            self.cleanup_media(&scope, &cleanup).await;
            return Err(format!(
                "ffmpeg failed: {}",
                extracted
                    .get("stderr")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
            ));
        }
        let frames = match self
            .context
            .executor
            .glob(&scope, &format!("{directory}/*.jpg"), ".", 20)
            .await
        {
            Ok(frames) => frames,
            Err(error) => {
                self.cleanup_media(&scope, &cleanup).await;
                return Err(error);
            }
        };
        let mut paths: Vec<String> = frames
            .get("matches")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        paths.sort();
        paths.truncate(max_frames);
        let mut analyses = Vec::new();
        for (index, frame) in paths.iter().enumerate() {
            let image = self
                .context
                .executor
                .read_image(&scope, frame)
                .await
                .ok()
                .and_then(|value| {
                    let mime = value.get("mime").and_then(Value::as_str)?.to_string();
                    let encoded = value.get("data_base64").and_then(Value::as_str)?;
                    let data = STANDARD.decode(encoded).ok()?;
                    Some(image_input(mime, data))
                });
            let Some(image) = image else {
                continue;
            };
            let timestamp = if duration > 0.0 {
                duration * (index as f64 + 0.5) / paths.len().max(1) as f64
            } else {
                0.0
            };
            let frame_prompt = format!(
                "This is frame {} of {} sampled at about {:.1}s from a video. {}",
                index + 1,
                paths.len(),
                timestamp,
                prompt
            );
            if let Ok(analysis) = self.analyze_image(context, image, &frame_prompt).await {
                analyses.push(json!({
                    "timestamp_seconds": (timestamp * 10.0).round() / 10.0,
                    "analysis": analysis,
                }));
            }
        }
        let _ = self.cleanup_media(&scope, &cleanup).await;
        Ok(json!({
            "video": video_path,
            "duration_seconds": duration,
            "size_bytes": metadata.get("format").and_then(|format| format.get("size")).cloned().unwrap_or(Value::Null),
            "frames_analyzed": analyses.len(),
            "frames": analyses,
        }))
    }

    /// Remove temporary media paths even when a later ffmpeg/vision step
    /// fails, so a rejected download cannot accumulate in the workspace.
    async fn cleanup_media(&self, scope: &str, paths: &[String]) {
        if paths.is_empty() {
            return;
        }
        let quoted = paths
            .iter()
            .map(|path| Self::shell_quote(path))
            .collect::<Vec<_>>()
            .join(" ");
        let _ = self
            .context
            .executor
            .exec(scope, &format!("rm -rf -- {quoted}"), None, 30)
            .await;
    }
}
