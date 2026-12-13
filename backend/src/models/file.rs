use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};

/// Owner of community files, which belong to no user (e.g. the community logo).
pub const COMMUNITY_OWNER: i64 = -1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "file_status", rename_all = "SCREAMING_SNAKE_CASE")]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FileStatus {
    /// Issued an upload target; the bytes haven't been verified yet.
    Pending,
    Ready,
}

/// An uploaded file (docs/STORAGE.md).
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct File {
    pub owner_id: i64,
    pub id: String,
    pub backend: String,
    pub key: String,
    pub name: String,
    pub content_type: String,
    pub size: i64,
    /// The provider's ETag when it was verified. Recorded for auditing; not used yet.
    #[allow(dead_code)]
    pub e_tag: Option<String>,
    pub status: FileStatus,
    pub uploaded_by: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    /// The forum post it's attached to.
    pub forum_post_id: Option<i64>,
    /// The support message it's attached to. Such files are only served to the ticket's
    /// creator (not for internal notes) and the Support Team.
    pub support_message_id: Option<i64>,
    /// The private message it's attached to. Such files are only served to the message's
    /// author, its recipient and staff with Admin Access and User Management.
    pub private_message_id: Option<i64>,
}

impl File {
    /// Whether it's attached to a forum post, support message or private message.
    pub fn is_attached(&self) -> bool {
        self.forum_post_id.is_some() || self.support_message_id.is_some() || self.private_message_id.is_some()
    }
}

/// A file attached to a forum post, support message or private message, as clients see it. Its URL is
/// `/file/{owner_id}/{id}`.
#[derive(Clone, Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Attachment {
    pub owner_id: i64,
    pub id: String,
    pub name: String,
    pub content_type: String,
    pub size: i64,
}

/// What a file can be attached to.
#[derive(Clone, Copy, Debug)]
pub enum AttachTo {
    ForumPost(i64),
    SupportMessage(i64),
    PrivateMessage(i64),
}

/// SQL matching files that aren't attached to anything.
macro_rules! unattached {
    () => {
        "forum_post_id IS NULL AND support_message_id IS NULL AND private_message_id IS NULL"
    };
}

/// The `File::attach` query setting `$column`.
macro_rules! attach_sql {
    ($column:literal) => {
        concat!(
            "UPDATE files SET ", $column, " = $1
             WHERE owner_id = $2 AND id = ANY($3) AND status = 'READY' AND ", unattached!(), "
             RETURNING owner_id, id, name, content_type, size"
        )
    };
}

/// A JSON array of the files whose `$column` is `$id` (an SQL expression), oldest first;
/// decoded as `Json<Vec<Attachment>>`. A macro so queries stay `&'static str`.
macro_rules! attachments_json {
    ($column:literal, $id:expr) => {
        concat!(
            "COALESCE((SELECT json_agg(json_build_object(
                 'owner_id', f.owner_id, 'id', f.id, 'name', f.name,
                 'content_type', f.content_type, 'size', f.size) ORDER BY f.created_at, f.id)
               FROM files f WHERE f.", $column, " = ", $id, "), '[]'::json)"
        )
    };
}
pub(crate) use attachments_json;

/// A file about to be uploaded. Already validated (see `routes::files`).
pub struct NewFile<'a> {
    pub owner_id: i64,
    pub id: &'a str,
    pub backend: &'a str,
    pub key: &'a str,
    pub name: &'a str,
    pub content_type: &'a str,
    pub size: i64,
    pub uploaded_by: i64,
}

/// What [`File::create_within_quota`] did.
#[allow(clippy::large_enum_variant, reason = "returned once and matched at once")]
pub enum Quota {
    Created(File),
    /// Nothing was created: the owner already holds this many bytes in unattached files.
    Exceeded { held: i64 },
    /// Nothing was created: the uploader started `burst` uploads within the window already,
    /// the oldest of them at `oldest`.
    RateLimited { oldest: Option<DateTime<Utc>> },
}

/// At most `burst` uploads by one user in any `window_secs` seconds.
#[derive(Clone, Copy)]
pub struct UploadRate {
    pub burst: i64,
    pub window_secs: f64,
}

/// A deleted S3 file whose keys are cleared once its upload URL has expired (see
/// `file_deletions`).
#[derive(Debug, sqlx::FromRow)]
pub struct Deleted {
    pub owner_id: i64,
    pub id: String,
    pub backend: String,
    pub key: String,
}

/// `$sql` followed by the file columns, then `$rest`.
macro_rules! with_columns {
    ($sql:literal $(, $rest:literal)?) => {
        concat!(
            $sql,
            " owner_id, id, backend, key, name, content_type, size, e_tag, status,
              uploaded_by, created_at, completed_at, forum_post_id, support_message_id,
              private_message_id"
            $(, $rest)?
        )
    };
}

impl File {
    /// Object key of file `id` in `owner_id`'s folder.
    pub fn key_for(owner_id: i64, id: &str) -> String {
        format!("files/{owner_id}/{id}")
    }

    pub async fn create(db: &PgPool, new: &NewFile<'_>) -> Result<Self, sqlx::Error> {
        insert(&mut *db.acquire().await?, new).await
    }

    /// Like [`File::create`], unless that would leave the owner with more than `quota` bytes
    /// in files that aren't attached to anything (pending uploads included), or the uploader
    /// is over `rate`. Uploads to one folder are counted one at a time, so racing uploads
    /// can't overshoot the quota or the rate limit together (a user uploads to their own
    /// folder).
    pub async fn create_within_quota(
        db: &PgPool,
        new: &NewFile<'_>,
        quota: i64,
        rate: Option<UploadRate>,
    ) -> Result<Quota, sqlx::Error> {
        let mut tx = db.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('file-quota:' || $1::TEXT, 0))")
            .bind(new.owner_id)
            .execute(&mut *tx)
            .await?;
        if let Some(rate) = rate {
            let (count, oldest) = Self::recent_uploads_by(&mut tx, new.uploaded_by, rate.window_secs).await?;
            if count >= rate.burst {
                return Ok(Quota::RateLimited { oldest });
            }
        }
        let held: i64 = sqlx::query_scalar(concat!(
            "SELECT COALESCE(sum(size), 0)::BIGINT FROM files WHERE owner_id = $1 AND ", unattached!()
        ))
        .bind(new.owner_id)
        .fetch_one(&mut *tx)
        .await?;
        if held + new.size > quota {
            return Ok(Quota::Exceeded { held });
        }
        let file = insert(&mut tx, new).await?;
        tx.commit().await?;
        Ok(Quota::Created(file))
    }

    pub async fn get(db: &PgPool, owner_id: i64, id: &str) -> Result<Option<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!("SELECT", " FROM files WHERE owner_id = $1 AND id = $2"))
            .bind(owner_id)
            .bind(id)
            .fetch_optional(db)
            .await
    }

    /// How many uploads `user_id` started in the last `seconds`, and when the oldest of
    /// them started; for the rate limit. Uploads deleted since still count (as far as
    /// `file_deletions` remembers them), so deleting uploads doesn't make room for more.
    pub async fn recent_uploads_by(
        conn: &mut PgConnection,
        user_id: i64,
        seconds: f64,
    ) -> Result<(i64, Option<DateTime<Utc>>), sqlx::Error> {
        sqlx::query_as(
            "SELECT count(*), min(created_at) FROM (
                 SELECT created_at FROM files
                  WHERE uploaded_by = $1 AND created_at > now() - make_interval(secs => $2)
                 UNION ALL
                 SELECT created_at FROM file_deletions
                  WHERE uploaded_by = $1 AND created_at > now() - make_interval(secs => $2)
             ) uploads",
        )
        .bind(user_id)
        .bind(seconds)
        .fetch_one(conn)
        .await
    }

    /// Whether every one of `ids` is a ready file in `owner_id`'s folder that isn't
    /// attached to anything yet.
    pub async fn attachable(db: &PgPool, owner_id: i64, ids: &[String]) -> Result<bool, sqlx::Error> {
        if ids.is_empty() {
            return Ok(true);
        }
        let count: i64 = sqlx::query_scalar(concat!(
            "SELECT count(*) FROM files
             WHERE owner_id = $1 AND id = ANY($2) AND status = 'READY' AND ", unattached!()
        ))
        .bind(owner_id)
        .bind(ids)
        .fetch_one(db)
        .await?;
        Ok(count == ids.len() as i64)
    }

    /// Attaches `ids` (files in `owner_id`'s folder) to `target`, returning them in the
    /// order given. Callers check [`File::attachable`] first; if a file has been taken or
    /// deleted since, this fails with `RowNotFound` so the caller's transaction rolls back.
    pub async fn attach(
        conn: &mut PgConnection,
        target: AttachTo,
        owner_id: i64,
        ids: &[String],
    ) -> Result<Vec<Attachment>, sqlx::Error> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let (sql, target_id) = match target {
            AttachTo::ForumPost(id) => (attach_sql!("forum_post_id"), id),
            AttachTo::SupportMessage(id) => (attach_sql!("support_message_id"), id),
            AttachTo::PrivateMessage(id) => (attach_sql!("private_message_id"), id),
        };
        let mut attached: Vec<Attachment> = sqlx::query_as(sql)
            .bind(target_id)
            .bind(owner_id)
            .bind(ids)
            .fetch_all(conn)
            .await?;
        if attached.len() != ids.len() {
            return Err(sqlx::Error::RowNotFound);
        }
        attached.sort_by_key(|a| ids.iter().position(|id| *id == a.id));
        Ok(attached)
    }

    /// The files attached to a forum post.
    pub async fn of_forum_post(db: &PgPool, post_id: i64) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!("SELECT", " FROM files WHERE forum_post_id = $1"))
            .bind(post_id)
            .fetch_all(db)
            .await
    }

    /// The files attached to any post of a forum thread.
    pub async fn of_forum_thread(db: &PgPool, thread_id: i64) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!(
            "SELECT",
            " FROM files
              WHERE forum_post_id IN (SELECT id FROM forum_posts WHERE thread_id = $1)"
        ))
        .bind(thread_id)
        .fetch_all(db)
        .await
    }

    /// The files attached to any post in a forum category.
    pub async fn of_forum_category(db: &PgPool, category_id: i64) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!(
            "SELECT",
            " FROM files
              WHERE forum_post_id IN (
                  SELECT p.id FROM forum_posts p JOIN forum_threads t ON t.id = p.thread_id
                  WHERE t.category_id = $1
              )"
        ))
        .bind(category_id)
        .fetch_all(db)
        .await
    }

    /// The files attached to any post in a forum section.
    pub async fn of_forum_section(db: &PgPool, section_id: i64) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!(
            "SELECT",
            " FROM files
              WHERE forum_post_id IN (
                  SELECT p.id FROM forum_posts p
                  JOIN forum_threads t ON t.id = p.thread_id
                  JOIN forum_categories c ON c.id = t.category_id
                  WHERE c.section_id = $1
              )"
        ))
        .bind(section_id)
        .fetch_all(db)
        .await
    }

    /// The file, its row locked for the rest of the transaction.
    pub async fn lock(conn: &mut PgConnection, owner_id: i64, id: &str) -> Result<Option<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!("SELECT", " FROM files WHERE owner_id = $1 AND id = $2 FOR UPDATE"))
            .bind(owner_id)
            .bind(id)
            .fetch_optional(conn)
            .await
    }

    /// Marks a pending file ready. `None` if it's no longer pending (already completed, or
    /// deleted meanwhile).
    pub async fn mark_ready(
        conn: &mut PgConnection,
        owner_id: i64,
        id: &str,
        e_tag: Option<&str>,
    ) -> Result<Option<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!(
            "UPDATE files SET status = 'READY', e_tag = $3, completed_at = now()
             WHERE owner_id = $1 AND id = $2 AND status = 'PENDING'
             RETURNING"
        ))
        .bind(owner_id)
        .bind(id)
        .bind(e_tag)
        .fetch_optional(conn)
        .await
    }

    pub async fn delete(db: &PgPool, owner_id: i64, id: &str) -> Result<bool, sqlx::Error> {
        let result = sqlx::query("DELETE FROM files WHERE owner_id = $1 AND id = $2")
            .bind(owner_id)
            .bind(id)
            .execute(db)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Deletes a file only if it's still pending, so a sweep can't race its completion.
    pub async fn delete_pending(db: &PgPool, owner_id: i64, id: &str) -> Result<bool, sqlx::Error> {
        let result = sqlx::query("DELETE FROM files WHERE owner_id = $1 AND id = $2 AND status = 'PENDING'")
            .bind(owner_id)
            .bind(id)
            .execute(db)
            .await?;
        Ok(result.rows_affected() > 0)
    }

    /// Deletes a file only if it's still a ready, unattached user file, so a sweep can't
    /// race it being attached.
    pub async fn delete_unattached(db: &PgPool, owner_id: i64, id: &str) -> Result<bool, sqlx::Error> {
        let result = sqlx::query(concat!(
            "DELETE FROM files
             WHERE owner_id = $1 AND id = $2 AND owner_id > 0 AND status = 'READY' AND ", unattached!()
        ))
        .bind(owner_id)
        .bind(id)
        .execute(db)
        .await?;
        Ok(result.rows_affected() > 0)
    }

    /// User files that finished uploading more than `hours` ago and still aren't attached
    /// to anything: never used, e.g. the page was closed before posting. Community files
    /// are excluded; they're used by URL (logos, icons), which isn't tracked.
    pub async fn stale_unattached(db: &PgPool, hours: i64) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!(
            "SELECT",
            // The `unattached!()` condition; `with_columns!` only takes literals.
            " FROM files
             WHERE owner_id > 0 AND status = 'READY'
               AND forum_post_id IS NULL AND support_message_id IS NULL AND private_message_id IS NULL
               AND completed_at < now() - make_interval(hours => $1)
             ORDER BY completed_at LIMIT 500"
        ))
        .bind(hours as i32)
        .fetch_all(db)
        .await
    }

    /// Ready S3 files whose upload started between `after_minutes` and `after_minutes +
    /// window_minutes` ago, for clearing their staging keys once the upload URL has expired.
    pub async fn completed_s3_uploads(
        db: &PgPool,
        after_minutes: i64,
        window_minutes: i64,
    ) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!(
            "SELECT",
            " FROM files
             WHERE backend = 's3' AND status = 'READY'
               AND created_at < now() - make_interval(mins => $1)
               AND created_at >= now() - make_interval(mins => $1 + $2)
             ORDER BY created_at LIMIT 1000"
        ))
        .bind(after_minutes as i32)
        .bind(window_minutes as i32)
        .fetch_all(db)
        .await
    }

    /// Deleted S3 files (see `file_deletions`) whose upload started more than `minutes`
    /// ago, so their upload URL has expired: their keys can be cleared for good.
    pub async fn expired_deletions(db: &PgPool, minutes: i64) -> Result<Vec<Deleted>, sqlx::Error> {
        sqlx::query_as(
            "SELECT owner_id, id, backend, key FROM file_deletions
              WHERE created_at < now() - make_interval(mins => $1)
              ORDER BY created_at LIMIT 1000",
        )
        .bind(minutes as i32)
        .fetch_all(db)
        .await
    }

    /// Forgets a deleted file whose keys have been cleared.
    pub async fn forget_deletion(db: &PgPool, owner_id: i64, id: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM file_deletions WHERE owner_id = $1 AND id = $2")
            .bind(owner_id)
            .bind(id)
            .execute(db)
            .await?;
        Ok(())
    }

    /// Pending files started more than `minutes` ago: abandoned uploads.
    pub async fn stale_pending(db: &PgPool, minutes: i64) -> Result<Vec<Self>, sqlx::Error> {
        sqlx::query_as(with_columns!(
            "SELECT",
            " FROM files
             WHERE status = 'PENDING' AND created_at < now() - make_interval(mins => $1)
             ORDER BY created_at LIMIT 500"
        ))
        .bind(minutes as i32)
        .fetch_all(db)
        .await
    }
}

async fn insert(conn: &mut PgConnection, new: &NewFile<'_>) -> Result<File, sqlx::Error> {
    sqlx::query_as(with_columns!(
        "INSERT INTO files (owner_id, id, backend, key, name, content_type, size, uploaded_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
         RETURNING"
    ))
    .bind(new.owner_id)
    .bind(new.id)
    .bind(new.backend)
    .bind(new.key)
    .bind(new.name)
    .bind(new.content_type)
    .bind(new.size)
    .bind(new.uploaded_by)
    .fetch_one(conn)
    .await
}
