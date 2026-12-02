//! Stored points of the admin dashboard's charts (docs/ADMIN.md), and the exchange rates the
//! income chart is converted with. `crate::dashboard` collects them.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use serde::Serialize;
use sqlx::PgPool;

/// A charted statistic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    /// Receipts per 6 hours.
    Purchases,
    /// Revenue per 6 hours, converted into the dashboard currency.
    Income,
    /// Users seen on the site per hour.
    ActiveUsers,
    /// Registered users at the end of each day.
    RegisteredUsers,
}

impl Metric {
    pub const ALL: [Self; 4] = [Self::Purchases, Self::Income, Self::ActiveUsers, Self::RegisteredUsers];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Purchases => "purchases",
            Self::Income => "income",
            Self::ActiveUsers => "active_users",
            Self::RegisteredUsers => "registered_users",
        }
    }

    /// The length of each window. Windows are aligned to it in UTC.
    pub fn step(self) -> TimeDelta {
        match self {
            Self::Purchases | Self::Income => TimeDelta::hours(6),
            Self::ActiveUsers => TimeDelta::hours(1),
            Self::RegisteredUsers => TimeDelta::days(1),
        }
    }

    /// How many windows the chart shows: a week, except active users (a day).
    pub fn points(self) -> i32 {
        match self {
            Self::Purchases | Self::Income => 28,
            Self::ActiveUsers => 24,
            Self::RegisteredUsers => 7,
        }
    }

    /// Start of the first window charted when the latest closed window ends at `end`.
    pub fn first_window(self, end: DateTime<Utc>) -> DateTime<Utc> {
        end - self.step() * self.points()
    }
}

/// A metric's value over one window.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Point {
    pub bucket_start: DateTime<Utc>,
    pub value: i64,
    /// Income: `{ "currency", "by_currency": { currency: minor units } }`. Registered users:
    /// `{ "new" }`.
    pub detail: Option<serde_json::Value>,
    pub collected_at: DateTime<Utc>,
}

/// Points older than this are deleted; the charts reach back a week at most.
const RETENTION_DAYS: i32 = 90;

impl Point {
    /// Stores `points` (window start, value, detail) of `metric`, replacing what was stored
    /// for the same windows.
    pub async fn upsert(
        db: &PgPool,
        metric: Metric,
        points: &[(DateTime<Utc>, i64, Option<serde_json::Value>)],
    ) -> sqlx::Result<()> {
        if points.is_empty() {
            return Ok(());
        }
        let starts: Vec<DateTime<Utc>> = points.iter().map(|p| p.0).collect();
        let values: Vec<i64> = points.iter().map(|p| p.1).collect();
        let details: Vec<Option<serde_json::Value>> = points.iter().map(|p| p.2.clone()).collect();
        sqlx::query(
            "INSERT INTO dashboard_points (metric, bucket_start, value, detail)
             SELECT $1, * FROM unnest($2::TIMESTAMPTZ[], $3::BIGINT[], $4::JSONB[])
             ON CONFLICT (metric, bucket_start)
             DO UPDATE SET value = EXCLUDED.value, detail = EXCLUDED.detail, collected_at = now()",
        )
        .bind(metric.as_str())
        .bind(&starts)
        .bind(&values)
        .bind(&details)
        .execute(db)
        .await?;
        Ok(())
    }

    /// The stored points of `metric` whose windows start from `from` (inclusive) to `to`
    /// (exclusive), oldest first.
    pub async fn range(
        db: &PgPool,
        metric: Metric,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> sqlx::Result<Vec<Point>> {
        sqlx::query_as(
            "SELECT bucket_start, value, detail, collected_at FROM dashboard_points
             WHERE metric = $1 AND bucket_start >= $2 AND bucket_start < $3
             ORDER BY bucket_start",
        )
        .bind(metric.as_str())
        .bind(from)
        .bind(to)
        .fetch_all(db)
        .await
    }

    /// Deletes points and exchange rates past retention. Returns how many points went.
    pub async fn prune(db: &PgPool) -> sqlx::Result<u64> {
        sqlx::query("DELETE FROM exchange_rates WHERE day < (now() - make_interval(days => $1))::DATE")
            .bind(RETENTION_DAYS)
            .execute(db)
            .await?;
        let deleted =
            sqlx::query("DELETE FROM dashboard_points WHERE bucket_start < now() - make_interval(days => $1)")
                .bind(RETENTION_DAYS)
                .execute(db)
                .await?;
        Ok(deleted.rows_affected())
    }
}

/// One day's rate between the dashboard currency and another.
#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ExchangeRate {
    pub day: NaiveDate,
    pub currency: String,
    /// Units of `currency` one unit of the dashboard currency buys.
    pub rate: f64,
}

impl ExchangeRate {
    /// The stored rates from `base` to each currency in `currencies`, for days from `from` to
    /// `to` (inclusive), keyed by (day, currency). With `final_only`, only rates fetched after
    /// their day was over.
    pub async fn stored(
        db: &PgPool,
        base: &str,
        currencies: &[String],
        from: NaiveDate,
        to: NaiveDate,
        final_only: bool,
    ) -> sqlx::Result<HashMap<(NaiveDate, String), f64>> {
        let rows: Vec<ExchangeRate> = sqlx::query_as(
            "SELECT day, currency, rate::FLOAT8 AS rate FROM exchange_rates
             WHERE base = $1 AND currency = ANY($2) AND day BETWEEN $3 AND $4
               AND (NOT $5 OR fetched_at >= (day + 1)::TIMESTAMP AT TIME ZONE 'UTC')",
        )
        .bind(base)
        .bind(currencies)
        .bind(from)
        .bind(to)
        .bind(final_only)
        .fetch_all(db)
        .await?;
        Ok(rows.into_iter().map(|r| ((r.day, r.currency), r.rate)).collect())
    }

    /// Stores `rates` from `base`, replacing what was stored for the same days.
    pub async fn store(db: &PgPool, base: &str, rates: &[ExchangeRate]) -> sqlx::Result<()> {
        if rates.is_empty() {
            return Ok(());
        }
        let days: Vec<NaiveDate> = rates.iter().map(|r| r.day).collect();
        let currencies: Vec<&str> = rates.iter().map(|r| r.currency.as_str()).collect();
        let values: Vec<f64> = rates.iter().map(|r| r.rate).collect();
        sqlx::query(
            "INSERT INTO exchange_rates (base, day, currency, rate)
             SELECT $1, * FROM unnest($2::DATE[], $3::TEXT[], $4::FLOAT8[])
             ON CONFLICT (base, currency, day) DO UPDATE SET rate = EXCLUDED.rate, fetched_at = now()",
        )
        .bind(base)
        .bind(&days)
        .bind(&currencies)
        .bind(&values)
        .execute(db)
        .await?;
        Ok(())
    }
}
