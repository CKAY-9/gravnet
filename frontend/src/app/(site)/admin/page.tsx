import { Suspense, type ReactNode } from "react";
import { StatCard, StatCardSkeleton } from "@/components/StatCard";
import { TrendChart } from "@/components/TrendChart";
import { getAdminStats, getDashboardCharts } from "@/lib/admin";
import { requirePermission } from "@/lib/auth";
import { Permission } from "@/lib/permissions";
import { formatMoney } from "@/lib/storeEnums";
import type { ChartMetric, ChartSeries, DashboardCharts } from "@/lib/types";
import styles from "./admin.module.scss";

// No title of its own: the admin layout's "Admin" is the dashboard's.

export default function AdminDashboard() {
  return (
    // The permission check reads the session cookie, so it runs behind the boundary.
    <Suspense fallback={<DashboardSkeleton />}>
      <Dashboard />
    </Suspense>
  );
}

async function Dashboard() {
  await requirePermission(Permission.AdminAccess);
  // Headline numbers are live; the charts are read as the backend last collected them.
  const [stats, charts] = await Promise.all([getAdminStats(), getDashboardCharts()]);

  return (
    <>
      <div className={styles.toolbar}>
        <a className={styles.download} href="/api/admin/dashboard/snapshot" download>
          Download snapshot
        </a>
        <p className={styles.toolbarNote}>
          Charts update as each window closes{lastUpdate(charts)}. Times are UTC.
        </p>
      </div>

      <section className={styles.section} aria-labelledby="users-heading">
        <h2 id="users-heading" className={styles.sectionTitle}>
          Users
        </h2>
        <dl className={styles.charts}>
          <ChartCard
            label="Registered users"
            value={stats.users.registered.toLocaleString("en")}
            detail="Total at the end of each day, past 7 days"
          >
            <Chart metric="registered_users" charts={charts} title="Registered users at the end of each day" />
          </ChartCard>
          <ChartCard
            label="Active users"
            value={stats.users.active.toLocaleString("en")}
            detail="Online right now; chart: users on the site each hour, past 24 hours"
          >
            <Chart metric="active_users" charts={charts} title="Users on the site each hour" />
          </ChartCard>
        </dl>
      </section>

      <section className={styles.section} aria-labelledby="forum-heading">
        <h2 id="forum-heading" className={styles.sectionTitle}>
          Forum
        </h2>
        <dl className={styles.stats}>
          <StatCard label="Posts" value={stats.forum.posts_week} detail="Past 7 days" />
        </dl>
      </section>

      <section className={styles.section} aria-labelledby="store-heading">
        <h2 id="store-heading" className={styles.sectionTitle}>
          Store
        </h2>
        <dl className={styles.charts}>
          <ChartCard
            label="Purchases"
            value={stats.store.purchases_week.toLocaleString("en")}
            detail="Past 7 days; chart: per 6 hours"
          >
            <Chart metric="purchases" charts={charts} title="Purchases per 6 hours" />
          </ChartCard>
          <ChartCard
            label="Income"
            value={
              stats.store.income_week.length === 0
                ? formatMoney(0, charts.currency)
                : stats.store.income_week.map(({ currency, amount }) => formatMoney(amount, currency)).join(" + ")
            }
            detail={`Past 7 days, excluding refunds; chart: per 6 hours in ${charts.currency.toUpperCase()}, at each day's exchange rate`}
          >
            <Chart metric="income" charts={charts} title={`Income per 6 hours in ${charts.currency.toUpperCase()}`} />
          </ChartCard>
        </dl>
      </section>
    </>
  );
}

function ChartCard({ label, value, detail, children }: { label: string; value: string; detail: string; children: ReactNode }) {
  return (
    <div className={styles.chartCard}>
      <dt className={styles.chartLabel}>{label}</dt>
      <dd className={styles.chartValue}>{value}</dd>
      <dd className={styles.chartDetail}>{detail}</dd>
      <dd className={styles.chartBody}>{children}</dd>
    </div>
  );
}

function Chart({ metric, charts, title }: { metric: ChartMetric; charts: DashboardCharts; title: string }) {
  const series: ChartSeries = charts[metric];
  return <TrendChart metric={metric} series={series} currency={charts.currency} title={title} />;
}

const timeFormat = new Intl.DateTimeFormat("en", {
  timeZone: "UTC",
  month: "short",
  day: "numeric",
  hour: "2-digit",
  minute: "2-digit",
  hourCycle: "h23",
});

/** ", last at Dec 2, 16:00", from the most recently collected chart. */
function lastUpdate(charts: DashboardCharts): string {
  const times = [charts.purchases, charts.income, charts.active_users, charts.registered_users]
    .map((s) => s.updated_at)
    .filter((t): t is string => t !== null)
    .map((t) => new Date(t).getTime());
  return times.length === 0 ? "" : `, last at ${timeFormat.format(Math.max(...times))}`;
}

function DashboardSkeleton() {
  return (
    <dl className={styles.stats} aria-label="Loading statistics">
      <StatCardSkeleton label="Registered users" />
      <StatCardSkeleton label="Active users" />
    </dl>
  );
}
