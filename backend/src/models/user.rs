use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::{PgPool, Postgres, QueryBuilder};

use super::{Usergroup, escape_like};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, sqlx::Type)]
#[sqlx(type_name = "user_status", rename_all = "UPPERCASE")]
#[serde(rename_all = "UPPERCASE")]
pub enum UserStatus {
    Online,
    Idle,
    Offline,
}

/// How long after their last access a user counts as idle, then offline.
const IDLE_AFTER: TimeDelta = TimeDelta::minutes(5);
const OFFLINE_AFTER: TimeDelta = TimeDelta::minutes(15);
/// How stale `last_seen` may get before an access writes it again; well under [`IDLE_AFTER`].
const TOUCH_EVERY: TimeDelta = TimeDelta::minutes(1);

/// How many times more users than asked for [`User::random_sample`] reads, so the sample is
/// spread over several pages of the table (users on one page tend to have joined together).
const SAMPLE_FACTOR: i64 = 20;

/// How recently a searched-for user must have been seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastActivity {
    /// Currently ONLINE (seen within the idle threshold).
    Online,
    Hour,
    Day,
    Week,
    Month,
}

impl LastActivity {
    fn window(self) -> TimeDelta {
        match self {
            Self::Online => IDLE_AFTER,
            Self::Hour => TimeDelta::hours(1),
            Self::Day => TimeDelta::days(1),
            Self::Week => TimeDelta::weeks(1),
            Self::Month => TimeDelta::days(30),
        }
    }
}

/// Order of user search results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserSort {
    /// Exact username matches, then prefix matches, then the rest alphabetically. Random
    /// when no name is given, so an empty search shows a few random users.
    BestMatch,
    ReputationDesc,
    ReputationAsc,
    /// Most forum posts first.
    Posts,
}

/// Filters for [`User::search`]. Every filter is optional; together they must all match.
#[derive(Debug)]
pub struct UserSearch {
    /// Case-insensitive substring of the username.
    pub name: Option<String>,
    pub id: Option<i64>,
    /// Id of a usergroup the user must belong to.
    pub usergroup: Option<i64>,
    pub last_activity: Option<LastActivity>,
    pub sort: UserSort,
    pub limit: i64,
}

/// A user search result: the user plus how many forum posts they've made.
#[derive(Debug, sqlx::FromRow)]
pub struct UserSearchRow {
    #[sqlx(flatten)]
    pub user: User,
    /// Kept by trigger (see the `user_post_count` migration).
    pub post_count: i32,
}

#[derive(Clone, Debug, Serialize, sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub email: Option<String>,
    pub avatar_url: String,
    pub steam_id: String,
    pub bio: String,
    pub reputation: i32,
    pub status: UserStatus,
    pub joined: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    /// Hides the bio, reputation, threads and posts from everyone but the user and staff.
    pub private: bool,
    /// The JWT version currently accepted for this user; see [`User::revoke_tokens`].
    #[serde(skip)]
    pub token_version: i64,
}

impl User {
    /// The user's status as of now. The stored status is set to ONLINE on access and
    /// never decays on its own, so idle/offline are derived from `last_seen`.
    pub fn current_status(&self) -> UserStatus {
        let elapsed = Utc::now() - self.last_seen;
        match self.status {
            UserStatus::Offline => UserStatus::Offline,
            _ if elapsed >= OFFLINE_AFTER => UserStatus::Offline,
            _ if elapsed >= IDLE_AFTER => UserStatus::Idle,
            status => status,
        }
    }

    /// Creates the user for `steam_id` if none exists, otherwise refreshes their Steam
    /// username and avatar. Either way the user is marked online.
    ///
    /// New users join the default usergroup. Returning users keep whatever groups they
    /// have, so removing someone from `user` isn't undone by their next login.
    pub async fn upsert_from_steam(
        db: &PgPool,
        steam_id: &str,
        username: &str,
        avatar_url: &str,
    ) -> sqlx::Result<User> {
        let mut tx = db.begin().await?;
        let created: Option<User> = sqlx::query_as(
            "INSERT INTO users (steam_id, username, avatar_url, status, last_seen)
             VALUES ($1, $2, $3, 'ONLINE', now())
             ON CONFLICT (steam_id) DO NOTHING
             RETURNING *",
        )
        .bind(steam_id)
        .bind(username)
        .bind(avatar_url)
        .fetch_optional(&mut *tx)
        .await?;

        let user = match created {
            Some(user) => {
                Usergroup::join_default(&mut tx, user.id).await?;
                log::info!("registered new user {} ({})", user.id, user.steam_id);
                user
            }
            None => {
                sqlx::query_as(
                    "UPDATE users
                        SET username = $2, avatar_url = $3, status = 'ONLINE', last_seen = now()
                      WHERE steam_id = $1
                      RETURNING *",
                )
                .bind(steam_id)
                .bind(username)
                .bind(avatar_url)
                .fetch_one(&mut *tx)
                .await?
            }
        };
        tx.commit().await?;
        Ok(user)
    }

    pub async fn find_by_id(db: &PgPool, id: i64) -> sqlx::Result<Option<User>> {
        sqlx::query_as("SELECT * FROM users WHERE id = $1")
            .bind(id)
            .fetch_optional(db)
            .await
    }

    pub async fn find_by_steam_id(db: &PgPool, steam_id: &str) -> sqlx::Result<Option<User>> {
        sqlx::query_as("SELECT * FROM users WHERE steam_id = $1")
            .bind(steam_id)
            .fetch_optional(db)
            .await
    }

    /// Members of a usergroup, by id.
    pub async fn in_usergroup(db: &PgPool, group_id: i64) -> sqlx::Result<Vec<User>> {
        sqlx::query_as(
            "SELECT u.* FROM users u
             JOIN usergroup_members um ON um.user_id = u.id
             WHERE um.usergroup_id = $1
             ORDER BY u.id",
        )
        .bind(group_id)
        .fetch_all(db)
        .await
    }

    /// The ids in `ids` that don't belong to any user.
    pub async fn missing_ids(db: &PgPool, ids: &[i64]) -> sqlx::Result<Vec<i64>> {
        sqlx::query_scalar(
            "SELECT id FROM unnest($1::BIGINT[]) AS t(id)
             WHERE NOT EXISTS (SELECT 1 FROM users u WHERE u.id = t.id)",
        )
        .bind(ids)
        .fetch_all(db)
        .await
    }

    /// Users matching every filter in `search`, at most `search.limit` of them. Reads only
    /// `users`: post counts are stored on it, and each sort but best match has an index.
    pub async fn search(db: &PgPool, search: &UserSearch) -> sqlx::Result<Vec<UserSearchRow>> {
        let unfiltered = search.name.is_none()
            && search.id.is_none()
            && search.usergroup.is_none()
            && search.last_activity.is_none();
        if search.sort == UserSort::BestMatch && unfiltered {
            let sample = Self::random_sample(db, search.limit).await?;
            if sample.len() as i64 >= search.limit {
                return Ok(sample);
            }
            // Too few: a small table, or a sample that came up short. Shuffle them all.
        }

        let mut q: QueryBuilder<Postgres> = QueryBuilder::new("SELECT u.* FROM users u WHERE true");

        let pattern = search.name.as_deref().map(escape_like);
        if let Some(pattern) = &pattern {
            q.push(" AND u.username ILIKE '%' || ")
                .push_bind(pattern.clone())
                .push(" || '%'");
        }
        if let Some(id) = search.id {
            q.push(" AND u.id = ").push_bind(id);
        }
        if let Some(group) = search.usergroup {
            q.push(
                " AND EXISTS (SELECT 1 FROM usergroup_members um
                              WHERE um.user_id = u.id AND um.usergroup_id = ",
            )
            .push_bind(group)
            .push(")");
        }
        if let Some(activity) = search.last_activity {
            if activity == LastActivity::Online {
                q.push(" AND u.status = 'ONLINE'");
            }
            q.push(" AND u.last_seen > now() - make_interval(secs => ")
                .push_bind(activity.window().num_seconds() as f64)
                .push(")");
        }

        match (search.sort, &pattern) {
            (UserSort::BestMatch, Some(pattern)) => {
                q.push(" ORDER BY lower(u.username) = lower(")
                    .push_bind(search.name.clone())
                    .push(") DESC, u.username ILIKE ")
                    .push_bind(pattern.clone())
                    .push(" || '%' DESC, lower(u.username), u.id");
            }
            (UserSort::BestMatch, None) => {
                q.push(" ORDER BY random()");
            }
            // Private users hide their reputation and posts, so they sort last rather than
            // giving away where they'd rank. Each order has an index (see the
            // `user_post_count` migration).
            (UserSort::ReputationDesc, _) => {
                q.push(" ORDER BY u.private, u.reputation DESC, u.id");
            }
            (UserSort::ReputationAsc, _) => {
                q.push(" ORDER BY u.private, u.reputation ASC, u.id");
            }
            (UserSort::Posts, _) => {
                q.push(" ORDER BY u.private, u.post_count DESC, u.id");
            }
        }
        q.push(" LIMIT ").push_bind(search.limit);

        q.build_query_as().fetch_all(db).await
    }

    /// About `limit` random users, shuffled, for a search with no filters: the most common
    /// search, as the user search page opens with it. Shuffling every user would read the
    /// whole table, so this reads a random sample of its pages, sized from the planner's row
    /// estimate to hold about [`SAMPLE_FACTOR`] times `limit` users (the whole table when it's
    /// small or hasn't been analyzed). The sample can hold fewer than `limit`.
    async fn random_sample(db: &PgPool, limit: i64) -> sqlx::Result<Vec<UserSearchRow>> {
        sqlx::query_as(
            "SELECT u.* FROM users u
             TABLESAMPLE SYSTEM ((
                 SELECT CASE WHEN reltuples > 0 THEN least(100, 100 * $2 / reltuples) ELSE 100 END::real
                 FROM pg_class WHERE oid = 'users'::regclass
             ))
             ORDER BY random()
             LIMIT $1",
        )
        .bind(limit)
        .bind((limit * SAMPLE_FACTOR) as f64)
        .fetch_all(db)
        .await
    }

    /// Changes the user's own profile settings; `None` leaves a field as it is. Already
    /// validated (see `routes::users`).
    pub async fn update_profile(
        db: &PgPool,
        id: i64,
        bio: Option<&str>,
        private: Option<bool>,
    ) -> sqlx::Result<User> {
        sqlx::query_as(
            "UPDATE users SET bio = COALESCE($2, bio), private = COALESCE($3, private)
             WHERE id = $1
             RETURNING *",
        )
        .bind(id)
        .bind(bio)
        .bind(private)
        .fetch_one(db)
        .await
    }

    /// Number of registered users.
    pub async fn count(db: &PgPool) -> sqlx::Result<i64> {
        sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(db)
            .await
    }

    /// Number of users seen on the site since `since`. `last_seen` only holds each user's
    /// latest access, so this only counts an earlier window correctly when asked right as it
    /// closes: users who came back since have moved on to a later `last_seen`.
    pub async fn count_seen_since(db: &PgPool, since: DateTime<Utc>) -> sqlx::Result<i64> {
        sqlx::query_scalar("SELECT count(*) FROM users WHERE last_seen >= $1")
            .bind(since)
            .fetch_one(db)
            .await
    }

    /// For each day starting at `from` up to `to` (UTC midnights), the users registered by the
    /// day's end and those who joined during it, as (day start, total, new). Users deleted
    /// since are counted nowhere.
    pub async fn registrations_by_day(
        db: &PgPool,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> sqlx::Result<Vec<(DateTime<Utc>, i64, i64)>> {
        sqlx::query_as(
            "SELECT d.day,
                    (SELECT count(*) FROM users WHERE joined < d.day + interval '24 hours'),
                    (SELECT count(*) FROM users WHERE joined >= d.day AND joined < d.day + interval '24 hours')
             FROM generate_series($1::TIMESTAMPTZ, $2::TIMESTAMPTZ - interval '24 hours', interval '24 hours') AS d(day)
             ORDER BY d.day",
        )
        .bind(from)
        .bind(to)
        .fetch_all(db)
        .await
    }

    /// Number of users whose [`current_status`](Self::current_status) is ONLINE.
    pub async fn count_online(db: &PgPool) -> sqlx::Result<i64> {
        sqlx::query_scalar(
            "SELECT count(*) FROM users
             WHERE status = 'ONLINE' AND last_seen > now() - make_interval(secs => $1)",
        )
        .bind(IDLE_AFTER.num_seconds() as f64)
        .fetch_one(db)
        .await
    }

    /// Records that the user accessed a route with a token of version `token_version`: marks
    /// them online and bumps `last_seen`. Returns `None` (changing nothing) if the user no
    /// longer exists or the token has been revoked.
    ///
    /// Statuses work in minutes (see [`IDLE_AFTER`]), so the row is only written when the
    /// user isn't marked online or was last seen over [`TOUCH_EVERY`] ago; otherwise it's
    /// just read. That spares a write on every request (the notification badge polls).
    pub async fn touch(db: &PgPool, id: i64, token_version: i64) -> sqlx::Result<Option<User>> {
        sqlx::query_as(
            "WITH touched AS (
                 UPDATE users SET status = 'ONLINE', last_seen = now()
                 WHERE id = $1 AND token_version = $2
                   AND (status <> 'ONLINE' OR last_seen < now() - make_interval(secs => $3))
                 RETURNING *
             )
             SELECT * FROM touched
             UNION ALL
             SELECT * FROM users
             WHERE id = $1 AND token_version = $2 AND NOT EXISTS (SELECT 1 FROM touched)",
        )
        .bind(id)
        .bind(token_version)
        .bind(TOUCH_EVERY.num_seconds() as f64)
        .fetch_optional(db)
        .await
    }

    /// Whether a token of version `token_version` is still accepted for the user: they
    /// exist and haven't been signed out since. Unlike [`User::touch`], this isn't a visit.
    pub async fn token_accepted(db: &PgPool, id: i64, token_version: i64) -> sqlx::Result<bool> {
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1 AND token_version = $2)")
            .bind(id)
            .bind(token_version)
            .fetch_one(db)
            .await
    }

    /// Revokes every token issued to the user so far, signing them out everywhere, and marks
    /// them offline. Returns `false` if there is no such user.
    pub async fn revoke_tokens(db: &PgPool, id: i64) -> sqlx::Result<bool> {
        let result = sqlx::query(
            "UPDATE users SET token_version = token_version + 1, status = 'OFFLINE' WHERE id = $1",
        )
        .bind(id)
        .execute(db)
        .await?;
        Ok(result.rows_affected() > 0)
    }
}
