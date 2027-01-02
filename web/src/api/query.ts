import { useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { isCurrentSession, sessionSnapshot } from "./client";

export interface UseConsoleQueryOptions<T> {
  /** Primary query dependencies — changes trigger a foreground fetch with loading state. */
  deps?: readonly unknown[];
  /** Silent background refresh tick (e.g., SSE or periodic poll) — never flashes spinner or toast. */
  refreshTick?: number;
  /** Data fetcher; receives an AbortSignal cancelled on superseding fetch or unmount. */
  queryFn: (signal: AbortSignal) => Promise<T>;
  /** Initial value before the first load resolves. */
  initialData: T;
  /** Set false to pause automatic fetching. */
  enabled?: boolean;
  /** Invoked on foreground (non-silent) errors when the request is still current. */
  onError?: (err: unknown) => void;
}

export interface ConsoleQueryResult<T> {
  data: T;
  setData: React.Dispatch<React.SetStateAction<T>>;
  loading: boolean;
  /** Manually re-run the query (`silent = true` by default for post-mutation refreshes). */
  reload: (silent?: boolean) => Promise<void>;
}

/**
 * Lightweight, React 19-native console data loader with automatic AbortController
 * cancellation, session-generation isolation, foreground vs silent refresh separation,
 * and zero stale-closure refs via `useEffectEvent`.
 */
export function useConsoleQuery<T>({
  deps = [],
  refreshTick,
  queryFn,
  initialData,
  enabled = true,
  onError,
}: UseConsoleQueryOptions<T>): ConsoleQueryResult<T> {
  const [data, setData] = useState<T>(initialData);
  const [loading, setLoading] = useState(false);

  const reqSeqRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);
  const initializedRef = useRef(false);

  const runQuery = useEffectEvent((signal: AbortSignal) => queryFn(signal));
  const handleError = useEffectEvent((err: unknown) => onError?.(err));

  const execute = useCallback(async (silent = false) => {
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    const seq = ++reqSeqRef.current;
    const session = sessionSnapshot();

    if (!silent) setLoading(true);
    try {
      const value = await runQuery(controller.signal);
      if (
        !mountedRef.current ||
        controller.signal.aborted ||
        seq !== reqSeqRef.current ||
        !isCurrentSession(session)
      ) {
        return;
      }
      setData(value);
    } catch (err) {
      if (
        !mountedRef.current ||
        controller.signal.aborted ||
        seq !== reqSeqRef.current ||
        !isCurrentSession(session)
      ) {
        return;
      }
      if (!silent) {
        handleError(err);
      }
    } finally {
      if (mountedRef.current && seq === reqSeqRef.current) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      abortRef.current?.abort();
    };
  }, []);

  // Foreground fetch on mount or primary dependency changes
  useEffect(() => {
    if (!enabled) return;
    initializedRef.current = true;
    void execute(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enabled, execute, ...deps]);

  // Silent background refresh when refreshTick advances
  const lastTickRef = useRef(refreshTick);
  useEffect(() => {
    if (refreshTick === lastTickRef.current) return;
    lastTickRef.current = refreshTick;
    if (enabled && initializedRef.current) {
      void execute(true);
    }
  }, [enabled, refreshTick, execute]);

  return { data, setData, loading, reload: execute };
}
