import { useCallback, useEffect, useState } from "react";
import {
  KeyRound,
  LogOut,
  MonitorSmartphone,
  ShieldCheck,
  ShieldOff,
  Users,
} from "lucide-react";
import {
  getTwoFaStatus,
  listSessions,
  revokeOtherSessions,
  revokeSession,
  setupTwoFa,
} from "../api/security";
import type {
  SessionInfo,
  TwoFaSetupResponse,
  TwoFaStatus,
  User,
} from "../api/types";
import { useConfirm } from "../components/ConfirmDialog";
import {
  DisableTwoFaModal,
  EnableTwoFaModal,
  RecoveryCodesModal,
} from "../components/security/TwoFaModals";
import { ToneBadge, TwoFaBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import {
  formatRelativeTime,
  formatRustDeskId,
  formatTime,
} from "../utils/format";

interface SecurityPageProps {
  currentUser: User;
  refreshTick: number;
  onUserUpdated: () => Promise<void>;
}

export function SecurityPage({
  currentUser,
  refreshTick,
  onUserUpdated,
}: SecurityPageProps) {
  const { showToast } = useToast();
  const confirm = useConfirm();

  const [twoFaStatus, setTwoFaStatus] = useState<TwoFaStatus>({
    enabled: Boolean(currentUser.totp_enabled),
    recovery_codes_remaining: 0,
  });
  const [sessions, setSessions] = useState<SessionInfo[]>([]);
  const [showAllUsers, setShowAllUsers] = useState(false);
  const [loading, setLoading] = useState(false);

  const [setupData, setSetupData] = useState<TwoFaSetupResponse | null>(null);
  const [recoveryCodes, setRecoveryCodes] = useState<string[] | null>(null);
  const [disableOpen, setDisableOpen] = useState(false);
  const [startingSetup, setStartingSetup] = useState(false);

  const loadData = useCallback(async () => {
    setLoading(true);
    try {
      const [statusRes, sessionsRes] = await Promise.all([
        getTwoFaStatus(),
        listSessions(currentUser.is_admin && showAllUsers),
      ]);
      setTwoFaStatus(statusRes);
      setSessions(sessionsRes);
    } catch (err) {
      showToast(err instanceof Error ? err.message : "加载安全信息失败", "error");
    } finally {
      setLoading(false);
    }
  }, [currentUser.is_admin, showAllUsers, showToast]);

  useEffect(() => {
    void loadData();
  }, [loadData, refreshTick]);

  const handleStartSetup = async () => {
    setStartingSetup(true);
    try {
      const res = await setupTwoFa();
      setSetupData(res);
    } catch (err) {
      showToast(err instanceof Error ? err.message : "生成 2FA 密钥失败", "error");
    } finally {
      setStartingSetup(false);
    }
  };

  const handleRevokeSession = async (session: SessionInfo) => {
    const ok = await confirm({
      title: "踢出终端会话",
      message: session.is_current
        ? "确认踢出当前正在使用的会话？操作后将立即退出控制台。"
        : `确认强制下线终端「${session.device_name || session.device_id || "未知终端"}」(${session.ip || "未知 IP"})？`,
      confirmText: "踢出下线",
      danger: true,
    });
    if (!ok) return;
    try {
      await revokeSession(session.id);
      showToast("该终端会话已踢出下线", "success");
      await loadData();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "踢出失败", "error");
    }
  };

  const handleRevokeOthers = async () => {
    const ok = await confirm({
      title: "踢出其他全部终端",
      message: "确认使当前账号在所有其他浏览器与 RustDesk 客户端的登录凭证全部失效？",
      confirmText: "全部踢出",
      danger: true,
    });
    if (!ok) return;
    try {
      const res = await revokeOtherSessions();
      showToast(`已踢出 ${res.revoked} 个其他终端会话`, "success");
      await loadData();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "操作失败", "error");
    }
  };

  const otherMySessionsCount = sessions.filter(
    (s) => s.user_id === currentUser.id && !s.is_current,
  ).length;

  return (
    <div className="space-y-6">
      {/* TOTP 2FA Card */}
      <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex items-start gap-3.5">
            <div
              className={`flex h-11 w-11 shrink-0 items-center justify-center rounded-2xl border ${
                twoFaStatus.enabled
                  ? "border-emerald-500/30 bg-emerald-500/12 text-emerald-400"
                  : "border-slate-700 bg-slate-800/80 text-slate-400"
              }`}
            >
              {twoFaStatus.enabled ? (
                <ShieldCheck className="h-5 w-5" />
              ) : (
                <ShieldOff className="h-5 w-5" />
              )}
            </div>
            <div className="space-y-1.5">
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="text-base font-semibold text-slate-100">
                  TOTP 双因素认证 (2FA)
                </h2>
                <TwoFaBadge enabled={twoFaStatus.enabled} />
                {twoFaStatus.enabled && (
                  <ToneBadge tone="blue" className="font-mono">
                    <KeyRound className="h-3 w-3" />
                    <span>剩余恢复码: {twoFaStatus.recovery_codes_remaining} / 8</span>
                  </ToneBadge>
                )}
              </div>
              <p className="max-w-2xl text-xs leading-5 text-slate-400">
                启用后，无论是 Web 控制台还是官方 RustDesk 客户端登录账号，均需通过标准 RFC 6238 TOTP 动态验证码或一次性恢复码完成二次校验。
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            {twoFaStatus.enabled ? (
              <button
                type="button"
                onClick={() => setDisableOpen(true)}
                className="inline-flex items-center gap-1.5 rounded-xl border border-rose-500/35 bg-rose-500/12 px-4 py-2 text-sm font-medium text-rose-300 transition hover:bg-rose-500/20"
              >
                <ShieldOff className="h-4 w-4" />
                <span>关闭 2FA</span>
              </button>
            ) : (
              <button
                type="button"
                disabled={startingSetup}
                onClick={handleStartSetup}
                className="inline-flex items-center gap-1.5 rounded-xl bg-emerald-600 px-4 py-2 text-sm font-medium text-white transition hover:bg-emerald-500 disabled:opacity-50"
              >
                <ShieldCheck className="h-4 w-4" />
                <span>{startingSetup ? "准备中..." : "启用 2FA"}</span>
              </button>
            )}
          </div>
        </div>
      </section>

      {/* Sessions Card */}
      <section className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800/80 px-5 py-4">
          <div className="flex items-center gap-2.5">
            <MonitorSmartphone className="h-4 w-4 text-blue-400" />
            <div>
              <h2 className="text-sm font-semibold text-slate-100">
                已登录终端会话 ({sessions.length})
              </h2>
              <p className="text-xs text-slate-400">
                查看 Web 控制台与各 RustDesk 客户端持有的活跃登录令牌，可随时强制下线
              </p>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {currentUser.is_admin && (
              <button
                type="button"
                onClick={() => setShowAllUsers((v) => !v)}
                className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition ${
                  showAllUsers
                    ? "border-blue-500/40 bg-blue-500/15 text-blue-300"
                    : "border-slate-700 bg-slate-800 text-slate-300 hover:bg-slate-700"
                }`}
              >
                <Users className="h-3.5 w-3.5" />
                <span>{showAllUsers ? "全部用户会话" : "仅查看我的会话"}</span>
              </button>
            )}

            <button
              type="button"
              onClick={handleRevokeOthers}
              disabled={otherMySessionsCount === 0}
              className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/35 bg-amber-500/12 px-3 py-1.5 text-xs font-medium text-amber-300 transition hover:bg-amber-500/20 disabled:opacity-40"
            >
              <LogOut className="h-3.5 w-3.5" />
              <span>踢出其他全部终端</span>
            </button>
          </div>
        </div>

        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead>
              <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
                {showAllUsers && <th className="px-4 py-3">用户</th>}
                <th className="px-4 py-3">终端与设备</th>
                <th className="px-4 py-3">来源 IP</th>
                <th className="px-4 py-3">最近活跃 / 过期时间</th>
                <th className="px-4 py-3 text-right">操作</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800/70">
              {loading && sessions.length === 0 ? (
                <tr>
                  <td colSpan={showAllUsers ? 5 : 4} className="px-4 py-10 text-center text-sm text-slate-500">
                    加载会话中...
                  </td>
                </tr>
              ) : sessions.length === 0 ? (
                <tr>
                  <td colSpan={showAllUsers ? 5 : 4} className="px-4 py-10 text-center text-sm text-slate-500">
                    暂无活跃会话
                  </td>
                </tr>
              ) : (
                sessions.map((s) => (
                  <tr key={s.id} className="hover:bg-slate-800/30">
                    {showAllUsers && (
                      <td className="px-4 py-3 font-mono text-xs text-slate-200">
                        @{s.username}
                      </td>
                    )}
                    <td className="px-4 py-3">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium text-slate-100">
                          {s.device_name || (s.device_id ? "RustDesk 客户端" : "Web 终端")}
                        </span>
                        {s.is_current && <ToneBadge tone="emerald">当前会话</ToneBadge>}
                        {s.device_os && <ToneBadge tone="slate">{s.device_os}</ToneBadge>}
                      </div>
                      {s.device_id && (
                        <div className="mt-0.5 font-mono text-xs text-slate-400">
                          ID: {formatRustDeskId(s.device_id)}
                        </div>
                      )}
                    </td>
                    <td className="px-4 py-3 font-mono text-xs text-slate-300">
                      {s.ip || "-"}
                    </td>
                    <td className="px-4 py-3 text-xs">
                      <div className="text-slate-200" title={formatTime(s.last_used_at)}>
                        活跃: {formatRelativeTime(s.last_used_at, "刚登录")}
                      </div>
                      <div className="mt-0.5 text-slate-500">
                        过期: {formatTime(s.expires_at)}
                      </div>
                    </td>
                    <td className="px-4 py-3 text-right">
                      <button
                        type="button"
                        onClick={() => handleRevokeSession(s)}
                        className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs font-medium text-rose-300 hover:bg-rose-500/20"
                      >
                        <LogOut className="h-3.5 w-3.5" />
                        <span>踢出</span>
                      </button>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
        </div>
      </section>

      <EnableTwoFaModal
        setupData={setupData}
        onClose={() => setSetupData(null)}
        onEnabled={async (codes) => {
          setSetupData(null);
          setRecoveryCodes(codes);
          await Promise.all([loadData(), onUserUpdated()]);
        }}
      />

      <RecoveryCodesModal
        codes={recoveryCodes}
        username={currentUser.name}
        onClose={() => setRecoveryCodes(null)}
      />

      <DisableTwoFaModal
        open={disableOpen}
        onClose={() => setDisableOpen(false)}
        onDisabled={async () => {
          await Promise.all([loadData(), onUserUpdated()]);
        }}
      />
    </div>
  );
}
