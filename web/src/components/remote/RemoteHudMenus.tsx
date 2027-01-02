import { Check, ChevronDown, Command, Gauge, Monitor, RefreshCw } from "lucide-react";
import { useI18n, type TranslationKey } from "../../i18n";
import type { CodecPreference } from "../../remote/decoder";
import type { RemoteShortcutId } from "../../remote/input";
import { CODEC_LABELS, CODEC_ORDER } from "./remoteControlLabels";
import type { RemoteHudProps } from "./RemoteHud";

type DisplayMenuProps = Pick<RemoteHudProps,
  "displays" | "currentDisplay" | "displayMenuOpen" | "onToggleDisplayMenu" | "onSwitchDisplay"
>;

export function DisplayMenu({
  displays, currentDisplay, displayMenuOpen, onToggleDisplayMenu, onSwitchDisplay,
}: DisplayMenuProps) {
  const { t } = useI18n();
  if (displays.length < 2) return null;

  return (
    <div className="relative shrink-0">
      <button
        type="button"
        onClick={onToggleDisplayMenu}
        aria-label={t("remote.hud.display")}
        aria-expanded={displayMenuOpen}
        className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 transition hover:bg-slate-700"
        title={t("remote.hud.display")}
      >
        <Monitor className="h-3.5 w-3.5 text-blue-400" />
        <span>#{currentDisplay + 1}</span>
        <ChevronDown className="h-3 w-3 text-slate-400" />
      </button>
      {displayMenuOpen && (
        <div className="absolute top-full left-0 mt-1.5 w-60 rounded-xl border border-slate-700 bg-slate-900 p-1 shadow-2xl">
          {displays.map((d, idx) => {
            const offline = d.online === false;
            return (
              <button
                key={`${d.name}-${idx}`}
                type="button"
                disabled={offline}
                onClick={() => onSwitchDisplay(idx)}
                className={`flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs transition disabled:cursor-not-allowed disabled:opacity-45 ${
                  idx === currentDisplay
                    ? "bg-blue-600/25 text-blue-200"
                    : "text-slate-300 hover:bg-slate-800"
                }`}
              >
                <span className="truncate">
                  {d.name ? `${d.name} · ` : ""}
                  {t("remote.hud.displayItem", {
                    index: idx + 1,
                    width: d.width,
                    height: d.height,
                  })}
                  {offline ? ` (${t("remote.hud.displayOffline")})` : ""}
                </span>
                {idx === currentDisplay && (
                  <Check className="h-3.5 w-3.5 shrink-0" />
                )}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

type QualityMenuProps = Pick<RemoteHudProps,
  | "quality" | "qualityMenuOpen" | "onToggleQualityMenu" | "onQualityChange"
  | "decoderMode" | "probeInfo" | "codecPreference" | "onCodecPreferenceChange"
>;

export function QualityMenu({
  quality, qualityMenuOpen, onToggleQualityMenu, onQualityChange,
  decoderMode, probeInfo, codecPreference, onCodecPreferenceChange,
}: QualityMenuProps) {
  const { t } = useI18n();
  const labels = {
    low: t("remote.hud.qualityLow"),
    balanced: t("remote.hud.qualityBalanced"),
    best: t("remote.hud.qualityBest"),
  };
  const codecs = probeInfo?.supportedCodecs;
  const orderedCodecs = codecs
    ? CODEC_ORDER.filter((codec) => codecs.includes(codec))
    : [];
  const activeCodec: CodecPreference =
    codecPreference === "auto" || orderedCodecs.includes(codecPreference)
      ? codecPreference
      : "auto";
  const codecOptions: CodecPreference[] = ["auto", ...orderedCodecs];
  const codecSelector =
    qualityMenuOpen &&
    decoderMode === "webcodecs" &&
    orderedCodecs.length > 1 && (
      <div className="mt-1.5 border-t border-slate-800 pt-1.5">
        <div className="px-1.5 pb-1 text-[11px] font-medium text-slate-400">
          {t("remote.hud.codecPreference")}
        </div>
        <div
          role="radiogroup"
          aria-label={t("remote.hud.codecPreference")}
          className="grid grid-cols-2 gap-0.5 rounded-lg bg-slate-950/70 p-0.5 ring-1 ring-slate-800/90"
        >
          {codecOptions.map((option) => {
            const selected = activeCodec === option;
            const spanFull = option === "auto" && codecOptions.length % 2 === 1;
            const label =
              option === "auto"
                ? t("remote.hud.codecAuto")
                : CODEC_LABELS[option];
            return (
              <button
                key={option}
                type="button"
                role="radio"
                aria-checked={selected}
                onClick={() => onCodecPreferenceChange(option)}
                className={`flex items-center justify-center gap-1 rounded-md px-2 py-1 text-[11px] font-medium transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-[-1px] focus-visible:outline-blue-400 ${
                  spanFull ? "col-span-2" : ""
                } ${
                  selected
                    ? "bg-blue-600/30 text-blue-100 ring-1 ring-blue-500/40"
                    : "text-slate-300 hover:bg-slate-800/80 hover:text-slate-100"
                }`}
              >
                <span>{label}</span>
                {selected && <Check className="h-3 w-3 shrink-0 text-blue-300" />}
              </button>
            );
          })}
        </div>
      </div>
    );

  return (
    <div className="relative shrink-0">
      <button
        type="button"
        onClick={onToggleQualityMenu}
        aria-label={t("remote.hud.quality")}
        aria-expanded={qualityMenuOpen}
        className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 transition hover:bg-slate-700"
        title={t("remote.hud.quality")}
      >
        <Gauge className="h-3.5 w-3.5 text-cyan-400" />
        <span className="hidden lg:inline">{labels[quality]}</span>
      </button>
      {qualityMenuOpen && (
        <div className="absolute top-full left-0 mt-1.5 w-48 rounded-xl border border-slate-700/90 bg-slate-900/95 p-1.5 shadow-2xl backdrop-blur-md">
          <div className="px-1.5 pt-0.5 pb-1 text-[11px] font-medium text-slate-400">
            {t("remote.hud.quality")}
          </div>
          <div
            role="radiogroup"
            aria-label={t("remote.hud.quality")}
            className="space-y-0.5"
          >
            {(["low", "balanced", "best"] as const).map((q) => (
              <button
                key={q}
                type="button"
                role="radio"
                aria-checked={quality === q}
                onClick={() => onQualityChange(q)}
                className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs transition-colors duration-150 ${
                  quality === q
                    ? "bg-blue-600/25 text-blue-200"
                    : "text-slate-300 hover:bg-slate-800"
                }`}
              >
                <span>{labels[q]}</span>
                {quality === q && <Check className="h-3.5 w-3.5 text-blue-300" />}
              </button>
            ))}
          </div>
          {codecSelector}
        </div>
      )}
    </div>
  );
}

type ShortcutMenuProps = Pick<RemoteHudProps,
  | "targetPlatform" | "sasEnabled" | "swapCmdCtrl" | "onToggleSwapCmdCtrl" | "readOnly"
  | "shortcutMenuOpen" | "onToggleShortcutMenu" | "onSendShortcut" | "onRefreshVideo"
>;

export function ShortcutMenu({
  targetPlatform, sasEnabled = true, swapCmdCtrl, onToggleSwapCmdCtrl, readOnly,
  shortcutMenuOpen, onToggleShortcutMenu, onSendShortcut, onRefreshVideo,
}: ShortcutMenuProps) {
  const { t } = useI18n();
  if (readOnly) {
    return (
      <button
        type="button"
        onClick={onRefreshVideo}
        aria-label={t("remote.hud.refreshVideo")}
        className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-blue-300 transition hover:bg-slate-700"
        title={t("remote.hud.refreshVideo")}
      >
        <RefreshCw className="h-3.5 w-3.5" />
      </button>
    );
  }

  const shortcuts: [RemoteShortcutId, TranslationKey][] = targetPlatform === "macos"
    ? [
        ["cmd_space", "remote.hud.shortcutSpotlight"],
        ["cmd_tab", "remote.hud.shortcutCmdTab"],
        ["cmd_opt_esc", "remote.hud.shortcutForceQuit"],
      ]
    : [
        ["ctrl_alt_del", "remote.hud.shortcutCtrlAltDel"],
        ["ctrl_shift_esc", "remote.hud.shortcutTaskMgr"],
        ["win", "remote.hud.shortcutWin"],
        ["alt_tab", "remote.hud.shortcutAltTab"],
      ];
  shortcuts.push(["lock_screen", "remote.hud.shortcutLock"]);

  return (
    <div className="relative shrink-0">
      <button
        type="button"
        onClick={onToggleShortcutMenu}
        aria-label={t("remote.hud.shortcuts")}
        aria-expanded={shortcutMenuOpen}
        className={`inline-flex items-center gap-1 rounded-lg border px-2 py-1 transition ${
          swapCmdCtrl
            ? "border-amber-500/45 bg-amber-500/15 text-amber-200"
            : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
        }`}
        title={t("remote.hud.shortcuts")}
      >
        <Command className="h-3.5 w-3.5 text-amber-400" />
        <span className="hidden xl:inline">
          {t("remote.hud.shortcuts")}
        </span>
      </button>
      {shortcutMenuOpen && (
        <div className="absolute top-full right-0 mt-1.5 w-60 rounded-xl border border-slate-700 bg-slate-900 p-1 shadow-2xl">
          {shortcuts.map(([id, label]) => {
            if (id === "ctrl_alt_del" && !sasEnabled) return null;
            return (
              <button
                key={id}
                type="button"
                onClick={() => onSendShortcut(id)}
                className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
              >
                {t(label)}
              </button>
            );
          })}
          <div className="my-1 h-px bg-slate-800" />
          <button
            type="button"
            onClick={onToggleSwapCmdCtrl}
            aria-pressed={swapCmdCtrl}
            title={t("remote.hud.swapCmdCtrlTip")}
            className="flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
          >
            <span>{t("remote.hud.swapCmdCtrl")}</span>
            {swapCmdCtrl && (
              <Check className="h-3.5 w-3.5 text-emerald-400" />
            )}
          </button>
          <button
            type="button"
            onClick={onRefreshVideo}
            className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-blue-300 hover:bg-slate-800"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            <span>{t("remote.hud.refreshVideo")}</span>
          </button>
        </div>
      )}
    </div>
  );
}
