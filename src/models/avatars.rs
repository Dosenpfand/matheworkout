//! Profile pictures. Only the user, their teachers and admins get to see them.
use std::{
    io::Cursor,
    sync::{Mutex, PoisonError},
};

use chrono::Utc;
use image::{
    codecs::jpeg::JpegEncoder, imageops::FilterType, DynamicImage, ImageDecoder, ImageReader,
    Limits, Pixel, Rgb, RgbImage,
};
use loco_rs::prelude::*;
use sea_orm::{sea_query::OnConflict, TransactionTrait};

pub use super::_entities::avatars::{ActiveModel, Column, Entity, Model};
use super::users;

const SIZE: u32 = 256;
const JPEG_QUALITY: u8 = 85;
const MAX_SIDE: u32 = 12_000;
const MAX_MEMORY: u64 = 256 * 1024 * 1024;
/// Large photos take a lot of memory while they are read.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

impl ActiveModelBehavior for ActiveModel {}

/// A small square JPEG of any JPEG, PNG or WebP. Encoding it anew drops what
/// phones store with a photo, such as the place. Nothing when it is unreadable.
#[must_use]
pub fn shrink(file: &[u8]) -> Option<Vec<u8>> {
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    let mut reader = ImageReader::new(Cursor::new(file))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let image = image
        .resize_to_fill(SIZE, SIZE, FilterType::Triangle)
        .into_rgba8();
    // JPEG has no transparency.
    let mut flat = RgbImage::from_pixel(SIZE, SIZE, Rgb([255; 3]));
    for (to, from) in flat.pixels_mut().zip(image.pixels()) {
        let mut pixel = to.to_rgba();
        pixel.blend(from);
        *to = pixel.to_rgb();
    }
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, JPEG_QUALITY)
        .encode_image(&flat)
        .ok()?;
    Some(jpeg)
}

impl Model {
    /// Stores or replaces the picture of a user.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn store(
        db: &DatabaseConnection,
        user: users::Model,
        image: Vec<u8>,
    ) -> ModelResult<()> {
        let txn = db.begin().await?;
        let avatar = ActiveModel {
            user_id: ActiveValue::set(user.id),
            image: ActiveValue::set(image),
            ..Default::default()
        };
        Entity::insert(avatar)
            .on_conflict(
                OnConflict::column(Column::UserId)
                    .update_column(Column::Image)
                    .to_owned(),
            )
            .exec_without_returning(&txn)
            .await?;
        let mut user = user.into_active_model();
        user.avatar_at = ActiveValue::set(Some(Utc::now().into()));
        user.update(&txn).await?;
        txn.commit().await?;
        Ok(())
    }

    /// # Errors
    /// When a query fails.
    pub async fn remove(db: &DatabaseConnection, user: users::Model) -> ModelResult<()> {
        let txn = db.begin().await?;
        Entity::delete_many()
            .filter(Column::UserId.eq(user.id))
            .exec(&txn)
            .await?;
        let mut user = user.into_active_model();
        user.avatar_at = ActiveValue::set(None);
        user.update(&txn).await?;
        txn.commit().await?;
        Ok(())
    }

    /// The picture of a user, if there is one and `viewer` may see it.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn find_visible(
        db: &DatabaseConnection,
        viewer: &users::Model,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        let sql = "
            SELECT * FROM avatars
            WHERE user_id = $1 AND ($1 = $2 OR $3 OR EXISTS (
                SELECT FROM group_members m JOIN learning_groups g ON g.id = m.learning_group_id
                WHERE m.user_id = $1 AND g.user_id = $2))";
        let values = [user_id.into(), viewer.id.into(), viewer.is_admin().into()];
        Ok(super::select(db, sql, values).await?.into_iter().next())
    }
}

#[cfg(test)]
mod tests {
    use image::{ImageFormat, Rgba, RgbaImage};

    use super::*;

    fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        RgbaImage::from_pixel(width, height, Rgba(color))
            .write_to(&mut file, ImageFormat::Png)
            .unwrap();
        file.into_inner()
    }

    #[test]
    fn pictures_become_small_squares() {
        for (width, height) in [(600, 300), (40, 90)] {
            let small = shrink(&png(width, height, [0, 0, 0, 0])).unwrap();
            let small = image::load_from_memory_with_format(&small, ImageFormat::Jpeg).unwrap();
            assert_eq!((small.width(), small.height()), (SIZE, SIZE));
            // Transparent parts turn white.
            assert!(small.to_rgb8().get_pixel(9, 9).0.iter().all(|c| *c > 250));
        }
    }

    #[test]
    fn other_files_are_refused() {
        assert!(shrink(b"").is_none());
        assert!(shrink(b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>").is_none());
        let mut broken = png(50, 50, [9; 4]);
        broken.truncate(60);
        assert!(shrink(&broken).is_none());
        assert!(shrink(&png(MAX_SIDE + 1, 1, [9; 4])).is_none());
    }
}
