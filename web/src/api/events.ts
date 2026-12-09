import { getStoredToken } from "./client";

export type ConsoleSseKind = "hello" | "devices" | "conns" | "relays" | "audits" | "all";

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
      let buffer = "";

      while (!closed) {
        const { done, value } = await reader.read();
        if (done) break;
        buffer += decoder.decode(value, { stream: true });

        let sepIdx = buffer.indexOf("\n\n");
        while (sepIdx !== -1) {
          const rawBlock = buffer.slice(0, sepIdx);
          buffer = buffer.slice(sepIdx + 2);
          sepIdx = buffer.indexOf("\n\n");

          const dataLines: string[] = [];
          for (const rawLine of rawBlock.split(/\r?\n/)) {
            if (rawLine.startsWith("data:")) {
              dataLines.push(rawLine.slice(5).trimStart());
            }
          }
          if (dataLines.length === 0) continue;
          try {
            const parsed = JSON.parse(dataLines.join("\n")) as { kind?: string };
            const kind = parsed.kind as ConsoleSseKind | undefined;
            if (
              kind === "hello" ||
              kind === "devices" ||
              kind === "conns" ||
              kind === "relays" ||
              kind === "audits" ||
              kind === "all"
            ) {
              handlers.onEvent(kind);
            }
          } catch {
            // Ignore keep-alive comments or partial non-JSON lines
          }
        }
      }

      if (!closed) {
        scheduleReconnect();
      }
    } catch {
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
