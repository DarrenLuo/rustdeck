import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import {
  Check,
  Copy,
  KeyRound,
  Loader2,
  Pencil,
  Plus,
  Save,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import {
  createOidcProvider,
  deleteOidcProvider,
  listOidcProviders,
  updateOidcProvider,
} from "../../api/oidc";
import type { OidcProviderView } from "../../api/types";
import { useI18n } from "../../i18n";
import { copyToClipboard } from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { Modal } from "../Modal";
import { PasswordInput } from "../PasswordInput";
import { ToneBadge } from "../StatusBadge";
import { useToast } from "../ToastProvider";

interface OidcProvidersSectionProps {
  refreshTick: number;
}

export function OidcProvidersSection({ refreshTick }: OidcProvidersSectionProps) {
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;
  const { showToast } = useToast();
  const toastRef = useRef(showToast);
  toastRef.current = showToast;
  const confirm = useConfirm();
  const reqSeqRef = useRef(0);
  const initializedRef = useRef(false);

  const [providers, setProviders] = useState<OidcProviderView[]>([]);
  const [loading, setLoading] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<OidcProviderView | null>(null);
  const [formError, setFormError] = useState("");
  const [saving, setSaving] = useState(false);
  const [deletingId, setDeletingId] = useState<number | null>(null);
  const [copiedCb, setCopiedCb] = useState(false);

  // Form fields
  const [name, setName] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [issuer, setIssuer] = useState("");
  const [clientId, setClientId] = useState("");
  const [clientSecret, setClientSecret] = useState("");
  const [authUrl, setAuthUrl] = useState("");
  const [tokenUrl, setTokenUrl] = useState("");
  const [userinfoUrl, setUserinfoUrl] = useState("");
  const [scopes, setScopes] = useState("openid profile email");
  const [usernameClaim, setUsernameClaim] = useState("preferred_username");
  const [groupsClaim, setGroupsClaim] = useState("groups");
  const [adminGroup, setAdminGroup] = useState("");
  const [autoCreateUsers, setAutoCreateUsers] = useState(true);
  const [enabled, setEnabled] = useState(true);
  const [showManualUrls, setShowManualUrls] = useState(false);

  const callbackUrl = `${window.location.origin}/api/oidc/callback`;

  const loadProviders = useCallback(async (silent = false) => {
    const seq = ++reqSeqRef.current;
    if (!silent) setLoading(true);
    try {
      const list = await listOidcProviders();
      if (seq !== reqSeqRef.current) return;
      setProviders(list);
    } catch (err) {
      if (seq !== reqSeqRef.current) return;
      if (!silent) {
        toastRef.current(
          err instanceof Error
            ? err.message
            : tRef.current("system.oidc.loadFailed"),
          "error",
        );
      }
    } finally {
      if (seq === reqSeqRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    const silent = initializedRef.current;
    initializedRef.current = true;
    void loadProviders(silent);
  }, [loadProviders, refreshTick]);

  useEffect(() => {
    if (!modalOpen) return;
    setFormError("");
    if (editing) {
      setName(editing.name);
      setDisplayName(editing.display_name);
      setIssuer(editing.issuer);
      setClientId(editing.client_id);
      setClientSecret("");
      setAuthUrl(editing.auth_url);
      setTokenUrl(editing.token_url);
      setUserinfoUrl(editing.userinfo_url);
      setScopes(editing.scopes || "openid profile email");
      setUsernameClaim(editing.username_claim || "preferred_username");
      setGroupsClaim(editing.groups_claim || "groups");
      setAdminGroup(editing.admin_group || "");
      setAutoCreateUsers(editing.auto_create_users);
      setEnabled(editing.enabled);
      setShowManualUrls(
        Boolean(editing.auth_url || editing.token_url || editing.userinfo_url),
      );
    } else {
      setName("");
      setDisplayName("");
      setIssuer("");
      setClientId("");
      setClientSecret("");
      setAuthUrl("");
      setTokenUrl("");
      setUserinfoUrl("");
      setScopes("openid profile email");
      setUsernameClaim("preferred_username");
      setGroupsClaim("groups");
      setAdminGroup("");
      setAutoCreateUsers(true);
      setEnabled(true);
      setShowManualUrls(false);
    }
  }, [modalOpen, editing]);

  const handleCopyCallback = async () => {
    const ok = await copyToClipboard(callbackUrl);
    if (ok) {
      setCopiedCb(true);
      showToast(t("system.oidc.callbackCopied"), "success");
      window.setTimeout(() => setCopiedCb(false), 1800);
    } else {
      showToast(t("common.copyFailed"), "error");
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim() || !displayName.trim() || !clientId.trim()) {
      setFormError(t("system.oidc.errRequired"));
      return;
    }
    if (!issuer.trim() && (!authUrl.trim() || !tokenUrl.trim())) {
      setFormError(t("system.oidc.errEndpointRequired"));
      return;
    }
    let migrateLinksOnIssuerChange = false;
    if (editing) {
      const prevIssuer = (editing.issuer || "").trim().replace(/\/+$/, "");
      const nextIssuer = issuer.trim().replace(/\/+$/, "");
      const authorityChanged =
        prevIssuer !== nextIssuer ||
        (!nextIssuer &&
          (editing.auth_url.trim() !== authUrl.trim() ||
            editing.token_url.trim() !== tokenUrl.trim()));
      if (authorityChanged) {
        const ok = await confirm({
          title: t("system.oidc.issuerChangeTitle"),
          message: t("system.oidc.issuerChangeConfirm"),
          confirmText: t("system.oidc.issuerChangeBtn"),
          danger: true,
        });
        if (!ok) return;
        migrateLinksOnIssuerChange = true;
      }
    }
    setFormError("");
    setSaving(true);
    try {
      const payload = {
        name: name.trim(),
        display_name: displayName.trim(),
        issuer: issuer.trim(),
        client_id: clientId.trim(),
        ...(clientSecret.trim() ? { client_secret: clientSecret.trim() } : {}),
        auth_url: authUrl.trim(),
        token_url: tokenUrl.trim(),
        userinfo_url: userinfoUrl.trim(),
        scopes: scopes.trim() || "openid profile email",
        username_claim: usernameClaim.trim() || "preferred_username",
        groups_claim: groupsClaim.trim() || "groups",
        admin_group: adminGroup.trim(),
        auto_create_users: autoCreateUsers,
        enabled,
        ...(migrateLinksOnIssuerChange
          ? { migrate_links_on_issuer_change: true }
          : {}),
      };
      if (editing) {
        await updateOidcProvider(editing.id, payload);
        showToast(t("system.oidc.updateSuccess"), "success");
      } else {
        await createOidcProvider(payload);
        showToast(t("system.oidc.createSuccess"), "success");
      }
      setModalOpen(false);
      setEditing(null);
      await loadProviders(true);
    } catch (err) {
      setFormError(
        err instanceof Error ? err.message : t("system.oidc.saveFailed"),
      );
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async (p: OidcProviderView) => {
    const ok = await confirm({
      title: t("system.oidc.deleteTitle"),
      message: t("system.oidc.deleteConfirm", { name: p.display_name }),
      confirmText: t("common.delete"),
      danger: true,
    });
    if (!ok) return;
    setDeletingId(p.id);
    try {
      await deleteOidcProvider(p.id);
      showToast(t("system.oidc.deleted"), "success");
      await loadProviders(true);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.oidc.deleteFailed"),
        "error",
      );
    } finally {
      setDeletingId(null);
    }
  };

  return (
    <section className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800/80 px-5 py-4">
        <div className="flex items-center gap-2.5">
          <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-cyan-500/30 bg-cyan-500/12 text-cyan-400">
            <KeyRound className="h-4 w-4" />
          </div>
          <div>
            <h2 className="text-sm font-semibold text-slate-100">
              {t("system.oidc.sectionTitle", { count: providers.length })}
            </h2>
            <p className="text-xs text-slate-400">
              {t("system.oidc.sectionSubtitle")}
            </p>
          </div>
        </div>

        <button
          type="button"
          onClick={() => {
            setEditing(null);
            setModalOpen(true);
          }}
          className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-xs font-medium text-white transition hover:bg-blue-500"
        >
          <Plus className="h-4 w-4" />
          <span>{t("system.oidc.createBtn")}</span>
        </button>
      </div>

      {/* Callback URI banner */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-800/70 bg-slate-950/50 px-5 py-3 text-xs">
        <div className="flex flex-wrap items-center gap-2 text-slate-400">
          <span className="font-medium text-slate-300">
            {t("system.oidc.callbackLabel")}:
          </span>
          <code className="rounded-md border border-slate-800 bg-slate-900 px-2 py-0.5 font-mono text-[11px] text-cyan-300">
            {callbackUrl}
          </code>
        </div>
        <button
          type="button"
          onClick={() => void handleCopyCallback()}
          className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2.5 py-1 text-[11px] text-slate-200 transition hover:bg-slate-700"
        >
          {copiedCb ? (
            <Check className="h-3 w-3 text-emerald-400" />
          ) : (
            <Copy className="h-3 w-3" />
          )}
          <span>{copiedCb ? t("common.copied") : t("common.copy")}</span>
        </button>
      </div>

      {loading && providers.length === 0 ? (
        <div className="px-5 py-10 text-center text-sm text-slate-500">
          {t("common.loading")}
        </div>
      ) : providers.length === 0 ? (
        <div className="px-5 py-10 text-center text-sm text-slate-500">
          {t("system.oidc.empty")}
        </div>
      ) : (
        <div className="divide-y divide-slate-800/70">
          {providers.map((p) => (
            <div
              key={p.id}
              className="flex flex-wrap items-start justify-between gap-4 px-5 py-4 transition hover:bg-slate-800/25"
            >
              <div className="min-w-0 flex-1 space-y-1.5">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="font-medium text-slate-100">
                    {p.display_name}
                  </span>
                  <ToneBadge tone="slate" className="font-mono">
                    {p.name}
                  </ToneBadge>
                  <ToneBadge tone={p.enabled ? "emerald" : "slate"}>
                    {p.enabled
                      ? t("common.enabled")
                      : t("system.webhook.statusDisabled")}
                  </ToneBadge>
                  {p.auto_create_users && (
                    <ToneBadge tone="blue">
                      {t("system.oidc.badgeJit")}
                    </ToneBadge>
                  )}
                  {p.admin_group && (
                    <ToneBadge tone="violet">
                      <ShieldCheck className="h-3 w-3" />
                      <span>
                        {t("system.oidc.badgeAdminGroup", {
                          group: p.admin_group,
                        })}
                      </span>
                    </ToneBadge>
                  )}
                </div>

                <div className="max-w-xl truncate font-mono text-xs text-slate-400">
                  {p.issuer || p.auth_url}
                </div>
                <div className="text-[11px] text-slate-500">
                  Client ID:{" "}
                  <span className="font-mono text-slate-400">{p.client_id}</span>
                  {" · "}
                  Scopes:{" "}
                  <span className="font-mono text-slate-400">{p.scopes}</span>
                </div>
              </div>

              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    setEditing(p);
                    setModalOpen(true);
                  }}
                  className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2.5 py-1.5 text-xs text-slate-200 transition hover:bg-slate-700"
                >
                  <Pencil className="h-3.5 w-3.5" />
                  <span>{t("common.edit")}</span>
                </button>
                <button
                  type="button"
                  disabled={deletingId === p.id}
                  onClick={() => void handleDelete(p)}
                  className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 transition hover:bg-rose-500/20 disabled:opacity-50"
                >
                  {deletingId === p.id ? (
                    <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  ) : (
                    <Trash2 className="h-3.5 w-3.5" />
                  )}
                  <span>{t("common.delete")}</span>
                </button>
              </div>
            </div>
          ))}
        </div>
      )}

      <Modal
        open={modalOpen}
        onClose={() => {
          if (!saving) {
            setModalOpen(false);
            setEditing(null);
          }
        }}
        closeOnBackdrop={false}
        title={
          editing
            ? t("system.oidc.editTitle", { name: editing.display_name })
            : t("system.oidc.createTitle")
        }
        size="lg"
        footer={
          <>
            <button
              type="button"
              disabled={saving}
              onClick={() => {
                setModalOpen(false);
                setEditing(null);
              }}
              className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
            >
              {t("common.cancel")}
            </button>
            <button
              type="submit"
              form="oidc-provider-form"
              disabled={saving}
              className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
            >
              {saving ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <Save className="h-4 w-4" />
              )}
              <span>{saving ? t("common.saving") : t("common.save")}</span>
            </button>
          </>
        }
      >
        <form
          id="oidc-provider-form"
          onSubmit={handleSubmit}
          autoComplete="off"
          className="space-y-4"
        >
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
                {t("system.oidc.fieldName")}{" "}
                <span className="text-rose-400">*</span>
              </span>
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="authentik"
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>

            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.oidc.fieldDisplayName")}{" "}
                <span className="text-rose-400">*</span>
              </span>
              <input
                type="text"
                value={displayName}
                onChange={(e) => setDisplayName(e.target.value)}
                placeholder="Authentik SSO"
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
          </div>

          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("system.oidc.fieldIssuer")}
            </span>
            <input
              type="url"
              value={issuer}
              onChange={(e) => setIssuer(e.target.value)}
              placeholder="https://idp.example.com/application/o/rustdeck/"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
            />
            <span className="mt-1 block text-[11px] text-slate-500">
              {t("system.oidc.fieldIssuerHint")}
            </span>
          </label>

          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.oidc.fieldClientId")}{" "}
                <span className="text-rose-400">*</span>
              </span>
              <input
                type="text"
                autoComplete="off"
                value={clientId}
                onChange={(e) => setClientId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>

            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.oidc.fieldClientSecret")}
              </span>
              <PasswordInput
                autoComplete="new-password"
                value={clientSecret}
                onChange={(e) => setClientSecret(e.target.value)}
                placeholder={
                  editing?.has_client_secret
                    ? t("system.oidc.keepSecretPlaceholder")
                    : t("system.oidc.optionalSecretPlaceholder")
                }
                className="w-full rounded-lg border border-slate-700 bg-slate-950 py-2 pr-10 pl-3 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
          </div>

          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.oidc.fieldScopes")}
              </span>
              <input
                type="text"
                value={scopes}
                onChange={(e) => setScopes(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.oidc.fieldUsernameClaim")}
              </span>
              <input
                type="text"
                value={usernameClaim}
                onChange={(e) => setUsernameClaim(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
          </div>

          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.oidc.fieldGroupsClaim")}
              </span>
              <input
                type="text"
                value={groupsClaim}
                onChange={(e) => setGroupsClaim(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.oidc.fieldAdminGroup")}
              </span>
              <input
                type="text"
                value={adminGroup}
                onChange={(e) => setAdminGroup(e.target.value)}
                placeholder="rustdeck-admins"
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
          </div>

          <div>
            <button
              type="button"
              aria-expanded={showManualUrls}
              onClick={() => setShowManualUrls((v) => !v)}
              className="text-xs font-medium text-blue-400 hover:text-blue-300"
            >
              {showManualUrls
                ? t("system.oidc.hideManualEndpoints")
                : t("system.oidc.showManualEndpoints")}
            </button>
            {showManualUrls && (
              <div className="mt-2.5 space-y-3 rounded-xl border border-slate-800 bg-slate-950/50 p-3.5">
                <label className="block">
                  <span className="mb-1 block text-xs font-medium text-slate-300">
                    {t("system.oidc.fieldAuthUrl")}
                  </span>
                  <input
                    type="url"
                    value={authUrl}
                    onChange={(e) => setAuthUrl(e.target.value)}
                    placeholder="https://github.com/login/oauth/authorize"
                    className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-1.5 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
                  />
                </label>
                <label className="block">
                  <span className="mb-1 block text-xs font-medium text-slate-300">
                    {t("system.oidc.fieldTokenUrl")}
                  </span>
                  <input
                    type="url"
                    value={tokenUrl}
                    onChange={(e) => setTokenUrl(e.target.value)}
                    placeholder="https://github.com/login/oauth/access_token"
                    className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-1.5 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
                  />
                </label>
                <label className="block">
                  <span className="mb-1 block text-xs font-medium text-slate-300">
                    {t("system.oidc.fieldUserinfoUrl")}
                  </span>
                  <input
                    type="url"
                    value={userinfoUrl}
                    onChange={(e) => setUserinfoUrl(e.target.value)}
                    placeholder="https://api.github.com/user"
                    className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-1.5 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
                  />
                </label>
              </div>
            )}
          </div>

          <div className="flex flex-wrap gap-5 pt-1 text-xs text-slate-300">
            <label className="inline-flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={autoCreateUsers}
                onChange={(e) => setAutoCreateUsers(e.target.checked)}
                className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
              />
              <span>{t("system.oidc.optAutoCreate")}</span>
            </label>
            <label className="inline-flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={enabled}
                onChange={(e) => setEnabled(e.target.checked)}
                className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
              />
              <span>{t("common.enabled")}</span>
            </label>
          </div>
        </form>
      </Modal>
    </section>
  );
}
