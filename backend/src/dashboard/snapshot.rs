//! The dashboard's charts as stored (no computing on request), as JSON for the dashboard and
//! as a zip of CSV files to download.

use std::io::Write;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use sqlx::PgPool;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::latest_end;
use crate::models::{
    dashboard::{ExchangeRate, Metric, Point},
    store::{CURRENCIES, minor_digits},
};

/// Every chart, each up to its latest closed window.
#[derive(Serialize)]
pub struct Charts {
    /// The dashboard currency income is converted into.
    pub currency: String,
    pub generated_at: DateTime<Utc>,
    pub purchases: Series,
    pub income: Series,
    pub active_users: Series,
    pub registered_users: Series,
}

#[derive(Serialize)]
pub struct Series {
    /// Length of each window.
    pub step_seconds: i64,
    /// When the latest of its points was collected; `None` if it has none yet.
    pub updated_at: Option<DateTime<Utc>>,
    /// Every charted window, oldest first, with or without a collected value.
    pub points: Vec<SeriesPoint>,
}

#[derive(Serialize)]
pub struct SeriesPoint {
    pub start: DateTime<Utc>,
    /// `None` for a window that wasn't collected (e.g. the backend was down).
    pub value: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<serde_json::Value>,
}

/// The stored charts as of `now`. Income stored in another currency (before
/// `DASHBOARD_CURRENCY` changed) counts as not collected.
pub async fn charts(db: &PgPool, currency: &str, now: DateTime<Utc>) -> sqlx::Result<Charts> {
    let (purchases, income, active_users, registered_users) = tokio::try_join!(
        series(db, Metric::Purchases, now, None),
        series(db, Metric::Income, now, Some(currency)),
        series(db, Metric::ActiveUsers, now, None),
        series(db, Metric::RegisteredUsers, now, None),
    )?;
    Ok(Charts { currency: currency.to_owned(), generated_at: now, purchases, income, active_users, registered_users })
}

async fn series(db: &PgPool, metric: Metric, now: DateTime<Utc>, currency: Option<&str>) -> sqlx::Result<Series> {
    let end = latest_end(metric, now);
    let from = metric.first_window(end);
    let stored: Vec<Point> = Point::range(db, metric, from, end)
        .await?
        .into_iter()
        .filter(|p| match currency {
            Some(currency) => p.detail.as_ref().and_then(|d| d["currency"].as_str()) == Some(currency),
            None => true,
        })
        .collect();
    let updated_at = stored.iter().map(|p| p.collected_at).max();
    let points = super::windows(from, end, metric.step())
        .map(|start| match stored.iter().find(|p| p.bucket_start == start) {
            Some(p) => SeriesPoint { start, value: Some(p.value), detail: p.detail.clone() },
            None => SeriesPoint { start, value: None, detail: None },
        })
        .collect();
    Ok(Series { step_seconds: metric.step().num_seconds(), updated_at, points })
}

/// The download's file name, e.g. `dashboard-2026-12-02T1200Z.zip`.
pub fn file_name(charts: &Charts) -> String {
    format!("dashboard-{}.zip", charts.generated_at.format("%Y-%m-%dT%H%MZ"))
}

/// The exchange rates the income chart's windows could have used.
pub async fn rates_used(db: &PgPool, charts: &Charts) -> sqlx::Result<Vec<ExchangeRate>> {
    let (Some(first), Some(last)) = (charts.income.points.first(), charts.income.points.last()) else {
        return Ok(Vec::new());
    };
    let currencies: Vec<String> = CURRENCIES.iter().map(|c| (*c).to_owned()).collect();
    let mut rates: Vec<ExchangeRate> =
        ExchangeRate::stored(db, &charts.currency, &currencies, first.start.date_naive(), last.start.date_naive(), false)
            .await?
            .into_iter()
            .map(|((day, currency), rate)| ExchangeRate { day, currency, rate })
            .collect();
    rates.sort_by(|a, b| (a.day, &a.currency).cmp(&(b.day, &b.currency)));
    Ok(rates)
}

/// `charts` as a zip of CSV files, one per chart, with the exchange rates used and a README.
pub fn zip(charts: &Charts, rates: &[ExchangeRate]) -> zip::result::ZipResult<Vec<u8>> {
    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let cur = &charts.currency;
    let step = |s: &Series| chrono::TimeDelta::seconds(s.step_seconds);

    zip.start_file("README.txt", options)?;
    zip.write_all(readme(charts).as_bytes())?;

    zip.start_file("purchases.csv", options)?;
    let mut csv = String::from("window_start,window_end,purchases\n");
    for p in &charts.purchases.points {
        csv += &format!("{},{},{}\n", ts(p.start), ts(p.start + step(&charts.purchases)), opt(p.value));
    }
    zip.write_all(csv.as_bytes())?;

    zip.start_file("income.csv", options)?;
    let mut csv = format!("window_start,window_end,income_{cur}\n");
    let mut by_currency = String::from("window_start,window_end,currency,amount\n");
    for p in &charts.income.points {
        let (start, end) = (ts(p.start), ts(p.start + step(&charts.income)));
        csv += &format!("{start},{end},{}\n", p.value.map(|v| major(v, cur)).unwrap_or_default());
        let amounts = p.detail.as_ref().and_then(|d| d["by_currency"].as_object());
        for (currency, amount) in amounts.into_iter().flatten() {
            if let Some(amount) = amount.as_i64() {
                by_currency += &format!("{start},{end},{currency},{}\n", major(amount, currency));
            }
        }
    }
    zip.write_all(csv.as_bytes())?;
    zip.start_file("income_by_currency.csv", options)?;
    zip.write_all(by_currency.as_bytes())?;

    zip.start_file("exchange_rates.csv", options)?;
    let mut csv = format!("day,currency,units_per_{cur}\n");
    for r in rates {
        csv += &format!("{},{},{}\n", r.day, r.currency, r.rate);
    }
    zip.write_all(csv.as_bytes())?;

    zip.start_file("active_users.csv", options)?;
    let mut csv = String::from("hour_start,hour_end,active_users\n");
    for p in &charts.active_users.points {
        csv += &format!("{},{},{}\n", ts(p.start), ts(p.start + step(&charts.active_users)), opt(p.value));
    }
    zip.write_all(csv.as_bytes())?;

    zip.start_file("registered_users.csv", options)?;
    let mut csv = String::from("day_start,day_end,registered_users,new_users\n");
    for p in &charts.registered_users.points {
        let new = p.detail.as_ref().and_then(|d| d["new"].as_i64());
        csv += &format!(
            "{},{},{},{}\n",
            ts(p.start),
            ts(p.start + step(&charts.registered_users)),
            opt(p.value),
            opt(new)
        );
    }
    zip.write_all(csv.as_bytes())?;

    Ok(zip.finish()?.into_inner())
}

fn readme(charts: &Charts) -> String {
    let cur = charts.currency.to_ascii_uppercase();
    format!(
        "GravNet admin dashboard snapshot, generated {generated}.

Every time is UTC (ISO 8601). Each row is one window, from its start (inclusive) to its end
(exclusive); a value left empty wasn't collected (for instance, the backend was down then).
Windows are collected as they close, so the current, unfinished window isn't included.

purchases.csv            Store receipts per 6 hours, past 7 days.
income.csv               Store income per 6 hours, past 7 days, in {cur}: what was kept of each
                         receipt's price before tax (refunds taken off, disputed receipts left
                         out), converted at the exchange rate of the day of the purchase.
income_by_currency.csv   The same income in each store's own currency, before conversion.
exchange_rates.csv       The daily ECB reference rates used (via frankfurter.dev): units of each
                         currency one {cur} bought. Weekends and holidays use the latest earlier
                         rate.
active_users.csv         Users who used the site in each hour, past 24 hours.
registered_users.csv     Registered users at the end of each day and those who joined that day,
                         past 7 days.

Amounts are in major units (e.g. 19.99 for $19.99).
",
        generated = ts(charts.generated_at),
    )
}

fn ts(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn opt(v: Option<i64>) -> String {
    v.map(|v| v.to_string()).unwrap_or_default()
}

/// Minor units of `currency` as a decimal amount in major units: `1999` USD is `19.99`.
fn major(minor: i64, currency: &str) -> String {
    let digits = minor_digits(currency);
    if digits == 0 {
        return minor.to_string();
    }
    let scale = 10i64.pow(digits);
    let sign = if minor < 0 { "-" } else { "" };
    let abs = minor.unsigned_abs();
    format!("{sign}{}.{:0width$}", abs / scale as u64, abs % scale as u64, width = digits as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn major_units() {
        assert_eq!(major(1999, "usd"), "19.99");
        assert_eq!(major(5, "eur"), "0.05");
        assert_eq!(major(-250, "gbp"), "-2.50");
        assert_eq!(major(1500, "jpy"), "1500");
    }
}
