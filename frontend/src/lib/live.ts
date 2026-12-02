import { useEffect, useEffectEvent, useState, useSyncExternalStore } from "react";
import { publicApiUrl } from "./config";

/*
 * Live updates (docs/LIVE_UPDATES.md): one websocket per tab to the backend's `/live`,
 * shared by every component that listens. The browser connects to the backend directly,
 * logged in by the auth cookie (the Next.js server can't hold websockets open).
 *
 * Events only say what changed; listeners refetch through the usual `/api` routes. While a
 * logged-in socket is up, the badges and the open chat stop polling (`useLiveSignedIn`), and
 * they fall back to polling whenever it is down. Every (re)connection starts with `resync`,
 * since events may have been missed while it was down or before it first opened, and so does
 * a listener joining an open socket. Events are held while the tab is hidden and passed on
 * once it is visible again (see `deliver`).
 */

export type LiveEvent =
  /** The user's notifications changed: one arrived, or some were read or deleted. */
  | { type: "notifications" }
  /** A message in the user's chat with `user_id`, sent by either of them. */
  | { type: "message.new"; user_id: number; message_id: number }
  /** The user read or deleted their chat with `user_id`, in another tab or device. */
  | { type: "chat.changed"; user_id: number }
  /** Server `server_id` came online. */
  | { type: "server.online"; server_id: number }
  /** Events may have been missed: refetch everything shown. */
  | { type: "resync" };

type Listener = (event: LiveEvent) => void;

type Status = {
  /** The socket is open and the backend has said hello. */
  connected: boolean;
  /** Who the socket is logged in as; `null` when logged out (or not connected). */
  userId: number | null;
};

const DISCONNECTED: Status = { connected: false, userId: null };

/** The backend's close code for a login that ended (expired or logged out). */
const SESSION_ENDED = 4001;

/** Reconnect delays: doubling from the first to the last, with jitter. */
const RETRY_MIN_MS = 1_000;
const RETRY_MAX_MS = 30_000;

/**
 * How long the socket stays open with no listeners. Navigating between pages unmounts one
 * page's listeners before the next page's mount, which shouldn't cost a reconnect.
 */
const IDLE_CLOSE_MS = 10_000;

const listeners = new Set<Listener>();
const statusListeners = new Set<() => void>();
let status: Status = DISCONNECTED;
let socket: WebSocket | null = null;
let retryMs = RETRY_MIN_MS;
let retryTimer: number | undefined;
let idleTimer: number | undefined;

function liveUrl(): string {
  return `${publicApiUrl.replace(/^http/, "ws").replace(/\/$/, "")}/live`;
}

function setStatus(next: Status) {
  if (next.connected === status.connected && next.userId === status.userId) return;
  status = next;
  statusListeners.forEach((l) => l());
}

function emit(event: LiveEvent) {
  // A copy: a listener may unsubscribe while being called.
  [...listeners].forEach((l) => l(event));
}

/** Events held back (see `deliver`); more than this become one `resync`. */
const MAX_HELD = 50;
let held: LiveEvent[] = [];

/**
 * Passes `event` on, or holds it while the tab is hidden: hidden tabs make no requests, as
 * when polling. Every backend request marks the user online, and an open chat marks what it
 * fetches as read, which nobody has seen yet.
 */
function deliver(event: LiveEvent) {
  if (document.visibilityState !== "hidden") {
    emit(event);
  } else if (event.type === "resync" || held.length >= MAX_HELD || held.some((e) => e.type === "resync")) {
    held = [{ type: "resync" }];
  } else {
    held.push(event);
  }
}

function onVisibilityChange() {
  if (document.visibilityState === "hidden") return;
  const events = held;
  held = [];
  events.forEach(emit);
}

function connect() {
  window.clearTimeout(retryTimer);
  retryTimer = undefined;
  if (socket || typeof WebSocket === "undefined") return;

  let ws: WebSocket;
  try {
    ws = new WebSocket(liveUrl());
  } catch {
    scheduleReconnect();
    return;
  }
  socket = ws;

  ws.onmessage = (e) => {
    let data: unknown;
    try {
      data = JSON.parse(String(e.data));
    } catch {
      return;
    }
    if (!data || typeof data !== "object" || !("type" in data)) return;
    if (data.type === "hello") {
      const userId = "user_id" in data && typeof data.user_id === "number" ? data.user_id : null;
      retryMs = RETRY_MIN_MS;
      setStatus({ connected: true, userId });
      // Anything since the page rendered, or while disconnected, may have been missed.
      deliver({ type: "resync" });
      return;
    }
    // Unknown types (from a newer backend) are passed on; listeners ignore them.
    deliver(data as LiveEvent);
  };

  ws.onclose = (e) => {
    if (socket !== ws) return;
    socket = null;
    setStatus(DISCONNECTED);
    if (listeners.size === 0) return;
    // A login that ended reconnects at once: logged out, or with a newer cookie.
    if (e.code === SESSION_ENDED) {
      retryMs = RETRY_MIN_MS;
      connect();
    } else {
      scheduleReconnect();
    }
  };
}

function scheduleReconnect() {
  if (retryTimer !== undefined || listeners.size === 0) return;
  const delay = retryMs / 2 + Math.random() * (retryMs / 2);
  retryMs = Math.min(retryMs * 2, RETRY_MAX_MS);
  retryTimer = window.setTimeout(() => {
    retryTimer = undefined;
    connect();
  }, delay);
}

function disconnect() {
  window.clearTimeout(retryTimer);
  retryTimer = undefined;
  const ws = socket;
  socket = null;
  ws?.close();
  setStatus(DISCONNECTED);
  // The next connection starts with a resync anyway.
  held = [];
}

/** Back online: retry now rather than after the backoff. */
function onOnline() {
  if (!socket && listeners.size > 0) {
    retryMs = RETRY_MIN_MS;
    connect();
  }
}

/** Calls `listener` with every event; connects if this is the first. Returns the unsubscribe. */
export function subscribeLive(listener: Listener): () => void {
  listeners.add(listener);
  window.clearTimeout(idleTimer);
  if (listeners.size === 1) {
    window.addEventListener("online", onOnline);
    document.addEventListener("visibilitychange", onVisibilityChange);
  }
  if (status.connected) {
    // Joining an open socket (e.g. a page reached by client-side navigation): events since
    // its data was rendered went by. Otherwise the connection's hello resyncs everyone.
    queueMicrotask(() => {
      if (!listeners.has(listener)) return;
      if (document.visibilityState === "hidden") held = [{ type: "resync" }];
      else listener({ type: "resync" });
    });
  }
  connect();
  return () => {
    listeners.delete(listener);
    if (listeners.size > 0) return;
    window.removeEventListener("online", onOnline);
    document.removeEventListener("visibilitychange", onVisibilityChange);
    window.clearTimeout(idleTimer);
    idleTimer = window.setTimeout(() => {
      if (listeners.size === 0) disconnect();
    }, IDLE_CLOSE_MS);
  };
}

function subscribeStatus(listener: () => void): () => void {
  statusListeners.add(listener);
  return () => statusListeners.delete(listener);
}

/**
 * Calls `onEvent` with every live event while mounted and `enabled` (the latest `onEvent`,
 * without resubscribing).
 */
export function useLiveEvents(onEvent: Listener, enabled = true) {
  const handle = useEffectEvent(onEvent);
  useEffect(() => (enabled ? subscribeLive((event) => handle(event)) : undefined), [enabled]);
}

/**
 * Whether a socket logged in as someone is up, so the user's own events arrive and polling
 * can stop. False while connecting, disconnected or logged out, and during server render.
 */
export function useLiveSignedIn(): boolean {
  return useSyncExternalStore(
    subscribeStatus,
    () => status.connected && status.userId !== null,
    () => false,
  );
}

/**
 * Whether server `serverId` has come online since the page rendered. Only the coming online
 * is pushed (docs/LIVE_UPDATES.md), so a server that goes offline shows as online until the
 * page is reloaded, as it did before.
 */
export function useServerCameOnline(serverId: number): boolean {
  const [online, setOnline] = useState(false);
  useLiveEvents((event) => {
    if (event.type === "server.online" && event.server_id === serverId) setOnline(true);
  }, !online);
  return online;
}

/**
 * `list` (newest first) after refetching its first page as `head`, for lists that only fetch
 * older pages themselves. The head replaces every loaded row from its last one up, so a row
 * deleted elsewhere drops out and one that moved up appears once; loaded rows older than
 * that are kept. A head without a next page (`complete`) is the whole list.
 *
 * The list's "Load more" cursor can stay as it is (or become `null` with a complete head):
 * it points past rows that are either kept or now in the head, and loading a page merges
 * rows already shown rather than repeating them.
 */
export function replaceHead<T>(
  list: T[],
  head: T[],
  complete: boolean,
  key: (row: T) => number,
  isOlder: (a: T, b: T) => boolean,
): T[] {
  const last = head.at(-1);
  if (complete || !last) return head;
  const inHead = new Set(head.map(key));
  return [...head, ...list.filter((row) => !inHead.has(key(row)) && isOlder(row, last))];
}

/** Whether `(at, id)` sorts before `(otherAt, otherId)`: older, newest-first lists' order. */
export function olderThan(at: string, id: number, otherAt: string, otherId: number): boolean {
  const a = Date.parse(at);
  const b = Date.parse(otherAt);
  return a < b || (a === b && id < otherId);
}
