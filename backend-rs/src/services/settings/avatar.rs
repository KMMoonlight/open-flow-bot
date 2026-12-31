use std::io::Cursor;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use png::{BitDepth, ColorType, Decoder, Encoder, Limits};
use sqlx::{SqliteConnection, SqlitePool};

use crate::error::{ApiError, ApiResult};

const SIDE: u32 = 128;

fn invalid() -> ApiError {
    ApiError::BadRequest("请重新选择图片，上传 128 × 128 的 PNG 头像".into())
}

pub fn decode(value: &str) -> ApiResult<Vec<u8>> {
    let input = value
        .strip_prefix("data:image/png;base64,")
        .ok_or_else(invalid)?;
    if input.len() > 100 * 1024 {
        return Err(invalid());
    }
    let bytes = STANDARD.decode(input).map_err(|_| invalid())?;
    let mut decoder = Decoder::new(Cursor::new(bytes));
    decoder.set_limits(Limits { bytes: 1024 * 1024 });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(|_| invalid())?;
    let info = reader.info();
    if info.width != SIDE
        || info.height != SIDE
        || info.bit_depth != BitDepth::Eight
        || !matches!(info.color_type, ColorType::Rgb | ColorType::Rgba)
        || info.animation_control.is_some()
    {
        return Err(invalid());
    }
    let mut pixels = vec![0; reader.output_buffer_size().ok_or_else(invalid)?];
    let frame = reader.next_frame(&mut pixels).map_err(|_| invalid())?;
    reader.finish().map_err(|_| invalid())?;
    let mut output = Vec::new();
    let mut encoder = Encoder::new(&mut output, SIDE, SIDE);
    encoder.set_color(frame.color_type);
    encoder.set_depth(BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header().map_err(ApiError::internal)?;
    writer
        .write_image_data(&pixels)
        .map_err(ApiError::internal)?;
    writer.finish().map_err(ApiError::internal)?;
    Ok(output)
}

pub async fn replace(
    db: &mut SqliteConnection,
    user: &str,
    id: &str,
    image: Option<&[u8]>,
) -> Result<(), sqlx::Error> {
    if let Some(image) = image {
        sqlx::query(
            "INSERT INTO user_avatars (user_id,id,image) VALUES (?,?,?)
             ON CONFLICT(user_id) DO UPDATE SET id=excluded.id,image=excluded.image",
        )
        .bind(user)
        .bind(id)
        .bind(image)
        .execute(db)
        .await?;
    } else {
        sqlx::query("DELETE FROM user_avatars WHERE user_id=?")
            .bind(user)
            .execute(db)
            .await?;
    }
    Ok(())
}

pub async fn read(db: &SqlitePool, viewer: &str, id: &str) -> ApiResult<Vec<u8>> {
    sqlx::query_scalar(
        "SELECT a.image FROM user_avatars a JOIN users u ON u.id=a.user_id
         WHERE a.id=?1 AND u.disabled_at IS NULL AND (a.user_id=?2 OR EXISTS (
            SELECT 1 FROM bot_teams t WHERE t.chat_id IS NULL
            AND (t.user_id=?2 OR EXISTS (
                SELECT 1 FROM team_people WHERE team_id=t.id AND user_id=?2 AND status='active'
            ))
            AND (t.user_id=a.user_id OR EXISTS (
                SELECT 1 FROM team_people WHERE team_id=t.id AND user_id=a.user_id AND status='active'
            ))
         ))",
    )
    .bind(id)
    .bind(viewer)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| ApiError::NotFound("找不到头像，请刷新后重试".into()))
}
