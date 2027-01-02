import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type { TranslationKey } from "./locales/zh-CN";
import {
  LOCALE_STORAGE_KEY,
  SUPPORTED_LOCALES,
  type Locale,
  type LocaleOption,
  type TranslationParams,
} from "./types";

export {
  LOCALE_STORAGE_KEY,
  SUPPORTED_LOCALES,
  type Locale,
  type LocaleOption,
  type TranslationKey,
  type TranslationParams,
};

type LocaleDict = Record<TranslationKey, string>;

const loadedDicts: Partial<Record<Locale, LocaleDict>> = {};
const pendingLoads = new Map<Locale, Promise<LocaleDict>>();

export function isSupportedLocale(value: string | null | undefined): value is Locale {
  return value === "zh-CN" || value === "en";
}

export function detectBrowserLocale(): Locale {
  if (typeof navigator === "undefined") return "zh-CN";
  const candidates =
    Array.isArray(navigator.languages) && navigator.languages.length > 0
      ? navigator.languages
      : [navigator.language];
  for (const raw of candidates) {
    if (!raw) continue;
    const lower = raw.toLowerCase();
    if (lower.startsWith("zh")) return "zh-CN";
    if (lower.startsWith("en")) return "en";
  }
  return "en";
}

export function resolveInitialLocale(): Locale {
  try {
    const saved = localStorage.getItem(LOCALE_STORAGE_KEY);
    if (isSupportedLocale(saved)) return saved;
  } catch {
    // Ignore storage access errors in restricted environments
  }
  return detectBrowserLocale();
}

let activeLocale: Locale = resolveInitialLocale();

export function getCurrentLocale(): Locale {
  return activeLocale;
}

/** Dynamically loads the locale bundle on demand and caches it in memory. */
export async function ensureLocaleLoaded(locale: Locale): Promise<LocaleDict> {
  const cached = loadedDicts[locale];
  if (cached) return cached;

  const inflight = pendingLoads.get(locale);
  if (inflight) return inflight;

  const job = (
    locale === "zh-CN"
      ? import("./locales/zh-CN").then((m) => m.zhCN)
      : import("./locales/en").then((m) => m.en)
  )
    .then((dict) => {
      loadedDicts[locale] = dict;
      return dict;
    })
    .finally(() => {
      pendingLoads.delete(locale);
    });

  pendingLoads.set(locale, job);
  return job;
}

export function formatMessage(
  template: string,
  params?: TranslationParams,
): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (full, key: string) => {
    const val = params[key];
    return val === undefined ? full : String(val);
  });
}

export function translateForLocale(
  locale: Locale,
  key: TranslationKey,
  params?: TranslationParams,
): string {
  const dict = loadedDicts[locale] ?? loadedDicts["zh-CN"] ?? loadedDicts.en;
  const template = dict?.[key] ?? key;
  return formatMessage(template, params);
}

/** Standalone helper for non-React utilities (format.ts, api/client.ts, etc.) */
export function translate(
  key: TranslationKey,
  params?: TranslationParams,
): string {
  return translateForLocale(activeLocale, key, params);
}

function applyLocaleToDocument(locale: Locale): void {
  if (typeof document === "undefined") return;
  const opt = SUPPORTED_LOCALES.find((l) => l.code === locale);
  document.documentElement.lang = opt?.htmlLang ?? locale;
  document.title = translateForLocale(locale, "brand.documentTitle");
}

interface I18nContextValue {
  locale: Locale;
  setLocale: (next: Locale) => void;
  toggleLocale: () => void;
  t: (key: TranslationKey, params?: TranslationParams) => string;
  supportedLocales: readonly LocaleOption[];
}

const I18nContext = createContext<I18nContextValue | null>(null);

export function I18nProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState<Locale>(() => {
    const init = resolveInitialLocale();
    activeLocale = init;
    return init;
  });
  const [dictVersion, setDictVersion] = useState(0);
  const switchSeqRef = useRef(0);

  const commitLocale = useCallback((next: Locale) => {
    const seq = ++switchSeqRef.current;
    if (loadedDicts[next]) {
      activeLocale = next;
      setLocaleState(next);
      return;
    }
    void ensureLocaleLoaded(next).then(() => {
      if (seq !== switchSeqRef.current) return;
      activeLocale = next;
      setLocaleState(next);
      setDictVersion((v) => v + 1);
    });
  }, []);

  // Ensure initial locale is loaded even if I18nProvider mounts directly in tests.
  useEffect(() => {
    if (loadedDicts[locale]) {
      activeLocale = locale;
      applyLocaleToDocument(locale);
      return;
    }
    let alive = true;
    void ensureLocaleLoaded(locale).then(() => {
      if (!alive) return;
      activeLocale = locale;
      applyLocaleToDocument(locale);
      setDictVersion((v) => v + 1);
    });
    return () => {
      alive = false;
    };
  }, [locale, dictVersion]);

  useEffect(() => {
    const handleStorage = (e: StorageEvent) => {
      if (e.key !== LOCALE_STORAGE_KEY) return;
      const next = isSupportedLocale(e.newValue)
        ? e.newValue
        : detectBrowserLocale();
      commitLocale(next);
    };
    window.addEventListener("storage", handleStorage);
    return () => window.removeEventListener("storage", handleStorage);
  }, [commitLocale]);

  const setLocale = useCallback(
    (next: Locale) => {
      try {
        localStorage.setItem(LOCALE_STORAGE_KEY, next);
      } catch {
        // Ignore storage errors
      }
      commitLocale(next);
    },
    [commitLocale],
  );

  const toggleLocale = useCallback(() => {
    const idx = SUPPORTED_LOCALES.findIndex((l) => l.code === activeLocale);
    const next =
      SUPPORTED_LOCALES[(idx + 1) % SUPPORTED_LOCALES.length]?.code ?? "zh-CN";
    setLocale(next);
  }, [setLocale]);

  const t = useCallback(
    (key: TranslationKey, params?: TranslationParams) => {
      void dictVersion;
      return translateForLocale(locale, key, params);
    },
    [locale, dictVersion],
  );

  const value = useMemo<I18nContextValue>(
    () => ({
      locale,
      setLocale,
      toggleLocale,
      t,
      supportedLocales: SUPPORTED_LOCALES,
    }),
    [locale, setLocale, toggleLocale, t],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nContextValue {
  const ctx = useContext(I18nContext);
  if (!ctx) {
    throw new Error("useI18n must be used within I18nProvider");
  }
  return ctx;
}
