import { getStoredToken } from "./client";
import { createSseParser, type ConsoleSseKind } from "./sseParser.ts";

export type { ConsoleSseKind } from "./sseParser.ts";

export const SSE_READ_TIMEOUT_MS = 50_000;
const INITIAL_BACKOFF_MS = 2000;

export interface ConsoleSseHandlers {
  onEvent: (kind: ConsoleSseKind) => void;
  onStatusChange?: (connected: boolean) => void;
}

/**
 * Connects to `GET /api/console/events` using `fetch` + `ReadableStream` so the
 * Bearer token stays strictly in the `Authorization` header (never in URL query logs).
 * Automatically reconnects with capped exponential backoff until the returned cleanup runs.
 */
export function subscribeConsoleEvents(handlers: ConsoleSseHandlers): () => void {
  let connected = false;
  let controller: AbortController | null = null;
  let readTimer: number | undefined;
  let retryTimer: number | undefined;
  let backoffMs = INITIAL_BACKOFF_MS;

  const scheduleReconnect = () => {
    connected = false;
    window.clearTimeout(readTimer);
    controller?.abort();
    const delay = Math.round(backoffMs * (0.75 + Math.random() * 0.5));
    retryTimer = window.setTimeout(connect, delay);
    backoffMs = Math.min(backoffMs * 2, 15_000);
    handlers.onStatusChange?.(false);
  };

  const connect = async () => {
    const token = getStoredToken();
    if (!token) {
      handlers.onStatusChange?.(false);
      return;
    }

    controller = new AbortController();
    // A superseded fetch or read can settle after a new connection has started.
    const { signal } = controller;
    const onStreamError = (error: unknown) => {
      if (signal.aborted) return;
      console.warn("Console event stream interrupted", error);
      scheduleReconnect();
    };
    const resp = await fetch("/api/console/events", {
      method: "GET",
      headers: {
        Authorization: `Bearer ${token}`,
        Accept: "text/event-stream",
      },
      cache: "no-store",
      signal,
    }).catch(onStreamError);

    if (!resp || signal.aborted) return;
    if (!resp.ok || !resp.body) {
      if (resp.status === 401 || resp.status === 403) {
        handlers.onStatusChange?.(false);
      } else {
        scheduleReconnect();
      }
      return;
    }

    connected = true;
    backoffMs = INITIAL_BACKOFF_MS;
    handlers.onStatusChange?.(true);

    const reader = resp.body.getReader();
    const decoder = new TextDecoder();
    const parse = createSseParser(handlers.onEvent);
    while (!signal.aborted) {
      // Even a keepalive comment (every 20s) proves the connection is alive.
      readTimer = window.setTimeout(scheduleReconnect, SSE_READ_TIMEOUT_MS);
      const chunk = await reader.read().catch(onStreamError);
      if (!chunk || signal.aborted) return;
      window.clearTimeout(readTimer);
      if (chunk.done) {
        scheduleReconnect();
        return;
      }
      try {
        parse(decoder.decode(chunk.value, { stream: true }));
      } catch (error) {
        if (!(error instanceof RangeError)) throw error;
        onStreamError(error);
      }
    }
  };

  const onOnline = () => {
    if (connected) return;
    window.clearTimeout(retryTimer);
    controller?.abort();
    backoffMs = INITIAL_BACKOFF_MS;
    void connect();
  };

  window.addEventListener("online", onOnline);
  void connect();

  return () => {
    window.removeEventListener("online", onOnline);
    window.clearTimeout(retryTimer);
    window.clearTimeout(readTimer);
    controller?.abort();
    handlers.onStatusChange?.(false);
  };
}
