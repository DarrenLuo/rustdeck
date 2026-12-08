import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import {
  Check,
  Clock,
  Copy,
  KeyRound,
  Loader2,
  Plus,
  Trash2,
} from "lucide-react";
import {
  createApiToken,
  listApiTokens,
  revokeApiToken,
} from "../../api/security";
import type {
  ApiTokenView,
  CreatedApiTokenResponse,
  PatScope,
  User,
} from "../../api/types";
import { useI18n } from "../../i18n";
import {
  copyToClipboard,
  formatRelativeTime,
  formatTime,
} from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { Modal } from "../Modal";
import { ToneBadge } from "../StatusBadge";
import { useToast } from "../ToastProvider";

interface PersonalAccessTokensSectionProps {
  currentUser: User;
  refreshTick: number;
}

type TokenStatusFilter = "all" | "active" | "revoked";

const SCOPE_OPTIONS: Array<{
  id: PatScope;
  adminOnly?: boolean;
  labelKey:
    | "security.pat.scopeDevicesRead"
    | "security.pat.scopeDevicesWrite"
    | "security.pat.scopeDevicesWol"
    | "security.pat.scopeSharesWrite"
    | "security.pat.scopeAuditsRead"
    | "security.pat.scopeMetricsRead"
    | "security.pat.scopeAdmin";
}> = [
  { id: "devices:read", labelKey: "security.pat.scopeDevicesRead" },
  { id: "devices:write", labelKey: "security.pat.scopeDevicesWrite" },
  { id: "devices:wol", labelKey: "security.pat.scopeDevicesWol" },
  { id: "shares:write", labelKey: "security.pat.scopeSharesWrite" },
  { id: "audits:read", labelKey: "security.pat.scopeAuditsRead" },
  {
    id: "metrics:read",
    adminOnly: true,
    labelKey: "security.pat.scopeMetricsRead",
  },
  { id: "admin", adminOnly: true, labelKey: "security.pat.scopeAdmin" },
];

export function PersonalAccessTokensSection({
  currentUser,
  refreshTick,
}: PersonalAccessTokensSectionProps) {
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;
  const { showToast } = useToast();
  const toastRef = useRef(showToast);
  toastRef.current = showToast;
  const confirm = useConfirm();

  const [tokens, setTokens] = useState<ApiTokenView[]>([]);
  const [loading, setLoading] = useState(false);
  const [statusFilter, setStatusFilter] = useState<TokenStatusFilter>("all");
  const [modalOpen, setModalOpen] = useState(false);
  const [creating, setCreating] = useState(false);
  const [formError, setFormError] = useState("");
  const [revokingId, setRevokingId] = useState<number | null>(null);
  const [createdToken, setCreatedToken] =
    useState<CreatedApiTokenResponse | null>(null);
  const [copiedToken, setCopiedToken] = useState(false);

  // Create form state
  const [name, setName] = useState("");
  const [selectedScopes, setSelectedScopes] = useState<PatScope[]>([
    "devices:read",
  ]);
  const [expiresDays, setExpiresDays] = useState<number>(90);

  const reqSeqRef = useRef(0);
  const initializedRef = useRef(false);

  const loadTokens = useCallback(async (silent = false) => {
    const seq = ++reqSeqRef.current;
    if (!silent) setLoading(true);
    try {
      const list = await listApiTokens();
      if (seq !== reqSeqRef.current) return;
      setTokens(list);
    } catch (err) {
      if (seq !== reqSeqRef.current) return;
      if (!silent) {
        toastRef.current(
          err instanceof Error
            ? err.message
            : tRef.current("security.pat.loadFailed"),
          "error",
        );
      }
    } finally {
      if (seq === reqSeqRef.current && !silent) setLoading(false);
    }
  }, []);

  useEffect(() => {
    const silent = initializedRef.current;
    initializedRef.current = true;
    void loadTokens(silent);
  }, [loadTokens, refreshTick]);

  const toggleScope = (scope: PatScope) => {
    setSelectedScopes((prev) =>
      prev.includes(scope) ? prev.filter((s) => s !== scope) : [...prev, scope],
    );
    if (formError) setFormError("");
  };

  const handleCreate = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) {
      setFormError(t("security.pat.errNameRequired"));
      return;
    }
    if (selectedScopes.length === 0) {
      setFormError(t("security.pat.errScopesRequired"));
      return;
    }
    setFormError("");
    setCreating(true);
    try {
      const res = await createApiToken({
        name: name.trim(),
        scopes: selectedScopes,
        expires_in_days: expiresDays > 0 ? expiresDays : undefined,
      });
      setCreatedToken(res);
      setCopiedToken(false);
      setModalOpen(false);
      setName("");
      setSelectedScopes(["devices:read"]);
      setExpiresDays(90);
      showToast(t("security.pat.createSuccess"), "success");
      await loadTokens(true);
    } catch (err) {
      setFormError(
        err instanceof Error ? err.message : t("security.pat.createFailed"),
      );
    } finally {
      setCreating(false);
    }
  };

  const handleRevoke = async (tok: ApiTokenView) => {
    const ok = await confirm({
      title: t("security.pat.revokeTitle"),
      message: t("security.pat.revokeConfirm", { name: tok.name }),
      confirmText: t("security.pat.revokeBtn"),
      danger: true,
    });
    if (!ok) return;
    setRevokingId(tok.id);
    try {
      await revokeApiToken(tok.id);
      showToast(t("security.pat.revokeSuccess"), "success");
      if (createdToken?.token_info.id === tok.id) {
        setCreatedToken(null);
      }
      await loadTokens(true);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("security.pat.revokeFailed"),
        "error",
      );
    } finally {
      setRevokingId(null);
    }
  };

  const handleCopyToken = async () => {
    if (!createdToken) return;
    const ok = await copyToClipboard(createdToken.token);
    if (ok) {
      setCopiedToken(true);
      showToast(t("security.pat.copiedToken"), "success");
      window.setTimeout(() => setCopiedToken(false), 1800);
    } else {
      showToast(t("common.copyFailed"), "error");
    }
  };

  const visibleScopes = SCOPE_OPTIONS.filter(
    (s) => !s.adminOnly || currentUser.is_admin,
  );
  const nowSec = Math.floor(Date.now() / 1000);

  const filteredTokens = useMemo(() => {
    return tokens.filter((tok) => {
      const inactive =
        tok.revoked || (tok.expires_at > 0 && tok.expires_at <= nowSec);
      if (statusFilter === "active") return !inactive;
      if (statusFilter === "revoked") return inactive;
      return true;
    });
  }, [tokens, statusFilter, nowSec]);

  return (
    <section className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800/80 px-5 py-4">
        <div className="flex items-center gap-2.5">
          <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-violet-500/30 bg-violet-500/12 text-violet-400">
            <KeyRound className="h-4 w-4" />
          </div>
          <div>
            <h2 className="text-sm font-semibold text-slate-100">
              {t("security.pat.sectionTitle", { count: tokens.length })}
            </h2>
            <p className="text-xs text-slate-400">
              {t("security.pat.sectionSubtitle")}
            </p>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {tokens.length > 0 && (
            <div className="inline-flex rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
              {(
                [
                  ["all", t("security.pat.filterAll")],
                  ["active", t("security.pat.filterActive")],
                  ["revoked", t("security.pat.filterRevoked")],
                ] as const
              ).map(([k, label]) => (
                <button
                  key={k}
                  type="button"
                  aria-pressed={statusFilter === k}
                  onClick={() => setStatusFilter(k)}
                  className={`rounded-lg px-2.5 py-1 font-medium transition ${
                    statusFilter === k
                      ? "bg-blue-600 text-white"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  {label}
                </button>
              ))}
            </div>
          )}

          <button
            type="button"
            onClick={() => {
              setFormError("");
              setModalOpen(true);
            }}
            className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-xs font-medium text-white transition hover:bg-blue-500"
          >
            <Plus className="h-4 w-4" />
            <span>{t("security.pat.createBtn")}</span>
          </button>
        </div>
      </div>

      {/* Newly created token banner (shown ONCE) */}
      {createdToken && (
        <div className="border-b border-emerald-500/30 bg-emerald-500/10 px-5 py-4">
          <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
            <span className="font-semibold text-emerald-300">
              {t("security.pat.createdBannerTitle", {
                name: createdToken.token_info.name,
              })}
            </span>
            <span className="text-[11px] text-emerald-200/80">
              {t("security.pat.shownOnceHint")}
            </span>
          </div>
          <div className="mt-2.5 flex flex-wrap items-center gap-2">
            <input
              type="text"
              readOnly
              aria-label={t("security.pat.tokenInputAria")}
              value={createdToken.token}
              onFocus={(e) => e.currentTarget.select()}
              className="min-w-0 flex-1 rounded-lg border border-emerald-500/35 bg-slate-950/90 px-3 py-2 font-mono text-xs text-emerald-200 outline-none"
            />
            <button
              type="button"
              onClick={() => void handleCopyToken()}
              className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-2 text-xs font-medium text-white transition hover:bg-emerald-500"
            >
              {copiedToken ? (
                <Check className="h-3.5 w-3.5" />
              ) : (
                <Copy className="h-3.5 w-3.5" />
              )}
              <span>
                {copiedToken ? t("common.copied") : t("common.copy")}
              </span>
            </button>
          </div>
          <div className="mt-2 font-mono text-[11px] text-slate-400">
            curl -H &quot;Authorization: Bearer{" "}
            {createdToken.token_info.token_prefix}…&quot;{" "}
            {window.location.origin}/api/console/devices
          </div>
        </div>
      )}

      {loading && tokens.length === 0 ? (
        <div className="px-5 py-8 text-center text-sm text-slate-500">
          {t("common.loading")}
        </div>
      ) : filteredTokens.length === 0 ? (
        <div className="px-5 py-8 text-center text-sm text-slate-500">
          {t("security.pat.empty")}
        </div>
      ) : (
        <div className="divide-y divide-slate-800/70">
          {filteredTokens.map((tok) => {
            const isExpired =
              !tok.revoked && tok.expires_at > 0 && tok.expires_at <= nowSec;
            return (
              <div
                key={tok.id}
                className="flex flex-wrap items-start justify-between gap-4 px-5 py-3.5 transition hover:bg-slate-800/25"
              >
                <div className="min-w-0 flex-1 space-y-1.5">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="font-medium text-slate-100">
                      {tok.name}
                    </span>
                    <span className="rounded-md bg-slate-950 px-2 py-0.5 font-mono text-[11px] text-slate-400">
                      {tok.token_prefix}…
                    </span>
                    {tok.revoked ? (
                      <ToneBadge tone="rose">
                        {t("devices.share.badgeRevoked")}
                      </ToneBadge>
                    ) : isExpired ? (
                      <ToneBadge tone="slate">
                        {t("devices.share.badgeExpired")}
                      </ToneBadge>
                    ) : (
                      <ToneBadge tone="emerald">
                        {t("devices.share.badgeActive")}
                      </ToneBadge>
                    )}
                  </div>

                  <div className="flex flex-wrap gap-1.5">
                    {tok.scopes.map((sc) => (
                      <ToneBadge
                        key={sc}
                        tone={
                          sc === "admin"
                            ? "violet"
                            : sc === "metrics:read"
                              ? "cyan"
                              : "blue"
                        }
                        className="font-mono"
                      >
                        {sc}
                      </ToneBadge>
                    ))}
                  </div>

                  <div className="flex flex-wrap items-center gap-3 text-[11px] tabular-nums text-slate-400">
                    <span className="inline-flex items-center gap-1">
                      <Clock className="h-3 w-3 text-slate-500" />
                      {tok.expires_at > 0
                        ? t("security.expiresLabel", {
                            time: formatTime(tok.expires_at),
                          })
                        : t("security.pat.neverExpires")}
                    </span>
                    <span>
                      {tok.last_used_at > 0
                        ? t("security.pat.lastUsed", {
                            time: formatRelativeTime(tok.last_used_at),
                            ip: tok.last_used_ip || "-",
                          })
                        : t("security.pat.neverUsed")}
                    </span>
                  </div>
                </div>

                {!tok.revoked && (
                  <button
                    type="button"
                    disabled={revokingId === tok.id}
                    onClick={() => void handleRevoke(tok)}
                    className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs font-medium text-rose-300 transition hover:bg-rose-500/20 disabled:opacity-50"
                  >
                    {revokingId === tok.id ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Trash2 className="h-3.5 w-3.5" />
                    )}
                    <span>{t("security.pat.revokeBtn")}</span>
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}

      <Modal
        open={modalOpen}
        onClose={() => {
          if (!creating) setModalOpen(false);
        }}
        closeOnBackdrop={false}
        title={t("security.pat.modalTitle")}
        size="md"
        footer={
          <>
            <button
              type="button"
              disabled={creating}
              onClick={() => setModalOpen(false)}
              className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
            >
              {t("common.cancel")}
            </button>
            <button
              type="submit"
              form="pat-create-form"
              disabled={creating}
              className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
            >
              {creating && <Loader2 className="h-4 w-4 animate-spin" />}
              <span>
                {creating ? t("common.saving") : t("security.pat.generateBtn")}
              </span>
            </button>
          </>
        }
      >
        <form id="pat-create-form" onSubmit={handleCreate} className="space-y-4">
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
                {t("security.pat.nameLabel")}{" "}
                <span className="text-rose-400">*</span>
              </span>
              <input
                type="text"
                maxLength={120}
                value={name}
                onChange={(e) => {
                  setName(e.target.value);
                  if (formError) setFormError("");
                }}
                placeholder={t("security.pat.namePlaceholder")}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>

            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("security.pat.expiryLabel")}
              </span>
              <select
                value={expiresDays}
                onChange={(e) => setExpiresDays(Number(e.target.value))}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value={30}>{t("security.pat.expiry30d")}</option>
                <option value={90}>{t("security.pat.expiry90d")}</option>
                <option value={365}>{t("security.pat.expiry365d")}</option>
                <option value={0}>{t("security.pat.neverExpires")}</option>
              </select>
            </label>
          </div>

          <fieldset>
            <legend className="mb-2 block text-xs font-medium text-slate-300">
              {t("security.pat.scopesLabel")}{" "}
              <span className="text-rose-400">*</span>
            </legend>
            <div className="space-y-1.5 rounded-xl border border-slate-800 bg-slate-950/60 p-3">
              {visibleScopes.map((sc) => (
                <label
                  key={sc.id}
                  className="flex cursor-pointer items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-xs hover:bg-slate-900"
                >
                  <span className="flex items-center gap-2.5">
                    <input
                      type="checkbox"
                      checked={selectedScopes.includes(sc.id)}
                      onChange={() => toggleScope(sc.id)}
                      className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                    />
                    <span className="font-mono font-medium text-slate-200">
                      {sc.id}
                    </span>
                  </span>
                  <span className="text-slate-400">{t(sc.labelKey)}</span>
                </label>
              ))}
            </div>
          </fieldset>
        </form>
      </Modal>
    </section>
  );
}
