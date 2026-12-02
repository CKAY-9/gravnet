"use client";

import { useId, useState, type KeyboardEvent, type PointerEvent } from "react";
import { formatMoney, minorUnitDigits } from "@/lib/storeEnums";
import type { ChartMetric, ChartPoint, ChartSeries } from "@/lib/types";
import styles from "./TrendChart.module.scss";

type Props = {
  metric: ChartMetric;
  series: ChartSeries;
  /** Income's currency. */
  currency?: string;
  /** Says what's plotted, e.g. "Purchases per 6 hours". Names the chart for screen readers. */
  title: string;
};

// The plot is drawn in a 1000×100 box stretched over the card; strokes don't scale with it.
const W = 1000;
const H = 100;

/**
 * A single-series line chart of one dashboard metric: a crosshair tooltip on hover and
 * keyboard focus, the latest value at the line's end, and a table view. Windows that weren't
 * collected break the line. Times are UTC, like the windows.
 */
export function TrendChart({ metric, series, currency = "usd", title }: Props) {
  const [active, setActive] = useState<number | null>(null);
  const tableId = useId();
  const points = series.points;
  const n = points.length;
  const money = metric === "income";

  if (n === 0 || points.every((p) => p.value === null)) {
    return (
      <p className={styles.empty}>
        Nothing collected yet. Points appear as their windows close.
      </p>
    );
  }

  const values = points.map((p) => (p.value === null ? null : money ? p.value / 10 ** minorUnitDigits(currency) : p.value));
  const ticks = niceTicks(Math.max(0, ...values.map((v) => v ?? 0)), !money);
  const top = ticks[ticks.length - 1];
  const x = (i: number) => ((i + 0.5) / n) * W;
  const y = (v: number) => H - (v / top) * H;

  const runs = segments(values);
  const lastIndex = lastCollected(values);
  const formatValue = (p: ChartPoint) => (p.value === null ? "Not collected" : money ? formatMoney(p.value, currency) : p.value.toLocaleString("en"));
  const formatTick = (v: number) => (money ? compactMoney(v, currency) : compactNumber(v));

  const onPointerMove = (e: PointerEvent<HTMLDivElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const i = Math.floor(((e.clientX - rect.left) / rect.width) * n);
    setActive(Math.min(n - 1, Math.max(0, i)));
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const moves: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, Home: -n, End: n };
    if (!(e.key in moves)) return;
    e.preventDefault();
    setActive((i) => Math.min(n - 1, Math.max(0, (i ?? lastIndex) + moves[e.key])));
  };

  const hovered = active === null ? null : points[active];
  const hoveredValue = active === null ? null : values[active];

  return (
    <div className={styles.chart}>
      <div className={styles.yAxis} aria-hidden>
        {ticks.map((t) => (
          <span key={t} style={{ top: `${(y(t) / H) * 100}%` }}>
            {formatTick(t)}
          </span>
        ))}
      </div>

      <div
        className={styles.plot}
        role="group"
        tabIndex={0}
        aria-label={`${title}. Use the arrow keys to read each point, or open the table.`}
        aria-describedby={tableId}
        onPointerMove={onPointerMove}
        onPointerLeave={() => setActive(null)}
        onFocus={() => setActive((i) => i ?? lastIndex)}
        onBlur={() => setActive(null)}
        onKeyDown={onKeyDown}
      >
        <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" className={styles.svg} aria-hidden>
          {ticks.map((t) => (
            <line key={t} x1={0} x2={W} y1={y(t)} y2={y(t)} className={t === 0 ? styles.baseline : styles.grid} />
          ))}
          {runs.map(([from, to]) => {
            const line = range(from, to).map((i) => `${x(i)},${y(values[i]!)}`).join(" L");
            return (
              <g key={from}>
                <path d={`M${x(from)},${H} L${line} L${x(to)},${H} Z`} className={styles.area} />
                <path d={`M${line}`} className={styles.line} />
              </g>
            );
          })}
          {active !== null && <line x1={x(active)} x2={x(active)} y1={0} y2={H} className={styles.crosshair} />}
        </svg>

        {/* Dots are HTML so the stretched SVG doesn't squash them. */}
        {runs
          .filter(([from, to]) => from === to && from !== lastIndex)
          .map(([i]) => (
            <span key={i} className={`${styles.dot} ${styles.lone}`} style={dotPosition(x(i), y(values[i]!))} />
          ))}
        <span className={styles.dot} style={dotPosition(x(lastIndex), y(values[lastIndex]!))} />
        {lastIndex === n - 1 && (
          <span className={styles.endLabel} style={{ top: `${y(values[lastIndex]!)}%` }}>
            {formatValue(points[lastIndex])}
          </span>
        )}
        {hovered && hoveredValue !== null && hoveredValue !== undefined && active !== lastIndex && (
          <span className={styles.dot} style={dotPosition(x(active!), y(hoveredValue))} />
        )}

        {hovered && (
          <div className={styles.tooltip} style={tooltipPosition(active!, n)} role="status">
            <strong className={styles.tooltipValue}>
              <span className={styles.key} aria-hidden />
              {formatValue(hovered)}
            </strong>
            <span>{windowLabel(hovered.start, series.step_seconds)}</span>
            {detailText(metric, hovered) && <span>{detailText(metric, hovered)}</span>}
          </div>
        )}
      </div>

      <div className={styles.xAxis} aria-hidden>
        {xLabels(points, series.step_seconds).map(({ index, label, centered }) => (
          <span key={index} style={{ left: `${((index + (centered ? 0.5 : 0)) / n) * 100}%` }}>
            {label}
          </span>
        ))}
      </div>

      <details className={styles.table}>
        <summary>Table</summary>
        <table id={tableId}>
          <caption className={styles.visuallyHidden}>{title} (UTC)</caption>
          <thead>
            <tr>
              <th scope="col">Window (UTC)</th>
              <th scope="col">{money ? `Income (${currency.toUpperCase()})` : "Value"}</th>
              {(metric === "income" || metric === "registered_users") && (
                <th scope="col">{metric === "income" ? "By store currency" : "New"}</th>
              )}
            </tr>
          </thead>
          <tbody>
            {points.map((p) => (
              <tr key={p.start}>
                <td>{windowLabel(p.start, series.step_seconds)}</td>
                <td>{formatValue(p)}</td>
                {(metric === "income" || metric === "registered_users") && <td>{detailText(metric, p) ?? "—"}</td>}
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}

/** Index of the latest collected point (the chart has at least one). */
function lastCollected(values: (number | null)[]): number {
  for (let i = values.length - 1; i >= 0; i--) if (values[i] !== null) return i;
  return 0;
}

/** Runs of consecutive collected points, as [first, last] indexes. */
function segments(values: (number | null)[]): [number, number][] {
  const runs: [number, number][] = [];
  values.forEach((v, i) => {
    if (v === null) return;
    const last = runs[runs.length - 1];
    if (last && last[1] === i - 1) last[1] = i;
    else runs.push([i, i]);
  });
  return runs;
}

function range(from: number, to: number): number[] {
  return Array.from({ length: to - from + 1 }, (_, k) => from + k);
}

/** Clean axis ticks from 0 to at least `max`: 3 or 4 steps of 1, 2 or 5 × 10ⁿ. */
function niceTicks(max: number, integers: boolean): number[] {
  if (max <= 0) return [0, 1];
  const rough = max / 3;
  const magnitude = 10 ** Math.floor(Math.log10(rough));
  let step = [1, 2, 5, 10].map((m) => m * magnitude).find((s) => s >= rough) ?? 10 * magnitude;
  if (integers) step = Math.max(1, Math.round(step));
  const count = Math.ceil(max / step);
  return Array.from({ length: count + 1 }, (_, i) => Number((i * step).toPrecision(12)));
}

function compactNumber(v: number): string {
  return v >= 10_000 ? new Intl.NumberFormat("en", { notation: "compact" }).format(v) : v.toLocaleString("en");
}

function compactMoney(v: number, currency: string): string {
  return new Intl.NumberFormat("en", {
    style: "currency",
    currency: currency.toUpperCase(),
    notation: v >= 10_000 ? "compact" : "standard",
    maximumFractionDigits: v < 10 && v % 1 !== 0 ? 2 : 0,
  }).format(v);
}

const utc = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat("en", { timeZone: "UTC", ...options });
const dayFormat = utc({ month: "short", day: "numeric" });
const timeFormat = utc({ hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

/** e.g. "Dec 2, 06:00–12:00" or, for a day, "Dec 2". */
function windowLabel(start: string, stepSeconds: number): string {
  const from = new Date(start);
  if (stepSeconds >= 86_400) return dayFormat.format(from);
  const to = new Date(from.getTime() + stepSeconds * 1000);
  return `${dayFormat.format(from)}, ${timeFormat.format(from)}–${timeFormat.format(to).replace(/^00:00$/, "24:00")}`;
}

/** At most this many x-axis labels, so they fit side by side in a narrow card. */
const MAX_X_LABELS = 4;

/**
 * X-axis labels: days (at midnight) for 6-hour windows, every 6 hours for hourly ones, days
 * (centered on them) for daily ones; every other one when there are too many.
 */
function xLabels(points: ChartPoint[], stepSeconds: number): { index: number; label: string; centered: boolean }[] {
  const labels = points.flatMap((p, index): { index: number; label: string; centered: boolean }[] => {
    const start = new Date(p.start);
    if (stepSeconds >= 86_400) return [{ index, label: dayFormat.format(start), centered: true }];
    if (stepSeconds >= 21_600) {
      return start.getUTCHours() === 0 && index > 0 ? [{ index, label: dayFormat.format(start), centered: false }] : [];
    }
    return start.getUTCHours() % 6 === 0 && index > 0 ? [{ index, label: timeFormat.format(start), centered: false }] : [];
  });
  const every = Math.ceil(labels.length / MAX_X_LABELS);
  // Keep the latest label, counting back from it.
  return labels.filter((_, k) => (labels.length - 1 - k) % every === 0);
}

/** The secondary line of a point: income per store currency, or new users. */
function detailText(metric: ChartMetric, p: ChartPoint): string | undefined {
  if (metric === "registered_users" && p.detail?.new !== undefined) return `+${p.detail.new.toLocaleString("en")} new`;
  if (metric === "income" && p.detail?.by_currency) {
    const parts = Object.entries(p.detail.by_currency).map(([cur, minor]) => formatMoney(minor, cur));
    // Only worth a line when there was a conversion.
    if (parts.length > 1 || Object.keys(p.detail.by_currency).some((c) => c !== p.detail?.currency)) return parts.join(" + ");
  }
  return undefined;
}

function dotPosition(px: number, py: number) {
  return { left: `${(px / W) * 100}%`, top: `${(py / H) * 100}%` };
}

/** Beside the crosshair, on whichever side has room. */
function tooltipPosition(index: number, n: number) {
  const left = ((index + 0.5) / n) * 100;
  return left > 60 ? { right: `calc(${100 - left}% + 10px)` } : { left: `calc(${left}% + 10px)` };
}
