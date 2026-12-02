use actix_web::{
    HttpResponse, get,
    http::header::{self, ContentDisposition, DispositionParam, DispositionType},
    web,
};
use chrono::Utc;
use serde::Serialize;

use crate::{
    auth::AuthUser,
    dashboard::snapshot,
    error::ApiError,
    models::{
        Permissions, User,
        forum::ForumStats,
        store::{Income, Receipt},
    },
    state::AppState,
};

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(stats).service(chart_points).service(download_snapshot);
}

/// Statistics for the admin dashboard.
#[derive(Serialize)]
struct Stats {
    users: UserStats,
    forum: ForumActivity,
    store: StoreActivity,
}

#[derive(Serialize)]
struct StoreActivity {
    /// Paid purchases in the past 7 days.
    purchases_week: i64,
    /// Revenue in the past 7 days, per currency (stores can differ), excluding refunds.
    income_week: Vec<Income>,
}

#[derive(Serialize)]
struct UserStats {
    registered: i64,
    /// Users currently ONLINE (accessed the site within the last 5 minutes).
    active: i64,
}

#[derive(Serialize)]
struct ForumActivity {
    /// Posts (including threads' first posts) made in the past 7 days.
    posts_week: i64,
}

/// Dashboard statistics. Requires Admin Access.
#[get("/admin/stats")]
async fn stats(state: web::Data<AppState>, user: AuthUser) -> Result<HttpResponse, ApiError> {
    user.require(&state.db, Permissions::ADMIN_ACCESS).await?;
    let (registered, active, posts_week, purchases_week, income_week) = tokio::try_join!(
        User::count(&state.db),
        User::count_online(&state.db),
        ForumStats::posts_since_days(&state.db, 7),
        Receipt::count_since_days(&state.db, 7),
        Receipt::income_since_days(&state.db, 7),
    )?;
    Ok(HttpResponse::Ok().json(Stats {
        users: UserStats { registered, active },
        forum: ForumActivity { posts_week },
        store: StoreActivity { purchases_week, income_week },
    }))
}

/// The dashboard's charts, as last collected in the background (`crate::dashboard`): every
/// charted window of each metric, oldest first. Requires Admin Access.
#[get("/admin/stats/charts")]
async fn chart_points(state: web::Data<AppState>, user: AuthUser) -> Result<HttpResponse, ApiError> {
    user.require(&state.db, Permissions::ADMIN_ACCESS).await?;
    let charts = snapshot::charts(&state.db, &state.config.dashboard_currency, Utc::now()).await?;
    Ok(HttpResponse::Ok().insert_header((header::CACHE_CONTROL, "private, no-store")).json(charts))
}

/// The dashboard's charts as a zip of CSV files (see `snapshot::zip`). Requires Admin Access.
#[get("/admin/stats/snapshot")]
async fn download_snapshot(state: web::Data<AppState>, user: AuthUser) -> Result<HttpResponse, ApiError> {
    user.require(&state.db, Permissions::ADMIN_ACCESS).await?;
    let charts = snapshot::charts(&state.db, &state.config.dashboard_currency, Utc::now()).await?;
    let rates = snapshot::rates_used(&state.db, &charts).await?;
    let zip = snapshot::zip(&charts, &rates)
        .map_err(|e| ApiError::Internal(format!("failed to zip the dashboard snapshot: {e}")))?;
    Ok(HttpResponse::Ok()
        .content_type("application/zip")
        .insert_header(ContentDisposition {
            disposition: DispositionType::Attachment,
            parameters: vec![DispositionParam::Filename(snapshot::file_name(&charts))],
        })
        .insert_header((header::CACHE_CONTROL, "private, no-store"))
        .body(zip))
}
