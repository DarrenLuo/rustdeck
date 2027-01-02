import { useCallback, useEffect, useRef, useState } from "react";
import { copyToClipboard } from "./format";

/**
 * Reusable clipboard copy helper with auto-clearing feedback state and
 * guaranteed timeout cleanup on unmount.
 */
export function useCopyFeedback(durationMs = 1500): {
  copied: boolean;
  copy: (text: string) => Promise<boolean>;
  reset: () => void;
} {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  const reset = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    setCopied(false);
  }, []);

  useEffect(() => reset, [reset]);

  const copy = useCallback(
    async (text: string): Promise<boolean> => {
      const ok = await copyToClipboard(text);
      if (!ok) return false;
      setCopied(true);
      if (timerRef.current !== null) window.clearTimeout(timerRef.current);
      timerRef.current = window.setTimeout(() => {
        timerRef.current = null;
        setCopied(false);
      }, durationMs);
      return true;
    },
    [durationMs],
  );

  return { copied, copy, reset };
}
