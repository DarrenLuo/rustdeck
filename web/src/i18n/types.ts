export type Locale = "zh-CN" | "en";

export const LOCALE_STORAGE_KEY = "rustdeck_locale";

export interface LocaleOption {
  code: Locale;
  label: string;
  shortLabel: string;
  htmlLang: string;
}

export const SUPPORTED_LOCALES: readonly LocaleOption[] = [
  { code: "zh-CN", label: "简体中文", shortLabel: "中文", htmlLang: "zh-CN" },
  { code: "en", label: "English", shortLabel: "EN", htmlLang: "en" },
] as const;

export type TranslationParams = Record<string, string | number>;
