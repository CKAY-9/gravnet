"use client";

import { useServerCameOnline } from "@/lib/live";
import type { ServerStatus } from "@/lib/servers";
import styles from "./servers.module.scss";

const LABELS: Record<ServerStatus, string> = {
  unlinked: "Not linked",
  waiting: "Waiting for heartbeat",
  online: "Online",
  offline: "Offline",
};

/** A server's status as of the page render, switching to online when it comes online. */
export function StatusBadge({ serverId, status: rendered }: { serverId: number; status: ServerStatus }) {
  const status = useServerCameOnline(serverId) ? "online" : rendered;
  return (
    <span className={`${styles.status} ${styles[status]}`}>
      <span className={styles.dot} aria-hidden />
      {LABELS[status]}
    </span>
  );
}
