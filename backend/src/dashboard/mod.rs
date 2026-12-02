//! Collects the admin dashboard's charts (docs/ADMIN.md) in the background, so the dashboard
//! only reads stored points.
//!
//! Each metric is collected as its latest window closes (windows are aligned in UTC):
//! active users every hour, purchases and income every 6 hours (00:00, 06:00, 12:00 and
//! 18:00), registered users every day at midnight. Purchases, income and registered users are
//! recomputed for every charted window each time, so a refund or a deleted user shows on the
//! next collection, and starting the backend fills in what was missed while it was down.
//! Active users can't be recomputed (only each user's latest access is kept), so an hour is
//! only recorded when it closes, and hours missed stay empty.

pub mod rates;
pub mod snapshot;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::json;
use sqlx::PgPool;

use crate::{
    models::{
        User,
        dashboard::{Metric, Point},
        store::{Receipt, minor_digits},
    },
    state::AppState,
};

/// How late after its hour closes an active users sample may still be taken. Later, users
/// active in the new hour would count towards the old one.
const ACTIVE_USERS_GRACE: TimeDelta = TimeDelta::minutes(5);

/// How soon to try again after a collection failed (e.g. exchange rates unavailable).
const RETRY_AFTER: TimeDelta = TimeDelta::minutes(10);

#[derive(Debug, thiserror::Error)]
pub enum CollectError {
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    /// Some income couldn't be converted; those windows kept what they had.
    #[error("{0}")]
    Rates(String),
}

/// End of the latest closed window of `metric` at `now` (the start of the current one).
pub fn latest_end(metric: Metric, now: DateTime<Utc>) -> DateTime<Utc> {
    let step = metric.step().num_seconds();
    let ts = now.timestamp();
    DateTime::from_timestamp(ts - ts.rem_euclid(step), 0).unwrap_or(now)
}

/// The window starts from `from` up to `to` (exclusive), `step` apart.
fn windows(from: DateTime<Utc>, to: DateTime<Utc>, step: TimeDelta) -> impl Iterator<Item = DateTime<Utc>> {
    std::iter::successors(Some(from), move |s| Some(*s + step)).take_while(move |s| *s < to)
}

/// Collects each metric whose latest window has closed since it was last collected, then
/// sleeps until the next hour. Starts by collecting everything.
pub fn spawn(state: AppState) {
    actix_web::rt::spawn(async move {
        let currency = state.config.dashboard_currency.clone();
        // The latest window end each metric was collected (or skipped) for.
        let mut done: HashMap<Metric, DateTime<Utc>> = HashMap::new();
        loop {
            let now = Utc::now();
            let mut failed = false;
            for metric in Metric::ALL {
                let end = latest_end(metric, now);
                if done.get(&metric) == Some(&end) {
                    continue;
                }
                if metric == Metric::ActiveUsers && now - end > ACTIVE_USERS_GRACE {
                    // Too late to count this hour (e.g. just started); wait for the next.
                    done.insert(metric, end);
                    continue;
                }
                match collect(&state.db, &state.http, &currency, metric, end).await {
                    Ok(()) => {
                        done.insert(metric, end);
                    }
                    Err(e) => {
                        log::error!("failed to collect the dashboard's {} chart: {e}", metric.as_str());
                        failed = true;
                    }
                }
                if metric == Metric::RegisteredUsers && done.get(&metric) == Some(&end) {
                    // Daily, along with the daily collection.
                    match Point::prune(&state.db).await {
                        Ok(0) => {}
                        Ok(n) => log::info!("deleted {n} old dashboard point(s)"),
                        Err(e) => log::error!("failed to delete old dashboard points: {e}"),
                    }
                }
            }

            let now = Utc::now();
            // A moment past the hour, so the clock has surely moved into the new window.
            let mut next = latest_end(Metric::ActiveUsers, now) + TimeDelta::hours(1) + TimeDelta::seconds(2);
            if failed {
                next = next.min(now + RETRY_AFTER);
            }
            let wait = (next - now).to_std().unwrap_or(Duration::from_secs(1));
            tokio::time::sleep(wait).await;
        }
    });
}

/// Collects every metric now, for the `dashboard collect` command. Active users are only
/// sampled within [`ACTIVE_USERS_GRACE`] of the hour, as in the background. Returns what was
/// collected or skipped, a line per metric.
pub async fn collect_now(db: &PgPool, http: &reqwest::Client, currency: &str) -> Vec<String> {
    let now = Utc::now();
    let mut out = Vec::new();
    for metric in Metric::ALL {
        let end = latest_end(metric, now);
        if metric == Metric::ActiveUsers && now - end > ACTIVE_USERS_GRACE {
            out.push(format!(
                "{}: skipped, the hour ending {end} closed over {} minutes ago",
                metric.as_str(),
                ACTIVE_USERS_GRACE.num_minutes()
            ));
            continue;
        }
        out.push(match collect(db, http, currency, metric, end).await {
            Ok(()) => format!("{}: collected up to {end}", metric.as_str()),
            Err(e) => format!("{}: failed: {e}", metric.as_str()),
        });
    }
    out
}

/// Collects `metric` for the windows charted when its latest closed window ends at `end`
/// (only that window for active users).
async fn collect(
    db: &PgPool,
    http: &reqwest::Client,
    currency: &str,
    metric: Metric,
    end: DateTime<Utc>,
) -> Result<(), CollectError> {
    let step = metric.step();
    let from = metric.first_window(end);
    match metric {
        Metric::Purchases => {
            let counts: HashMap<_, _> = Receipt::count_by_window(db, step, from, end).await?.into_iter().collect();
            let points: Vec<_> =
                windows(from, end, step).map(|start| (start, counts.get(&start).copied().unwrap_or(0), None)).collect();
            Point::upsert(db, metric, &points).await?;
        }
        Metric::Income => collect_income(db, http, currency, from, end).await?,
        Metric::ActiveUsers => {
            let start = end - step;
            let active = User::count_seen_since(db, start).await?;
            Point::upsert(db, metric, &[(start, active, None)]).await?;
        }
        Metric::RegisteredUsers => {
            let points: Vec<_> = User::registrations_by_day(db, from, end)
                .await?
                .into_iter()
                .map(|(day, total, new)| (day, total, Some(json!({ "new": new }))))
                .collect();
            Point::upsert(db, metric, &points).await?;
        }
    }
    Ok(())
}

/// Income per window from `from` to `end`, converted into `currency` at the exchange rate of
/// each purchase's day. A window with income that can't be converted yet keeps its stored
/// point (or stays empty), and the collection counts as failed so it's retried.
async fn collect_income(
    db: &PgPool,
    http: &reqwest::Client,
    currency: &str,
    from: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<(), CollectError> {
    let step = Metric::Income.step();
    let rows = Receipt::income_by_window(db, step, from, end).await?;
    let needed: BTreeSet<_> =
        rows.iter().filter(|r| r.currency != currency).map(|r| (r.day, r.currency.clone())).collect();
    let (rates, rate_error) = rates::rates(db, http, currency, &needed).await;

    struct Window {
        /// Converted, in major units of `currency`.
        total: f64,
        by_currency: BTreeMap<String, i64>,
        convertible: bool,
    }
    let mut by_window: HashMap<DateTime<Utc>, Window> = HashMap::new();
    for row in &rows {
        let window = by_window.entry(row.window_start).or_insert_with(|| Window {
            total: 0.0,
            by_currency: BTreeMap::new(),
            convertible: true,
        });
        *window.by_currency.entry(row.currency.clone()).or_default() += row.amount;
        let major = row.amount as f64 / 10f64.powi(minor_digits(&row.currency) as i32);
        if row.currency == currency {
            window.total += major;
        } else if let Some(rate) = rates.get(&(row.day, row.currency.clone())) {
            window.total += major / rate;
        } else {
            window.convertible = false;
        }
    }

    let scale = 10f64.powi(minor_digits(currency) as i32);
    let mut skipped = 0;
    let mut points = Vec::new();
    for start in windows(from, end, step) {
        let (value, by_currency) = match by_window.remove(&start) {
            None => (0, BTreeMap::new()),
            Some(w) if w.convertible => ((w.total * scale).round() as i64, w.by_currency),
            Some(_) => {
                skipped += 1;
                continue;
            }
        };
        points.push((start, value, Some(json!({ "currency": currency, "by_currency": by_currency }))));
    }
    Point::upsert(db, Metric::Income, &points).await?;

    if skipped > 0 {
        let why = rate_error.unwrap_or_else(|| "exchange rates missing".into());
        return Err(CollectError::Rates(format!("{skipped} window(s) not updated: {why}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn windows_align_to_utc() {
        let now = at("2026-12-02T13:47:12Z");
        assert_eq!(latest_end(Metric::ActiveUsers, now), at("2026-12-02T13:00:00Z"));
        assert_eq!(latest_end(Metric::Purchases, now), at("2026-12-02T12:00:00Z"));
        assert_eq!(latest_end(Metric::RegisteredUsers, now), at("2026-12-02T00:00:00Z"));
        // Exactly on a boundary, that window has just closed.
        assert_eq!(latest_end(Metric::Income, at("2026-12-02T18:00:00Z")), at("2026-12-02T18:00:00Z"));
    }

    #[test]
    fn charted_windows() {
        for metric in Metric::ALL {
            let end = latest_end(metric, at("2026-12-02T13:47:12Z"));
            let starts: Vec<_> = windows(metric.first_window(end), end, metric.step()).collect();
            assert_eq!(starts.len(), metric.points() as usize, "{metric:?}");
            assert_eq!(*starts.last().unwrap() + metric.step(), end, "{metric:?}");
        }
    }
}
