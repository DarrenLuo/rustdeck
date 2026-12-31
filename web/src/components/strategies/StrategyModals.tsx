import { useEffect, useState, type FormEvent } from "react";
import {
  AlertTriangle,
  Globe,
  Info,
  Loader2,
  Lock,
  RotateCcw,
  Save,
  Shield,
} from "lucide-react";
import { createStrategy, updateStrategy } from "../../api/strategies";
import type { Strategy } from "../../api/types";
import { useI18n } from "../../i18n";
import { formatTime } from "../../utils/format";
import {
  describeStrategyOptions,
  STRATEGY_ACCESS_SELECTS,
  STRATEGY_IDLE_HEARTBEAT_FIELD,
  STRATEGY_PERMISSION_FIELDS,
  STRATEGY_TIMEOUT_FIELD,
  STRATEGY_WHITELIST_FIELDS,
} from "../../utils/strategyCatalog";
import { Modal } from "../Modal";
import { ToneBadge } from "../StatusBadge";
import { useToast } from "../ToastProvider";

interface StrategyDetailModalProps {
  strategy: Strategy | null;
  onClose: () => void;
}

export function StrategyDetailModal({
  strategy,
  onClose,
}: StrategyDetailModalProps) {
  const { t } = useI18n();
  const rules = strategy ? describeStrategyOptions(strategy.config_options, t) : [];

  return (
    <Modal
      open={Boolean(strategy)}
      onClose={onClose}
      title={t("strategies.detailTitle", { name: strategy?.name ?? "" })}
      subtitle={
        strategy
          ? t("strategies.updatedAt", { time: formatTime(strategy.updated_at) })
          : ""
      }
      size="lg"
    >
      {strategy && (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center gap-2">
            <ToneBadge tone="blue" className="font-mono">
              {t("strategies.deviceCount", { count: strategy.device_count })}
            </ToneBadge>
            <ToneBadge tone="cyan" className="font-mono">
              {t("strategies.groupCount", { count: strategy.group_count })}
            </ToneBadge>
            <ToneBadge tone="slate" className="font-mono">
              {t("strategies.ruleCount", { count: rules.length })}
            </ToneBadge>
          </div>

          {strategy.note && (
            <p className="text-sm text-slate-300">{strategy.note}</p>
          )}

          {rules.length === 0 ? (
            <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-6 text-center text-sm text-slate-400">
              {t("strategies.detailNoOverrides")}
            </div>
          ) : (
            <div className="overflow-hidden rounded-xl border border-slate-800">
              <table className="w-full text-left text-xs">
                <thead className="bg-slate-950/80 text-slate-400">
                  <tr>
                    <th className="px-3.5 py-2.5">{t("strategies.tableOption")}</th>
                    <th className="px-3.5 py-2.5">{t("strategies.tableKey")}</th>
                    <th className="px-3.5 py-2.5">{t("strategies.tableValue")}</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-slate-800/70">
                  {rules.map((r) => (
                    <tr key={r.key}>
                      <td className="px-3.5 py-2.5 text-slate-200">{r.label}</td>
                      <td className="px-3.5 py-2.5 font-mono text-slate-400">
                        {r.key}
                      </td>
                      <td className="px-3.5 py-2.5">
                        <ToneBadge tone={r.tone}>{r.text}</ToneBadge>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}

          <div className="flex items-start gap-2.5 rounded-xl border border-cyan-500/25 bg-cyan-500/8 p-3 text-xs leading-5 text-cyan-200">
            <Info className="mt-0.5 h-4 w-4 shrink-0 text-cyan-400" />
            <span>{t("strategies.detailSyncNotice")}</span>
          </div>
        </div>
      )}
    </Modal>
  );
}

interface StrategyFormModalProps {
  open: boolean;
  editing: Strategy | null;
  onlineTimeoutSecs?: number;
  onClose: () => void;
  onSuccess: () => Promise<void>;
}

export function StrategyFormModal({
  open,
  editing,
  onlineTimeoutSecs,
  onClose,
  onSuccess,
}: StrategyFormModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const [name, setName] = useState("");
  const [note, setNote] = useState("");
  const [options, setOptions] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    setFormError("");
    setName(editing?.name ?? "");
    setNote(editing?.note ?? "");
    setOptions({ ...(editing?.config_options ?? {}) });
  }, [open, editing]);

  const setOpt = (key: string, val: string) => {
    setOptions((prev) => {
      const next = { ...prev };
      if (val === "") {
        delete next[key];
      } else {
        next[key] = val;
      }
      return next;
    });
  };

  const resetPermissions = () => {
    setOptions((prev) => {
      const next = { ...prev };
      for (const field of STRATEGY_PERMISSION_FIELDS) {
        delete next[field.key];
      }
      return next;
    });
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmedName = name.trim();
    if (!trimmedName) {
      setFormError(t("strategies.errNameRequired"));
      return;
    }

    // Preserve custom values and even newer catalog values the current UI
    // cannot represent. Only controls changed since opening the modal apply.
    const original = editing?.config_options ?? {};
    const cleanOptions = { ...original };
    const fields = [
      ...STRATEGY_PERMISSION_FIELDS,
      ...STRATEGY_ACCESS_SELECTS,
      ...STRATEGY_WHITELIST_FIELDS,
      STRATEGY_TIMEOUT_FIELD,
      STRATEGY_IDLE_HEARTBEAT_FIELD,
    ];
    for (const { key } of fields) {
      if (options[key] === original[key]) continue;
      const value = options[key]?.trim();
      if (!value) {
        delete cleanOptions[key];
      } else if (key === STRATEGY_TIMEOUT_FIELD.key) {
        const num = Number(value);
        if (!Number.isInteger(num) || num <= 0) {
          setFormError(t("strategies.errTimeoutPositiveInt"));
          return;
        }
        cleanOptions[key] = String(num);
      } else if (key === STRATEGY_IDLE_HEARTBEAT_FIELD.key) {
        const num = Number(value);
        if (!Number.isInteger(num) || num < 15 || num > 300) {
          setFormError(t("strategies.errIdleHeartbeatRange"));
          return;
        }
        cleanOptions[key] = String(num);
      } else {
        cleanOptions[key] = value;
      }
    }

    setFormError("");
    setSubmitting(true);
    try {
      const payload = {
        name: trimmedName,
        note: note.trim(),
        config_options: cleanOptions,
      };
      if (editing) {
        await updateStrategy(editing.id, payload);
        showToast(t("strategies.updatedToast"), "success");
      } else {
        await createStrategy(payload);
        showToast(t("strategies.createdToast"), "success");
      }
      onClose();
      await onSuccess();
    } catch (err) {
      setFormError(
        err instanceof Error ? err.message : t("strategies.saveFailed"),
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={() => {
        if (!submitting) onClose();
      }}
      closeOnBackdrop={false}
      title={
        editing
          ? t("strategies.editTitle", { name: editing.name })
          : t("strategies.createTitle")
      }
      subtitle={t("strategies.formSubtitle")}
      size="xl"
      footer={
        <>
          <button
            type="button"
            disabled={submitting}
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="strategy-upsert-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <Save className="h-4 w-4" />
            )}
            <span>
              {submitting
                ? t("common.saving")
                : editing
                  ? t("strategies.saveBtn")
                  : t("strategies.createSubmitBtn")}
            </span>
          </button>
        </>
      }
    >
      <form id="strategy-upsert-form" onSubmit={handleSubmit} className="space-y-5">
        {formError && (
          <div
            role="alert"
            className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
          >
            {formError}
          </div>
        )}
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("strategies.fieldName")} <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t("strategies.fieldNamePlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("strategies.fieldNote")}
            </span>
            <input
              type="text"
              value={note}
              onChange={(e) => setNote(e.target.value)}
              placeholder={t("strategies.fieldNotePlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        {/* Section 1: 13 Permission Switches */}
        <section className="space-y-3 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h3 className="inline-flex items-center gap-1.5 text-xs font-semibold text-slate-200">
              <Shield className="h-4 w-4 text-blue-400" />
              <span>{t("strategies.sectionPermissions")}</span>
            </h3>
            <button
              type="button"
              onClick={resetPermissions}
              className="inline-flex items-center gap-1 rounded-lg border border-slate-800 bg-slate-900 px-2.5 py-1 text-xs text-slate-300 hover:bg-slate-800"
            >
              <RotateCcw className="h-3 w-3" />
              <span>{t("strategies.resetPermissions")}</span>
            </button>
          </div>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            {STRATEGY_PERMISSION_FIELDS.map((field) => {
              const cur =
                options[field.key] === "Y" || options[field.key] === "N"
                  ? options[field.key]
                  : "";
              const labelId = `strat-perm-${field.key}`;
              return (
                <div
                  key={field.key}
                  className="flex items-center justify-between gap-2 rounded-lg border border-slate-800/80 bg-slate-900/70 px-3 py-2"
                >
                  <div className="min-w-0">
                    <div
                      id={labelId}
                      className="truncate text-xs font-medium text-slate-200"
                    >
                      {t(field.labelKey)}
                    </div>
                    <div className="truncate font-mono text-[10px] text-slate-500">
                      {field.key}
                    </div>
                  </div>
                  <div
                    role="radiogroup"
                    aria-labelledby={labelId}
                    className="inline-flex shrink-0 rounded-lg border border-slate-800 bg-slate-950 p-0.5 text-[11px]"
                  >
                    {(
                      [
                        ["", t("strategies.triDefault"), "bg-slate-700 text-slate-100"],
                        ["Y", t("strategies.triAllow"), "bg-emerald-600 text-white"],
                        ["N", t("strategies.triDeny"), "bg-rose-600 text-white"],
                      ] as const
                    ).map(([val, label, activeCls]) => (
                      <button
                        key={val || "default"}
                        type="button"
                        role="radio"
                        aria-checked={cur === val}
                        onClick={() => setOpt(field.key, val)}
                        className={`rounded-md px-2 py-1 font-medium transition ${
                          cur === val
                            ? activeCls
                            : "text-slate-400 hover:text-slate-200"
                        }`}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                </div>
              );
            })}
          </div>
          {(options["allow-drm-capture"] === "Y" ||
            options["allow-drm-capture"] === "N") && (
            <div className="flex items-start gap-2 rounded-lg border border-amber-500/35 bg-amber-500/10 px-3 py-2 text-[11px] leading-5 text-amber-200">
              <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-400" />
              <span>{t("strategies.hintDrmCaptureRestart")}</span>
            </div>
          )}
        </section>

        {/* Section 2: Access & Auth */}
        <section className="space-y-3 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
          <h3 className="inline-flex items-center gap-1.5 text-xs font-semibold text-slate-200">
            <Lock className="h-4 w-4 text-amber-400" />
            <span>{t("strategies.sectionAccess")}</span>
          </h3>
          <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
            {STRATEGY_ACCESS_SELECTS.map((sel) => (
              <label key={sel.key} className="block">
                <span className="mb-1 block text-xs text-slate-300">
                  {t(sel.labelKey)}
                </span>
                <select
                  value={options[sel.key] ?? ""}
                  onChange={(e) => setOpt(sel.key, e.target.value)}
                  className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-xs text-slate-100 outline-none focus:border-blue-500"
                >
                  {sel.options.map((o) => (
                    <option key={o.value} value={o.value}>
                      {t(o.labelKey)}
                    </option>
                  ))}
                </select>
              </label>
            ))}

            <label className="block">
              <span className="mb-1 block text-xs text-slate-300">
                {t(STRATEGY_TIMEOUT_FIELD.labelKey)}
              </span>
              <input
                type="number"
                min={1}
                max={1440}
                step={1}
                value={options[STRATEGY_TIMEOUT_FIELD.key] ?? ""}
                onChange={(e) =>
                  setOpt(STRATEGY_TIMEOUT_FIELD.key, e.target.value)
                }
                placeholder={t(STRATEGY_TIMEOUT_FIELD.placeholderKey)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
              />
            </label>

            <label className="block">
              <span className="mb-1 block text-xs text-slate-300">
                {t(STRATEGY_IDLE_HEARTBEAT_FIELD.labelKey)}
              </span>
              <input
                type="number"
                min={15}
                max={300}
                step={1}
                value={options[STRATEGY_IDLE_HEARTBEAT_FIELD.key] ?? ""}
                onChange={(e) =>
                  setOpt(STRATEGY_IDLE_HEARTBEAT_FIELD.key, e.target.value)
                }
                placeholder={t(STRATEGY_IDLE_HEARTBEAT_FIELD.placeholderKey)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
          </div>
          {(() => {
            const raw = (options[STRATEGY_IDLE_HEARTBEAT_FIELD.key] ?? "").trim();
            const val = Number(raw);
            if (
              raw !== "" &&
              Number.isFinite(val) &&
              val >= 15 &&
              onlineTimeoutSecs &&
              val * 1.5 > onlineTimeoutSecs
            ) {
              return (
                <div className="flex items-start gap-2 rounded-lg border border-amber-500/35 bg-amber-500/10 px-3 py-2 text-[11px] leading-5 text-amber-200">
                  <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-amber-400" />
                  <span>
                    {t("strategies.warnIdleHeartbeatTimeout", {
                      interval: Math.trunc(val),
                      timeout: onlineTimeoutSecs,
                      recommended: Math.max(
                        15,
                        Math.floor(onlineTimeoutSecs / 2),
                      ),
                    })}
                  </span>
                </div>
              );
            }
            return null;
          })()}
        </section>

        {/* Section 3: Allowlists and blocklist */}
        <section className="space-y-3 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
          <h3 className="inline-flex items-center gap-1.5 text-xs font-semibold text-slate-200">
            <Globe className="h-4 w-4 text-violet-400" />
            <span>{t("strategies.sectionWhitelists")}</span>
          </h3>
          <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
            {STRATEGY_WHITELIST_FIELDS.map((wl) => (
              <label
                key={wl.key}
                className={wl.key === "id-whitelist" ? "block sm:col-span-2" : "block"}
              >
                <span className="mb-1 block text-xs text-slate-300">
                  {t(wl.labelKey)}
                </span>
                <input
                  type="text"
                  value={options[wl.key] ?? ""}
                  onChange={(e) => setOpt(wl.key, e.target.value)}
                  placeholder={t(wl.placeholderKey)}
                  className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
                />
              </label>
            ))}
          </div>
        </section>

        <div className="flex items-start gap-2.5 rounded-xl border border-cyan-500/25 bg-cyan-500/8 p-3 text-xs leading-5 text-cyan-200">
          <Info className="mt-0.5 h-4 w-4 shrink-0 text-cyan-400" />
          <span>{t("strategies.formSyncNotice")}</span>
        </div>
      </form>
    </Modal>
  );
}
