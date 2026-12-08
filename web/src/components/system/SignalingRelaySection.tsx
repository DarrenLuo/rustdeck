import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type FormEvent,
} from "react";
import {
  Activity,
  Copy,
  Globe,
  KeyRound,
  Loader2,
  Pencil,
  Plus,
  Radio,
  RefreshCw,
  Save,
  Server,
  Trash2,
  ZapOff,
} from "lucide-react";
import {
  createRelayNode,
  deleteRelayNode,
  getSignalingStatus,
  kickRelayStream,
  listRelayNodes,
  probeRelayNode,
  updateRelayNode,
} from "../../api/system";
import type {
  ActiveRelayStream,
  RelayNode,
  SignalingStatusResponse,
} from "../../api/types";
import { useConfirm } from "../ConfirmDialog";
import { Modal } from "../Modal";
import { ToneBadge } from "../StatusBadge";
import { useToast } from "../ToastProvider";
import { useI18n } from "../../i18n";
import { copyToClipboard, formatRustDeskId } from "../../utils/format";

interface SignalingRelaySectionProps {
  refreshTick: number;
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let idx = 0;
  let val = bytes;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return `${val >= 10 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

function isValidRelayHostInput(raw: string): boolean {
  const s = raw.trim();
  if (!s || s.length > 250) return false;
  if (s.includes("://") || /[\s/\\]/.test(s)) return false;
  if (s.startsWith("[")) {
    const close = s.indexOf("]");
    if (close <= 1) return false;
    const after = s.slice(close + 1);
    if (!after) return true;
    if (!after.startsWith(":")) return false;
    const port = Number(after.slice(1));
    return Number.isInteger(port) && port >= 1 && port <= 65535;
  }
  const firstColon = s.indexOf(":");
  const lastColon = s.lastIndexOf(":");
  if (firstColon !== lastColon) {
    // Bare IPv6 address (contains >= 2 colons)
    return /^[0-9a-fA-F:]+$/.test(s);
  }
  if (firstColon !== -1) {
    const h = s.slice(0, firstColon);
    const p = s.slice(firstColon + 1);
    if (!h || !/^[A-Za-z0-9.-]+$/.test(h) || h.startsWith(".") || h.endsWith(".")) {
      return false;
    }
    if (!/^\d+$/.test(p)) return false;
    const port = Number(p);
    return Number.isInteger(port) && port >= 1 && port <= 65535;
  }
  return (
    /^[A-Za-z0-9.-]+$/.test(s) &&
    !s.startsWith(".") &&
    !s.endsWith(".") &&
    !s.includes("..")
  );
}

function isValidCidrListInput(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return true;
  if (trimmed.length > 1000) return false;
  const tokens = trimmed
    .split(/[,;\n\r]+/)
    .map((s) => s.trim())
    .filter(Boolean);
  for (const tok of tokens) {
    const parts = tok.split("/");
    if (parts.length > 2) return false;
    const ip = parts[0].trim();
    const prefixRaw = parts.length === 2 ? parts[1].trim() : null;
    const isV4 = /^(\d{1,3}\.){3}\d{1,3}$/.test(ip) && ip.split(".").every((o) => Number(o) <= 255);
    const isV6 = ip.includes(":") && /^[0-9a-fA-F:.]+$/.test(ip);
    if (!isV4 && !isV6) return false;
    if (prefixRaw !== null) {
      if (!/^\d+$/.test(prefixRaw)) return false;
      const p = Number(prefixRaw);
      if (isV4 && (p < 0 || p > 32)) return false;
      if (!isV4 && (p < 0 || p > 128)) return false;
    }
  }
  return true;
}

export function SignalingRelaySection({
  refreshTick,
}: SignalingRelaySectionProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();

  const tRef = useRef(t);
  tRef.current = t;
  const toastRef = useRef(showToast);
  toastRef.current = showToast;
  const reqSeqRef = useRef(0);
  const mountedRef = useRef(true);
  const initializedRef = useRef(false);

  const [status, setStatus] = useState<SignalingStatusResponse | null>(null);
  const [relays, setRelays] = useState<RelayNode[]>([]);
  const [loading, setLoading] = useState(false);
  const [probingIds, setProbingIds] = useState<Set<number>>(() => new Set());
  const [deletingIds, setDeletingIds] = useState<Set<number>>(() => new Set());
  const [kickingUuids, setKickingUuids] = useState<Set<string>>(() => new Set());

  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<RelayNode | null>(null);
  const [name, setName] = useState("");
  const [host, setHost] = useState("");
  const [region, setRegion] = useState("");
  const [cidrRules, setCidrRules] = useState("");
  const [weight, setWeight] = useState("100");
  const [notes, setNotes] = useState("");
  const [enabled, setEnabled] = useState(true);
  const [isDefault, setIsDefault] = useState(false);
  const [formError, setFormError] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadAll = useCallback(async (silent = false) => {
    const seq = ++reqSeqRef.current;
    if (!silent) setLoading(true);
    try {
      const [st, list] = await Promise.all([
        getSignalingStatus(),
        listRelayNodes(),
      ]);
      if (!mountedRef.current || seq !== reqSeqRef.current) return;
      setStatus(st);
      setRelays(list);
    } catch (err) {
      if (!mountedRef.current || seq !== reqSeqRef.current) return;
      if (!silent) {
        toastRef.current(
          err instanceof Error
            ? err.message
            : tRef.current("system.signaling.loadFailed"),
          "error",
        );
      }
    } finally {
      if (mountedRef.current && seq === reqSeqRef.current && !silent) {
        setLoading(false);
      }
    }
  }, []);

  useEffect(() => {
    const silent = initializedRef.current;
    initializedRef.current = true;
    void loadAll(silent);
  }, [loadAll, refreshTick]);

  const closeModal = () => {
    if (submitting) return;
    setModalOpen(false);
    setEditing(null);
  };

  const openCreateModal = () => {
    setEditing(null);
    setName("");
    setHost("");
    setRegion("");
    setCidrRules("");
    setWeight("100");
    setNotes("");
    setEnabled(true);
    setIsDefault(relays.length === 0);
    setFormError("");
    setModalOpen(true);
  };

  const openEditModal = (node: RelayNode) => {
    setEditing(node);
    setName(node.name);
    setHost(node.host);
    setRegion(node.region);
    setCidrRules(node.cidr_rules);
    setWeight(String(node.weight));
    setNotes(node.notes);
    setEnabled(node.enabled);
    setIsDefault(node.is_default);
    setFormError("");
    setModalOpen(true);
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmedName = name.trim();
    const trimmedHost = host.trim();
    if (!trimmedName || !trimmedHost) {
      setFormError(t("system.relays.errRequired"));
      return;
    }
    if (!isValidRelayHostInput(trimmedHost)) {
      setFormError(t("system.relays.errHost"));
      return;
    }
    const weightTrimmed = weight.trim();
    const parsedWeight = Number(weightTrimmed);
    if (
      !weightTrimmed ||
      !Number.isInteger(parsedWeight) ||
      parsedWeight < 1 ||
      parsedWeight > 10000
    ) {
      setFormError(t("system.relays.errWeight"));
      return;
    }
    if (!isValidCidrListInput(cidrRules)) {
      setFormError(t("system.relays.errCidr"));
      return;
    }

    setFormError("");
    setSubmitting(true);
    try {
      const payload = {
        name: trimmedName,
        host: trimmedHost,
        region: region.trim(),
        cidr_rules: cidrRules.trim(),
        weight: parsedWeight,
        enabled,
        is_default: isDefault,
        notes: notes.trim(),
      };
      if (editing) {
        await updateRelayNode(editing.id, payload);
        showToast(t("system.relays.updateSuccess"), "success");
      } else {
        await createRelayNode(payload);
        showToast(t("system.relays.createSuccess"), "success");
      }
      setModalOpen(false);
      setEditing(null);
      await loadAll(false);
    } catch (err) {
      setFormError(
        err instanceof Error ? err.message : t("system.relays.saveFailed"),
      );
    } finally {
      setSubmitting(false);
    }
  };

  const handleProbe = async (node: RelayNode) => {
    setProbingIds((prev) => new Set(prev).add(node.id));
    try {
      const updated = await probeRelayNode(node.id);
      if (updated.healthy) {
        showToast(
          t("system.relays.probeOk", {
            name: updated.name,
            ms: updated.last_latency_ms ?? 1,
          }),
          "success",
        );
      } else {
        showToast(t("system.relays.probeFail", { name: updated.name }), "warning");
      }
      await loadAll(true);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.relays.probeErr"),
        "error",
      );
    } finally {
      setProbingIds((prev) => {
        const next = new Set(prev);
        next.delete(node.id);
        return next;
      });
    }
  };

  const handleDelete = async (node: RelayNode) => {
    const ok = await confirm({
      title: t("system.relays.deleteTitle"),
      message: t("system.relays.deleteConfirm", { name: node.name }),
      confirmText: t("common.delete"),
      danger: true,
    });
    if (!ok) return;
    setDeletingIds((prev) => new Set(prev).add(node.id));
    try {
      await deleteRelayNode(node.id);
      showToast(t("system.relays.deleted"), "success");
      await loadAll(true);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.relays.deleteFailed"),
        "error",
      );
    } finally {
      setDeletingIds((prev) => {
        const next = new Set(prev);
        next.delete(node.id);
        return next;
      });
    }
  };

  const handleKickStream = async (stream: ActiveRelayStream) => {
    const shortUuid =
      stream.uuid.length > 12 ? `${stream.uuid.slice(0, 12)}…` : stream.uuid;
    const ok = await confirm({
      title: t("system.signaling.kickTitle"),
      message: t("system.signaling.kickConfirm", {
        uuid: shortUuid,
        peer: stream.peer_id ? formatRustDeskId(stream.peer_id) : "-",
      }),
      confirmText: t("system.signaling.kickBtn"),
      danger: true,
    });
    if (!ok) return;
    setKickingUuids((prev) => new Set(prev).add(stream.uuid));
    try {
      await kickRelayStream(stream.uuid);
      showToast(t("system.signaling.kickSuccess"), "success");
      await loadAll(true);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.signaling.kickFailed"),
        "error",
      );
    } finally {
      setKickingUuids((prev) => {
        const next = new Set(prev);
        next.delete(stream.uuid);
        return next;
      });
    }
  };

  const handleCopyPublicKey = async (key: string) => {
    const ok = await copyToClipboard(key);
    showToast(
      ok ? t("system.signaling.copiedKey") : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  const rz = status?.rendezvous;
  const rl = status?.builtin_relay;
  const activeStreams = rl?.active_streams ?? [];
  const healthyCount = relays.filter(
    (r) => r.enabled && r.healthy && r.last_checked_at != null,
  ).length;

  return (
    <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <div className="flex h-9 w-9 items-center justify-center rounded-xl border border-cyan-500/30 bg-cyan-500/12 text-cyan-400">
            <Radio className="h-4 w-4" />
          </div>
          <div>
            <h2 className="text-sm font-semibold text-slate-100">
              {t("system.signaling.title")}
            </h2>
            <p className="text-xs text-slate-400">
              {t("system.signaling.subtitle")}
            </p>
          </div>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => void loadAll(false)}
            disabled={loading}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800/80 px-3 py-2 text-xs font-medium text-slate-200 transition hover:bg-slate-700 disabled:opacity-50"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
            <span>{t("system.signaling.refreshBtn")}</span>
          </button>
          <button
            type="button"
            onClick={openCreateModal}
            className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-xs font-medium text-white transition hover:bg-blue-500"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>{t("system.signaling.addRelayBtn")}</span>
          </button>
        </div>
      </div>

      {/* Live Engine Status Cards */}
      <div className="mt-4 grid grid-cols-1 gap-3 lg:grid-cols-2">
        <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="inline-flex items-center gap-2 text-xs font-semibold text-slate-200">
              <Server className="h-3.5 w-3.5 text-cyan-400" />
              {t("system.signaling.rzCardTitle")}
            </span>
            <div className="flex flex-wrap items-center gap-1.5">
              {rz?.enabled && rz.require_key && (
                <ToneBadge tone="cyan">
                  {t("system.signaling.badgeRequireKey")}
                </ToneBadge>
              )}
              {rz?.enabled && rz.always_relay && (
                <ToneBadge tone="amber">
                  {t("system.signaling.badgeAlwaysRelay")}
                </ToneBadge>
              )}
              {rz?.enabled ? (
                <ToneBadge tone="emerald">{t("system.signaling.rzEnabled")}</ToneBadge>
              ) : rz?.proxy_enabled ? (
                <ToneBadge tone="blue">{t("system.signaling.rzProxyMode")}</ToneBadge>
              ) : (
                <ToneBadge tone="slate">{t("system.signaling.rzDisabled")}</ToneBadge>
              )}
            </div>
          </div>
          {rz?.enabled ? (
            <div className="mt-3 space-y-2 text-xs">
              <div className="flex flex-wrap gap-2 font-mono text-[11px] text-slate-400">
                <span>TCP/UDP: {rz.listen_addr}</span>
                <span>·</span>
                <span>
                  {t("system.signaling.natLabel")}: {rz.nat_addr}
                </span>
              </div>
              {rz.public_key && (
                <div className="flex items-center justify-between gap-2 rounded-lg border border-slate-800/80 bg-slate-900/60 px-2.5 py-1.5">
                  <span className="inline-flex min-w-0 items-center gap-1.5 font-mono text-[11px] text-slate-300">
                    <KeyRound className="h-3 w-3 shrink-0 text-cyan-400" />
                    <span className="shrink-0 text-slate-400">
                      {t("system.signaling.pubKeyLabel")}:
                    </span>
                    <span className="truncate" title={rz.public_key}>
                      {rz.public_key}
                    </span>
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleCopyPublicKey(rz.public_key!)}
                    className="inline-flex shrink-0 items-center gap-1 rounded-md border border-slate-700 bg-slate-800 px-2 py-0.5 text-[11px] text-cyan-300 hover:bg-slate-700"
                  >
                    <Copy className="h-3 w-3" />
                    <span>{t("common.copy")}</span>
                  </button>
                </div>
              )}
              <div className="grid grid-cols-3 gap-2 pt-1">
                <div className="rounded-lg border border-slate-800/80 bg-slate-900/70 p-2">
                  <div className="text-[11px] text-slate-400">
                    {t("system.signaling.rzOnlinePeers")}
                  </div>
                  <div className="mt-0.5 font-mono text-sm font-semibold text-emerald-300">
                    {rz.metrics?.registered_peers ?? 0}
                  </div>
                </div>
                <div className="rounded-lg border border-slate-800/80 bg-slate-900/70 p-2">
                  <div className="text-[11px] text-slate-400">
                    {t("system.signaling.rzAclMode")}
                  </div>
                  <div className="mt-0.5 font-mono text-sm font-semibold text-cyan-300">
                    {rz.acl_mode || "permissive"}
                  </div>
                </div>
                <div className="rounded-lg border border-slate-800/80 bg-slate-900/70 p-2">
                  <div className="text-[11px] text-slate-400">
                    {t("system.signaling.rzAclDenied")}
                  </div>
                  <div className="mt-0.5 font-mono text-sm font-semibold text-amber-300">
                    {(rz.metrics?.punch_acl_denied ?? 0) +
                      (rz.metrics?.relay_acl_denied ?? 0)}
                  </div>
                </div>
              </div>
            </div>
          ) : (
            <p className="mt-2.5 text-xs leading-relaxed text-slate-400">
              {rz?.proxy_enabled
                ? t("system.signaling.rzHintProxy")
                : t("system.signaling.rzHintDisabled")}
            </p>
          )}
        </div>

        <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-4">
          <div className="flex items-center justify-between gap-2">
            <span className="inline-flex items-center gap-2 text-xs font-semibold text-slate-200">
              <Globe className="h-3.5 w-3.5 text-violet-400" />
              {t("system.signaling.rlCardTitle")}
            </span>
            {rl?.enabled ? (
              <ToneBadge tone="emerald">{t("system.signaling.rlEnabled")}</ToneBadge>
            ) : (
              <ToneBadge tone="slate">{t("system.signaling.rlDisabled")}</ToneBadge>
            )}
          </div>
          {rl?.enabled ? (
            <div className="mt-3 space-y-2 text-xs">
              <div className="flex flex-wrap gap-2 font-mono text-[11px] text-slate-400">
                <span>TCP: {rl.listen_addr}</span>
                {rl.public_host && (
                  <>
                    <span>·</span>
                    <span>
                      {t("system.signaling.publicLabel")}: {rl.public_host}
                    </span>
                  </>
                )}
              </div>
              <div className="grid grid-cols-2 gap-2 pt-1">
                <div className="rounded-lg border border-slate-800/80 bg-slate-900/70 p-2">
                  <div className="text-[11px] text-slate-400">
                    {t("system.signaling.rlActiveStreams")}
                  </div>
                  <div className="mt-0.5 font-mono text-sm font-semibold text-violet-300">
                    {rl.metrics?.active_streams ?? 0}
                  </div>
                </div>
                <div className="rounded-lg border border-slate-800/80 bg-slate-900/70 p-2">
                  <div className="text-[11px] text-slate-400">
                    {t("system.signaling.rlTotalBytes")}
                  </div>
                  <div className="mt-0.5 font-mono text-sm font-semibold text-slate-200">
                    {formatBytes(rl.metrics?.total_bytes_forwarded ?? 0)}
                  </div>
                </div>
              </div>
            </div>
          ) : (
            <p className="mt-2.5 text-xs leading-relaxed text-slate-400">
              {t("system.signaling.rlHintDisabled")}
            </p>
          )}
        </div>
      </div>

      {/* Active Built-in Relay Streams (when any) */}
      {activeStreams.length > 0 && (
        <div className="mt-4 rounded-xl border border-violet-500/25 bg-violet-500/10 p-3.5">
          <h3 className="text-xs font-semibold text-violet-200">
            {t("system.signaling.streamsTitle", { count: activeStreams.length })}
          </h3>
          <div className="mt-2 space-y-2">
            {activeStreams.map((st) => {
              const shortUuid =
                st.uuid.length > 12 ? `${st.uuid.slice(0, 12)}…` : st.uuid;
              const kicking = kickingUuids.has(st.uuid);
              return (
                <div
                  key={st.uuid}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-slate-800 bg-slate-950/70 px-3 py-2 text-xs"
                >
                  <div className="min-w-0 space-y-0.5 font-mono">
                    <div className="flex flex-wrap items-center gap-2 text-slate-200">
                      <span>
                        {st.peer_id ? formatRustDeskId(st.peer_id) : "-"}
                      </span>
                      <span className="text-slate-500" title={st.uuid}>
                        ({shortUuid})
                      </span>
                      <ToneBadge tone="violet">
                        {formatBytes(st.bytes_forwarded)}
                      </ToneBadge>
                    </div>
                    <div className="text-[11px] text-slate-400">
                      {st.addr_a} ⇄ {st.addr_b}
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={kicking}
                    onClick={() => void handleKickStream(st)}
                    className="inline-flex items-center gap-1 rounded-lg border border-rose-500/35 bg-rose-500/12 px-2.5 py-1 text-xs font-medium text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                  >
                    {kicking ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : (
                      <ZapOff className="h-3 w-3" />
                    )}
                    <span>{t("system.signaling.kickBtn")}</span>
                  </button>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Managed Multi-hbbr Relay Pool */}
      <div className="mt-4">
        <h3 className="mb-2.5 text-xs font-semibold text-slate-300">
          {t("system.relays.listTitle", {
            healthy: healthyCount,
            total: relays.length,
          })}
        </h3>

        {relays.length === 0 ? (
          <div className="rounded-xl border border-dashed border-slate-800 bg-slate-950/40 px-4 py-6 text-center text-xs text-slate-400">
            {status?.default_relay_host
              ? t("system.relays.empty", { fallback: status.default_relay_host })
              : t("system.relays.emptyNoFallback")}
          </div>
        ) : (
          <div className="space-y-2.5">
            {relays.map((node) => {
              const probing = probingIds.has(node.id);
              return (
                <div
                  key={node.id}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-slate-800 bg-slate-950/60 p-3.5"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <span className="text-sm font-semibold text-slate-100">
                        {node.name}
                      </span>
                      {node.is_default && (
                        <ToneBadge tone="blue">
                          {t("system.relays.badgeDefault")}
                        </ToneBadge>
                      )}
                      {!node.enabled ? (
                        <ToneBadge tone="slate">
                          {t("system.relays.badgeDisabled")}
                        </ToneBadge>
                      ) : node.last_checked_at == null ? (
                        <ToneBadge tone="amber">
                          {t("system.relays.badgeUnchecked")}
                        </ToneBadge>
                      ) : node.healthy ? (
                        <ToneBadge tone="emerald">
                          {t("system.relays.badgeHealthy")}
                          {node.last_latency_ms != null
                            ? ` · ${t("system.relays.latency", { ms: node.last_latency_ms })}`
                            : ""}
                        </ToneBadge>
                      ) : (
                        <ToneBadge tone="rose">
                          {t("system.relays.badgeUnhealthy")}
                        </ToneBadge>
                      )}
                      {node.region && (
                        <ToneBadge tone="cyan">{node.region}</ToneBadge>
                      )}
                      <ToneBadge tone="slate">
                        {t("system.relays.weight", { weight: node.weight })}
                      </ToneBadge>
                    </div>
                    <div className="flex flex-wrap items-center gap-2 font-mono text-xs text-slate-400">
                      <span className="break-all text-slate-300">{node.host}</span>
                      {node.cidr_rules && (
                        <span className="break-all text-cyan-300/90">
                          · {t("system.relays.cidrTag", { cidrs: node.cidr_rules })}
                        </span>
                      )}
                    </div>
                    {node.notes && (
                      <p className="break-words text-xs text-slate-500">
                        {node.notes}
                      </p>
                    )}
                  </div>

                  <div className="flex shrink-0 items-center gap-1.5">
                    <button
                      type="button"
                      disabled={probing}
                      onClick={() => void handleProbe(node)}
                      className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/35 bg-cyan-500/12 px-2.5 py-1.5 text-xs font-medium text-cyan-300 transition hover:bg-cyan-500/20 disabled:opacity-50"
                    >
                      {probing ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Activity className="h-3.5 w-3.5" />
                      )}
                      <span>{t("system.relays.probeBtn")}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => openEditModal(node)}
                      className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2.5 py-1.5 text-xs text-slate-200 transition hover:bg-slate-700"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                      <span>{t("common.edit")}</span>
                    </button>
                    <button
                      type="button"
                      disabled={deletingIds.has(node.id)}
                      onClick={() => void handleDelete(node)}
                      className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 transition hover:bg-rose-500/20 disabled:opacity-50"
                    >
                      {deletingIds.has(node.id) ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="h-3.5 w-3.5" />
                      )}
                      <span>{t("common.delete")}</span>
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      {/* Add / Edit Relay Node Modal */}
      <Modal
        open={modalOpen}
        onClose={closeModal}
        closeOnBackdrop={false}
        title={
          editing
            ? t("system.relays.modalEditTitle", { name: editing.name })
            : t("system.relays.modalCreateTitle")
        }
        size="md"
        footer={
          <>
            <button
              type="button"
              disabled={submitting}
              onClick={closeModal}
              className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
            >
              {t("common.cancel")}
            </button>
            <button
              type="submit"
              form="relay-node-form"
              disabled={submitting}
              className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
            >
              {submitting ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <Save className="h-4 w-4" />
              )}
              <span>{submitting ? t("common.saving") : t("common.save")}</span>
            </button>
          </>
        }
      >
        <form id="relay-node-form" onSubmit={handleSubmit} className="space-y-3.5">
          {formError && (
            <div
              role="alert"
              className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
            >
              {formError}
            </div>
          )}
          <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.relays.fieldName")} <span className="text-rose-400">*</span>
              </span>
              <input
                type="text"
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder={t("system.relays.fieldNamePlaceholder")}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.relays.fieldHost")} <span className="text-rose-400">*</span>
              </span>
              <input
                type="text"
                value={host}
                onChange={(e) => setHost(e.target.value)}
                placeholder={t("system.relays.fieldHostPlaceholder")}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
          </div>

          <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.relays.fieldRegion")}
              </span>
              <input
                type="text"
                value={region}
                onChange={(e) => setRegion(e.target.value)}
                placeholder={t("system.relays.fieldRegionPlaceholder")}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("system.relays.fieldWeight")}
              </span>
              <input
                type="number"
                min={1}
                max={10000}
                step={1}
                value={weight}
                onChange={(e) => setWeight(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
          </div>

          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("system.relays.fieldCidr")}
            </span>
            <input
              type="text"
              value={cidrRules}
              onChange={(e) => setCidrRules(e.target.value)}
              placeholder={t("system.relays.fieldCidrPlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>

          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("system.relays.fieldNotes")}
            </span>
            <input
              type="text"
              value={notes}
              onChange={(e) => setNotes(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>

          <div className="flex flex-wrap gap-4 pt-1 text-xs text-slate-200">
            <label className="inline-flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={enabled}
                onChange={(e) => setEnabled(e.target.checked)}
                className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
              />
              <span>{t("system.relays.optEnabled")}</span>
            </label>
            <label className="inline-flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={isDefault}
                onChange={(e) => setIsDefault(e.target.checked)}
                className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
              />
              <span>{t("system.relays.optDefault")}</span>
            </label>
          </div>
        </form>
      </Modal>
    </section>
  );
}
