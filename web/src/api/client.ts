import { translate } from "../i18n";

export const TOKEN_STORAGE_KEY = "rd_console_token";

let sessionGeneration = 0;
const sessionListeners = new Set<() => void>();

function advanceSessionGeneration(): void {
  sessionGeneration++;
  for (const listener of sessionListeners) {
    listener();
  }
}

export function onSessionChange(callback: () => void): () => void {
  sessionListeners.add(callback);
  return () => {
    sessionListeners.delete(callback);
  };
}

export function sessionSnapshot() {
  return { token: getStoredToken(), generation: sessionGeneration };
}

export function isCurrentSession(snapshot: ReturnType<typeof sessionSnapshot>): boolean {
  return sessionGeneration === snapshot.generation && getStoredToken() === snapshot.token;
}

type UnauthorizedHandler = () => void;
let unauthorizedHandler: UnauthorizedHandler | null = null;

export function setUnauthorizedHandler(handler: UnauthorizedHandler | null): void {
  unauthorizedHandler = handler;
}

export function onSessionStorageChange(callback: () => void) {
  const onStorage = (event: StorageEvent) => {
    if (event.key !== TOKEN_STORAGE_KEY && event.key !== null) return;
    if (event.storageArea && event.storageArea !== window.localStorage) return;
    advanceSessionGeneration();
    callback();
  };
  window.addEventListener("storage", onStorage);
  return () => window.removeEventListener("storage", onStorage);
}

export function getStoredToken(): string {
  try {
    return localStorage.getItem(TOKEN_STORAGE_KEY) || "";
  } catch {
    return "";
  }
}

export function setStoredToken(token: string): void {
  try {
    localStorage.setItem(TOKEN_STORAGE_KEY, token);
  } catch {
    throw new Error(translate("api.storageFailed"));
  }
  advanceSessionGeneration();
}

export function clearStoredToken(): void {
  try {
    localStorage.removeItem(TOKEN_STORAGE_KEY);
  } catch {
    // Ignore storage errors
  }
  advanceSessionGeneration();
}

export class ApiError extends Error {
  readonly status: number;
  readonly retryAfter?: number;

  constructor(message: string, status: number, retryAfter?: number) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.retryAfter = retryAfter;
  }
}

export interface ApiFetchOptions {
  method?: "GET" | "POST" | "PUT" | "DELETE" | "PATCH";
  body?: unknown;
  skipAuth?: boolean;
  skipUnauthorizedEvent?: boolean;
  signal?: AbortSignal;
  credentials?: RequestCredentials;
}

const SKIP_UNAUTH_PATHS = [
  "/api/login",
  "/api/console/change-password",
  "/api/console/setup/",
];

function shouldTriggerUnauthorized(path: string, opts: ApiFetchOptions): boolean {
  if (opts.skipUnauthorizedEvent) return false;
  return !SKIP_UNAUTH_PATHS.some((prefix) => path.startsWith(prefix));
}

function extractErrorDetails(
  rawText: string,
  status: number,
  retryHeader: string | null,
): { message: string; retryAfter?: number } {
  let retryAfter: number | undefined;
  if (retryHeader) {
    const parsedHeader = Number(retryHeader);
    if (Number.isFinite(parsedHeader) && parsedHeader > 0) {
      retryAfter = Math.ceil(parsedHeader);
    }
  }

  const trimmed = rawText.trim();
  if (trimmed) {
    try {
      const parsed = JSON.parse(trimmed) as Record<string, unknown>;
      if (typeof parsed.retry_after === "number" && parsed.retry_after > 0) {
        retryAfter = Math.ceil(parsed.retry_after);
      }
      const msg =
        (typeof parsed.error === "string" && parsed.error.trim()) ||
        (typeof parsed.message === "string" && parsed.message.trim());
      if (msg) {
        return { message: msg, retryAfter };
      }
    } catch {
      return { message: trimmed.slice(0, 240), retryAfter };
    }
  }

  if (status === 401) return { message: translate("api.unauthorized"), retryAfter };
  if (status === 403) return { message: translate("api.forbidden"), retryAfter };
  if (status === 404) return { message: translate("api.notFound"), retryAfter };
  if (status === 429) {
    return { message: translate("api.rateLimited"), retryAfter };
  }
  return { message: translate("api.requestFailed", { status }), retryAfter };
}

export async function apiFetch<T = void>(
  path: string,
  options: ApiFetchOptions = {},
): Promise<T> {
  const { method = "GET", body, skipAuth = false, signal } = options;
  const headers: Record<string, string> = {
    Accept: "application/json, text/plain, */*",
  };

  const session = sessionSnapshot();
  if (!skipAuth && session.token) {
    headers.Authorization = `Bearer ${session.token}`;
  }

  let serializedBody: string | undefined;
  if (body !== undefined) {
    headers["Content-Type"] = "application/json";
    serializedBody = JSON.stringify(body);
  }

  let response: Response;
  try {
    response = await fetch(path, {
      method,
      headers,
      body: serializedBody,
      credentials: options.credentials,
      signal,
    });
  } catch (err) {
    if (err instanceof DOMException && err.name === "AbortError") {
      throw err;
    }
    throw new ApiError(translate("api.networkError"), 0);
  }

  const rawText = await response.text();

  if (response.status === 401 && !skipAuth && session.token &&
      shouldTriggerUnauthorized(path, options) && isCurrentSession(session)) {
    clearStoredToken();
    unauthorizedHandler?.();
  }

  if (!response.ok) {
    const { message, retryAfter } = extractErrorDetails(
      rawText,
      response.status,
      response.headers.get("Retry-After"),
    );
    throw new ApiError(message, response.status, retryAfter);
  }

  // Native RustDesk /api/ab/* mutations intentionally return 200 with empty body ""
  const trimmed = rawText.trim();
  if (!trimmed) {
    return undefined as T;
  }

  try {
    return JSON.parse(trimmed) as T;
  } catch {
    return trimmed as unknown as T;
  }
}

export async function apiDownloadBlob(
  path: string,
  accept = "*/*",
): Promise<Blob> {
  const headers: Record<string, string> = { Accept: accept };
  const session = sessionSnapshot();
  const { token } = session;
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }

  let response: Response;
  try {
    response = await fetch(path, { method: "GET", headers });
  } catch (err) {
    if (err instanceof DOMException && err.name === "AbortError") {
      throw err;
    }
    throw new ApiError(translate("api.networkError"), 0);
  }

  if (response.status === 401 && token && shouldTriggerUnauthorized(path, {}) && isCurrentSession(session)) {
    clearStoredToken();
    unauthorizedHandler?.();
  }

  if (!response.ok) {
    const rawText = await response.text();
    const { message, retryAfter } = extractErrorDetails(
      rawText,
      response.status,
      response.headers.get("Retry-After"),
    );
    throw new ApiError(message, response.status, retryAfter);
  }

  const blob = await response.blob();
  if (!isCurrentSession(session)) {
    throw new DOMException("Session changed during download", "AbortError");
  }
  return blob;
}
