import { getStoredToken } from "./client";
import { createSseParser, type ConsoleSseKind } from "./sseParser";

export type { ConsoleSseKind } from "./sseParser";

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
  let closed = false;
  let controller: AbortController | null = null;
  let retryTimer: number | null = null;
  let backoffMs = 2000;

  const scheduleReconnect = () => {
    if (closed) return;
    handlers.onStatusChange?.(false);
    if (retryTimer !== null) window.clearTimeout(retryTimer);
    retryTimer = window.setTimeout(() => {
      retryTimer = null;
      void connect();
    }, backoffMs);
    backoffMs = Math.min(backoffMs * 2, 15_000);
  };

  const connect = async () => {
    if (closed) return;
    const token = getStoredToken();
    if (!token) {
      handlers.onStatusChange?.(false);
      return;
    }

    controller = new AbortController();
    try {
      const resp = await fetch("/api/console/events", {
        method: "GET",
        headers: {
          Authorization: `Bearer ${token}`,
          Accept: "text/event-stream",
        },
        cache: "no-store",
        signal: controller.signal,
      });

      if (closed) return;
      if (!resp.ok || !resp.body) {
        if (resp.status === 401 || resp.status === 403) {
          handlers.onStatusChange?.(false);
          return;
        }
        scheduleReconnect();
        return;
      }

      backoffMs = 2000;
      handlers.onStatusChange?.(true);

      const reader = resp.body.getReader();
      const decoder = new TextDecoder();
      const parse = createSseParser(handlers.onEvent);
      while (!closed) {
        const { done, value } = await reader.read();
        if (closed || done) break;
        parse(decoder.decode(value, { stream: true }));
      }

      if (!closed) {
        scheduleReconnect();
      }
    } catch {
      controller?.abort();
      if (!closed) {
        scheduleReconnect();
      }
    }
  };

  void connect();

  return () => {
    closed = true;
    if (retryTimer !== null) {
      window.clearTimeout(retryTimer);
      retryTimer = null;
    }
    if (controller) {
      controller.abort();
      controller = null;
    }
    handlers.onStatusChange?.(false);
  };
}
