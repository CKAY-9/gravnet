"use client";

import { useServerCameOnline } from "@/lib/live";
import styles from "./home.module.scss";

/** A server card's Online/Offline pill: as of the page render, until the server comes online. */
export function ServerStatus({ serverId, online: rendered }: { serverId: number; online: boolean }) {
  const online = useServerCameOnline(serverId) || rendered;
  return (
    <span className={`${styles.serverStatus} ${online ? styles.online : ""}`}>
      <span className={styles.dot} aria-hidden />
      {online ? "Online" : "Offline"}
    </span>
  );
}
