//! Daily exchange rates for the income chart: the European Central Bank's reference rates,
//! through Frankfurter (https://frankfurter.dev, free and keyless). Each past day's rate is
//! fetched once and kept in `exchange_rates`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{NaiveDate, TimeDelta};
use serde::Deserialize;
use sqlx::PgPool;

use crate::models::dashboard::ExchangeRate;

const FRANKFURTER: &str = "https://api.frankfurter.dev/v1";

/// The ECB publishes on business days only. A day without a rate (weekend, holiday) takes the
/// latest one before it, looking back at most this far.
const LOOKBACK_DAYS: i64 = 10;

/// Rates from `base` to the currency of each (day, currency) in `needed`, keyed the same way:
/// units of the currency one unit of `base` buys. Final rates are read from the database; the
/// rest are fetched in one request and stored (see `exchange_rates` in the migrations).
///
/// Returns what it could find, plus the error that kept the rest from being fetched, if any.
/// The caller leaves out what it can't convert.
pub async fn rates(
    db: &PgPool,
    http: &reqwest::Client,
    base: &str,
    needed: &BTreeSet<(NaiveDate, String)>,
) -> (HashMap<(NaiveDate, String), f64>, Option<String>) {
    let Some(from) = needed.iter().map(|(day, _)| *day).min() else {
        return (HashMap::new(), None);
    };
    let to = needed.iter().map(|(day, _)| *day).max().unwrap_or(from);
    let currencies: Vec<String> = needed.iter().map(|(_, c)| c.clone()).collect::<BTreeSet<_>>().into_iter().collect();

    let mut found = match ExchangeRate::stored(db, base, &currencies, from, to, true).await {
        Ok(found) => found,
        Err(e) => {
            return (HashMap::new(), Some(format!("failed to read stored exchange rates: {e}")));
        }
    };
    let missing: Vec<&(NaiveDate, String)> = needed.iter().filter(|k| !found.contains_key(*k)).collect();
    if missing.is_empty() {
        return (found, None);
    }

    let missing_from = missing.iter().map(|(day, _)| *day).min().unwrap_or(from);
    let missing_currencies: BTreeSet<&str> = missing.iter().map(|(_, c)| c.as_str()).collect();
    let published =
        match fetch(http, base, &missing_currencies, missing_from - TimeDelta::days(LOOKBACK_DAYS), to).await {
            Ok(published) => published,
            Err(e) => return (found, Some(e)),
        };

    let mut to_store = Vec::new();
    let mut unpublished = Vec::new();
    for (day, currency) in missing {
        // The latest rate published on or before the day.
        let rate = published
            .range(..=*day)
            .rev()
            .take_while(|(published_on, _)| (*day - **published_on).num_days() <= LOOKBACK_DAYS)
            .find_map(|(_, rates)| rates.get(&currency.to_ascii_uppercase()).copied());
        let Some(rate) = rate.filter(|r| r.is_finite() && *r > 0.0) else {
            unpublished.push(format!("{} on {day}", currency.to_ascii_uppercase()));
            continue;
        };
        found.insert((*day, currency.clone()), rate);
        to_store.push(ExchangeRate { day: *day, currency: currency.clone(), rate });
    }
    if let Err(e) = ExchangeRate::store(db, base, &to_store).await {
        log::warn!("failed to store exchange rates: {e}");
    }
    let error = (!unpublished.is_empty())
        .then(|| format!("no {} exchange rate for {}", base.to_ascii_uppercase(), unpublished.join(", ")));
    (found, error)
}

#[derive(Deserialize)]
struct Range {
    /// Rates per publishing day, by uppercase currency code.
    rates: BTreeMap<NaiveDate, HashMap<String, f64>>,
}

/// The rates from `base` to `currencies` published from `from` to `to`.
async fn fetch(
    http: &reqwest::Client,
    base: &str,
    currencies: &BTreeSet<&str>,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<BTreeMap<NaiveDate, HashMap<String, f64>>, String> {
    let symbols: Vec<String> = currencies.iter().map(|c| c.to_ascii_uppercase()).collect();
    let response = http
        .get(format!("{FRANKFURTER}/{from}..{to}"))
        .query(&[("base", base.to_ascii_uppercase()), ("symbols", symbols.join(","))])
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| format!("exchange rates are unavailable: {e}"))?;
    let range: Range = response.json().await.map_err(|e| format!("unexpected exchange rate response: {e}"))?;
    Ok(range.rates)
}
