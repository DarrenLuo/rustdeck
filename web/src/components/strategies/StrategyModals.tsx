import { useEffect, useState, type FormEvent } from "react";
import { Globe, Info, Lock, RotateCcw, Save, Shield } from "lucide-react";
import { createStrategy, updateStrategy } from "../../api/strategies";
import type { Strategy } from "../../api/types";
import { formatTime } from "../../utils/format";
import {
  describeStrategyOptions,
  STRATEGY_ACCESS_SELECTS,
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
  const rules = strategy ? describeStrategyOptions(strategy.config_options) : [];

  return (
    <Modal
      open={Boolean(strategy)}
      onClose={onClose}
      title={`策略详情 · ${strategy?.name ?? ""}`}
      subtitle={strategy ? `更新于 ${formatTime(strategy.updated_at)}` : ""}
      size="lg"
    >
      {strategy && (
        <div className="space-y-4">
          <div className="flex flex-wrap items-center gap-2">
            <ToneBadge tone="blue" className="font-mono">
              {strategy.device_count} 台设备
            </ToneBadge>
            <ToneBadge tone="cyan" className="font-mono">
              {strategy.group_count} 个群组
            </ToneBadge>
            <ToneBadge tone="slate" className="font-mono">
              {rules.length} 项显式规则
            </ToneBadge>
          </div>

          {strategy.note && (
            <p className="text-sm text-slate-300">{strategy.note}</p>
          )}

          {rules.length === 0 ? (
            <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-6 text-center text-sm text-slate-400">
              无覆盖配置项，绑定设备全部沿用客户端本地默认设置。
            </div>
          ) : (
            <div className="overflow-hidden rounded-xl border border-slate-800">
              <table className="w-full text-left text-xs">
                <thead className="bg-slate-950/80 text-slate-400">
                  <tr>
                    <th className="px-3.5 py-2.5">配置项</th>
                    <th className="px-3.5 py-2.5">官方 Key</th>
                    <th className="px-3.5 py-2.5">策略值</th>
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
            <span>
              RustDesk 客户端将在下次心跳（3–15 秒）自动拉取最新策略；ID/中继/API 服务器地址与公钥 (Key) 等敏感参数受客户端安全保护，不会被策略覆盖。
            </span>
          </div>
        </div>
      )}
    </Modal>
  );
}

interface StrategyFormModalProps {
  open: boolean;
  editing: Strategy | null;
  onClose: () => void;
  onSuccess: () => Promise<void>;
}

export function StrategyFormModal({
  open,
  editing,
  onClose,
  onSuccess,
}: StrategyFormModalProps) {
  const { showToast } = useToast();
  const [name, setName] = useState("");
  const [note, setNote] = useState("");
  const [options, setOptions] = useState<Record<string, string>>({});
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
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
      showToast("请输入策略名称", "warning");
      return;
    }

    const cleanOptions: Record<string, string> = {};
    for (const field of STRATEGY_PERMISSION_FIELDS) {
      const v = (options[field.key] ?? "").trim();
      if (v === "Y" || v === "N") cleanOptions[field.key] = v;
    }
    for (const sel of STRATEGY_ACCESS_SELECTS) {
      const v = (options[sel.key] ?? "").trim();
      if (v !== "") cleanOptions[sel.key] = v;
    }

    const timeoutRaw = (options[STRATEGY_TIMEOUT_FIELD.key] ?? "").trim();
    if (timeoutRaw !== "") {
      const num = Number(timeoutRaw);
      if (!Number.isInteger(num) || num <= 0) {
        showToast("空闲自动断开超时必须为正整数分钟", "warning");
        return;
      }
      cleanOptions[STRATEGY_TIMEOUT_FIELD.key] = String(num);
    }

    for (const wl of STRATEGY_WHITELIST_FIELDS) {
      const v = (options[wl.key] ?? "").trim();
      if (v !== "") cleanOptions[wl.key] = v;
    }

    setSubmitting(true);
    try {
      const payload = {
        name: trimmedName,
        note: note.trim(),
        config_options: cleanOptions,
      };
      if (editing) {
        await updateStrategy(editing.id, payload);
        showToast("策略已更新，绑定设备将在下次心跳同步", "success");
      } else {
        await createStrategy(payload);
        showToast("策略模板已创建", "success");
      }
      onClose();
      await onSuccess();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "保存失败", "error");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={editing ? `编辑策略 · ${editing.name}` : "新建策略模板"}
      subtitle="仅下发显式选择的非空选项，未选中的项保留客户端本地默认配置"
      size="xl"
      footer={
        <>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
          >
            取消
          </button>
          <button
            type="submit"
            form="strategy-upsert-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            <Save className="h-4 w-4" />
            <span>{submitting ? "保存中..." : editing ? "保存策略" : "创建策略"}</span>
          </button>
        </>
      }
    >
      <form id="strategy-upsert-form" onSubmit={handleSubmit} className="space-y-5">
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              策略名称 <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="例如 高安全生产策略 / 仅查看巡检"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">备注说明</span>
            <input
              type="text"
              value={note}
              onChange={(e) => setNote(e.target.value)}
              placeholder="描述适用场景与限制要点"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        {/* Section 1: 13 Permission Switches */}
        <section className="space-y-3 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h4 className="inline-flex items-center gap-1.5 text-xs font-semibold text-slate-200">
              <Shield className="h-4 w-4 text-blue-400" />
              <span>基础权限开关 (13 项)</span>
            </h4>
            <button
              type="button"
              onClick={resetPermissions}
              className="inline-flex items-center gap-1 rounded-lg border border-slate-800 bg-slate-900 px-2.5 py-1 text-xs text-slate-300 hover:bg-slate-800"
            >
              <RotateCcw className="h-3 w-3" />
              <span>全部重置为沿用</span>
            </button>
          </div>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            {STRATEGY_PERMISSION_FIELDS.map((field) => {
              const cur = options[field.key] === "Y" || options[field.key] === "N" ? options[field.key] : "";
              return (
                <div
                  key={field.key}
                  className="flex items-center justify-between gap-2 rounded-lg border border-slate-800/80 bg-slate-900/70 px-3 py-2"
                >
                  <div className="min-w-0">
                    <div className="truncate text-xs font-medium text-slate-200">
                      {field.label}
                    </div>
                    <div className="truncate font-mono text-[10px] text-slate-500">
                      {field.key}
                    </div>
                  </div>
                  <div className="inline-flex shrink-0 rounded-lg border border-slate-800 bg-slate-950 p-0.5 text-[11px]">
                    {(
                      [
                        ["", "沿用", "bg-slate-700 text-white"],
                        ["Y", "允许", "bg-emerald-600 text-white"],
                        ["N", "禁止", "bg-rose-600 text-white"],
                      ] as const
                    ).map(([val, label, activeCls]) => (
                      <button
                        key={val || "default"}
                        type="button"
                        onClick={() => setOpt(field.key, val)}
                        className={`rounded-md px-2 py-1 font-medium transition ${
                          cur === val ? activeCls : "text-slate-400 hover:text-slate-200"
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
        </section>

        {/* Section 2: Access & Auth */}
        <section className="space-y-3 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
          <h4 className="inline-flex items-center gap-1.5 text-xs font-semibold text-slate-200">
            <Lock className="h-4 w-4 text-amber-400" />
            <span>访问与认证</span>
          </h4>
          <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
            {STRATEGY_ACCESS_SELECTS.map((sel) => (
              <label key={sel.key} className="block">
                <span className="mb-1 block text-xs text-slate-300">{sel.label}</span>
                <select
                  value={options[sel.key] ?? ""}
                  onChange={(e) => setOpt(sel.key, e.target.value)}
                  className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-xs text-slate-100 outline-none focus:border-blue-500"
                >
                  {sel.options.map((o) => (
                    <option key={o.value} value={o.value}>
                      {o.label}
                    </option>
                  ))}
                </select>
              </label>
            ))}

            <label className="block">
              <span className="mb-1 block text-xs text-slate-300">
                {STRATEGY_TIMEOUT_FIELD.label}
              </span>
              <input
                type="number"
                min={1}
                max={1440}
                step={1}
                value={options[STRATEGY_TIMEOUT_FIELD.key] ?? ""}
                onChange={(e) => setOpt(STRATEGY_TIMEOUT_FIELD.key, e.target.value)}
                placeholder={STRATEGY_TIMEOUT_FIELD.placeholder}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
          </div>
        </section>

        {/* Section 3: Whitelists */}
        <section className="space-y-3 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
          <h4 className="inline-flex items-center gap-1.5 text-xs font-semibold text-slate-200">
            <Globe className="h-4 w-4 text-violet-400" />
            <span>连接白名单（逗号分隔，留空不下发）</span>
          </h4>
          <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
            {STRATEGY_WHITELIST_FIELDS.map((wl) => (
              <label key={wl.key} className="block">
                <span className="mb-1 block text-xs text-slate-300">{wl.label}</span>
                <input
                  type="text"
                  value={options[wl.key] ?? ""}
                  onChange={(e) => setOpt(wl.key, e.target.value)}
                  placeholder={wl.placeholder}
                  className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
                />
              </label>
            ))}
          </div>
        </section>

        <div className="flex items-start gap-2.5 rounded-xl border border-cyan-500/25 bg-cyan-500/8 p-3 text-xs leading-5 text-cyan-200">
          <Info className="mt-0.5 h-4 w-4 shrink-0 text-cyan-400" />
          <span>
            保存后所有绑定设备将在下次心跳（3–15 秒）自动拉取同步；ID/中继/API 服务器地址与公钥 (Key) 等受客户端安全规则保护，不会被策略修改。
          </span>
        </div>
      </form>
    </Modal>
  );
}
