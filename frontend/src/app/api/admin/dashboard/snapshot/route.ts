import axios from "axios";
import { getDashboardSnapshot } from "@/lib/admin";

/**
 * Staff: the admin dashboard's charts as a zip of CSV files, for its "Download snapshot"
 * button. The backend checks Admin Access. Proxied because the browser can't reach the
 * backend.
 */
export async function GET() {
  const noStore = { "Cache-Control": "private, no-store" };
  try {
    const { zip, disposition } = await getDashboardSnapshot();
    return new Response(zip, {
      headers: { ...noStore, "Content-Type": "application/zip", "Content-Disposition": disposition },
    });
  } catch (err) {
    const status = axios.isAxiosError(err) ? err.response?.status : undefined;
    if (status) {
      return new Response(status === 401 || status === 403 ? "You can't download this." : "Download failed.", {
        status,
        headers: { ...noStore, "Content-Type": "text/plain; charset=utf-8" },
      });
    }
    // Log only the message: the axios error carries the request config, including the token.
    console.error("Failed to download the dashboard snapshot:", err instanceof Error ? err.message : err);
    return new Response("Couldn't reach the server.", {
      status: 502,
      headers: { ...noStore, "Content-Type": "text/plain; charset=utf-8" },
    });
  }
}
