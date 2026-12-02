-- Admin dashboard charts (see docs/ADMIN.md and src/dashboard.rs). A background task writes a
-- point per closed time window; the dashboard reads them as stored and never computes them
-- on request.
CREATE TABLE dashboard_points (
    -- purchases | income | active_users | registered_users
    metric       TEXT        NOT NULL,
    -- Start of the window (UTC, aligned to its size: an hour, 6 hours or a day).
    bucket_start TIMESTAMPTZ NOT NULL,
    -- Receipts, income in minor units of `detail.currency`, or users.
    value        BIGINT      NOT NULL,
    -- Metric-specific extras: income per original currency, new users in the day.
    detail       JSONB,
    collected_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (metric, bucket_start)
);

-- Daily reference rates (ECB, through Frankfurter) for converting income into the dashboard
-- currency. A rate fetched after its day was over is final; one fetched during the day may
-- stand in the previous day's (not published yet) and is fetched again.
CREATE TABLE exchange_rates (
    day        DATE        NOT NULL,
    -- The dashboard currency, lowercase.
    base       TEXT        NOT NULL,
    currency   TEXT        NOT NULL,
    -- Units of `currency` one unit of `base` buys.
    rate       NUMERIC     NOT NULL CHECK (rate > 0),
    fetched_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (base, currency, day)
);
