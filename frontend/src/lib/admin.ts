import "server-only";
import { connection } from "next/server";
import { authHeaders } from "./auth";
import { backend } from "./backend";
import type { AdminStats, DashboardCharts } from "./types";

/**
 * Dashboard statistics. The backend requires Admin Access, so call `requirePermission`
 * first. Request-time, so render anything that uses this inside a `<Suspense>` boundary.
 */
export async function getAdminStats(): Promise<AdminStats> {
  // Axios reads the clock, which prerendering forbids.
  await connection();
  const { data } = await backend.get<AdminStats>("/admin/stats", { headers: await authHeaders() });
  return data;
}

/**
 * The dashboard's charts, as last collected by the backend (never computed on request).
 * Same requirements as `getAdminStats`.
 */
export async function getDashboardCharts(): Promise<DashboardCharts> {
  await connection();
  const { data } = await backend.get<DashboardCharts>("/admin/stats/charts", { headers: await authHeaders() });
  return data;
}

/**
 * The charts as a zip of CSV files, with the file name the backend gave it. Throws the axios
 * error on failure (401/403 without Admin Access).
 */
export async function getDashboardSnapshot(): Promise<{ zip: ArrayBuffer; disposition: string }> {
  await connection();
  const response = await backend.get<ArrayBuffer>("/admin/stats/snapshot", {
    headers: await authHeaders(),
    responseType: "arraybuffer",
  });
  return {
    zip: response.data,
    disposition: String(response.headers["content-disposition"] ?? 'attachment; filename="dashboard.zip"'),
  };
}
