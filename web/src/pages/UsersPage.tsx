import { useMemo, useState } from "react";
import {
  Loader2,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  ShieldOff,
  Trash2,
  UserCheck,
  UserX,
  X,
} from "lucide-react";
import type { User } from "../api/types";
import { deleteUser, resetUserTwoFa, updateUser } from "../api/users";
import { useConfirm } from "../components/ConfirmDialog";
import {
  SortHeader,
  toggleSort,
  type SortState,
} from "../components/SortHeader";
import { ToneBadge, TwoFaBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { UserFormModal } from "../components/users/UserFormModal";
import { useI18n } from "../i18n";
import { formatTime } from "../utils/format";

interface UsersPageProps {
  currentUser: User;
  users: User[];
  onRefresh: () => Promise<void>;
}

type UserFilter = "all" | "admins" | "disabled";
type UserSortKey = "username" | "role" | "created_at";

export function UsersPage({ currentUser, users, onRefresh }: UsersPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<User | null>(null);
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<UserFilter>("all");
  const [sort, setSort] = useState<SortState<UserSortKey>>({
    key: "username",
    dir: "asc",
  });
  const [busyIds, setBusyIds] = useState<Set<number>>(() => new Set());

  const adminCount = useMemo(
    () => users.filter((u) => u.is_admin).length,
    [users],
  );
  const disabledCount = useMemo(
    () => users.filter((u) => u.status !== 1).length,
    [users],
  );

  const visibleUsers = useMemo(() => {
    const kw = search.trim().toLowerCase();
    const list = users.filter((u) => {
      if (filter === "admins" && !u.is_admin) return false;
      if (filter === "disabled" && u.status === 1) return false;
      if (!kw) return true;
      return `${u.name} ${u.display_name || ""} ${u.email || ""} ${u.note || ""}`
        .toLowerCase()
        .includes(kw);
    });
    const dirMul = sort.dir === "asc" ? 1 : -1;
    return [...list].sort((a, b) => {
      let cmp = 0;
      if (sort.key === "role") {
        cmp = Number(b.is_admin) - Number(a.is_admin);
        if (cmp === 0) cmp = b.status - a.status;
      } else if (sort.key === "created_at") {
        cmp = (a.created_at || 0) - (b.created_at || 0);
      } else {
        cmp = a.name.localeCompare(b.name, undefined, { sensitivity: "base" });
      }
      if (cmp !== 0) return cmp * dirMul;
      return a.id - b.id;
    });
  }, [users, search, filter, sort]);

  if (!currentUser.is_admin) {
    return (
      <div className="rounded-2xl border border-slate-800 bg-slate-900/75 p-12 text-center text-sm text-slate-400">
        {t("users.adminOnly")}
      </div>
    );
  }

  const withBusy = async (id: number, fn: () => Promise<void>) => {
    setBusyIds((prev) => new Set(prev).add(id));
    try {
      await fn();
    } finally {
      setBusyIds((prev) => {
        const next = new Set(prev);
        next.delete(id);
        return next;
      });
    }
  };

  const handleToggleStatus = async (u: User) => {
    const nextStatus = u.status === 1 ? 0 : 1;
    const ok = await confirm({
      title:
        nextStatus === 0 ? t("users.disableTitle") : t("users.enableTitle"),
      message:
        nextStatus === 0
          ? t("users.disableConfirm", { name: u.name })
          : t("users.enableConfirm", { name: u.name }),
      confirmText:
        nextStatus === 0 ? t("users.disableBtn") : t("users.enableBtn"),
      danger: nextStatus === 0,
    });
    if (!ok) return;
    await withBusy(u.id, async () => {
      try {
        await updateUser(u.id, { status: nextStatus });
        showToast(
          nextStatus === 1 ? t("users.enabledToast") : t("users.disabledToast"),
          "success",
        );
        await onRefresh();
      } catch (err) {
        showToast(
          err instanceof Error ? err.message : t("users.actionFailed"),
          "error",
        );
      }
    });
  };

  const handleResetTwoFa = async (u: User) => {
    const ok = await confirm({
      title: t("users.resetTwoFaTitle"),
      message: t("users.resetTwoFaConfirm", { name: u.name }),
      confirmText: t("users.resetTwoFaBtn"),
      danger: true,
    });
    if (!ok) return;
    await withBusy(u.id, async () => {
      try {
        await resetUserTwoFa(u.id);
        showToast(t("users.resetTwoFaToast", { name: u.name }), "success");
        await onRefresh();
      } catch (err) {
        showToast(
          err instanceof Error ? err.message : t("users.resetFailed"),
          "error",
        );
      }
    });
  };

  const handleDelete = async (u: User) => {
    if (u.id === currentUser.id) return;
    const ok = await confirm({
      title: t("users.deleteTitle"),
      message: t("users.deleteConfirm", { name: u.name }),
      confirmText: t("users.deleteConfirmBtn"),
      danger: true,
    });
    if (!ok) return;
    await withBusy(u.id, async () => {
      try {
        await deleteUser(u.id);
        showToast(t("users.deletedToast"), "success");
        await onRefresh();
      } catch (err) {
        showToast(
          err instanceof Error ? err.message : t("users.deleteFailed"),
          "error",
        );
      }
    });
  };

  return (
    <div className="space-y-4">
      <div className="space-y-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">
              {t("users.listTitle", { count: users.length })}
            </h2>
            <p className="mt-0.5 text-xs text-slate-400">
              {t("users.listDesc")}
            </p>
          </div>
          <button
            type="button"
            onClick={() => {
              setEditing(null);
              setModalOpen(true);
            }}
            className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-sm font-medium text-white hover:bg-blue-500"
          >
            <Plus className="h-4 w-4" />
            <span>{t("users.createBtn")}</span>
          </button>
        </div>

        <div className="flex flex-wrap items-center gap-2.5 pt-1">
          <div className="relative min-w-[200px] flex-1 sm:max-w-sm">
            <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t("users.searchPlaceholder")}
              aria-label={t("users.searchPlaceholder")}
              className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-1.5 pr-8 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
            {search && (
              <button
                type="button"
                onClick={() => setSearch("")}
                aria-label={t("common.clearSearch")}
                className="absolute top-1/2 right-2 -translate-y-1/2 rounded p-0.5 text-slate-400 hover:text-slate-200"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>

          <div className="inline-flex rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
            {(
              [
                ["all", t("users.filter.all", { count: users.length })],
                ["admins", t("users.filter.admins", { count: adminCount })],
                [
                  "disabled",
                  t("users.filter.disabled", { count: disabledCount }),
                ],
              ] as const
            ).map(([k, label]) => (
              <button
                key={k}
                type="button"
                aria-pressed={filter === k}
                onClick={() => setFilter(k)}
                className={`rounded-lg px-2.5 py-1 font-medium transition ${
                  filter === k
                    ? "bg-blue-600 text-white"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
      </div>

      <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead>
              <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
                <SortHeader
                  label={t("users.tableUser")}
                  sortKey="username"
                  current={sort}
                  onSort={(key) => setSort((prev) => toggleSort(prev, key))}
                />
                <SortHeader
                  label={t("users.tableRoleSecurity")}
                  sortKey="role"
                  current={sort}
                  onSort={(key) => setSort((prev) => toggleSort(prev, key))}
                />
                <th className="px-4 py-3">{t("users.tableEmailNote")}</th>
                <SortHeader
                  label={t("users.tableCreatedAt")}
                  sortKey="created_at"
                  current={sort}
                  onSort={(key) => setSort((prev) => toggleSort(prev, key))}
                />
                <th className="px-4 py-3 text-right">
                  {t("users.tableActions")}
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800/70">
              {visibleUsers.length === 0 ? (
                <tr>
                  <td
                    colSpan={5}
                    className="px-4 py-10 text-center text-sm text-slate-500"
                  >
                    <div className="flex flex-col items-center gap-2.5">
                      <span>{t("users.emptyFiltered")}</span>
                      <button
                        type="button"
                        onClick={() => {
                          setSearch("");
                          setFilter("all");
                        }}
                        className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                        <span>{t("devices.filter.reset")}</span>
                      </button>
                    </div>
                  </td>
                </tr>
              ) : (
                visibleUsers.map((u) => {
                  const isSelf = u.id === currentUser.id;
                  const busy = busyIds.has(u.id);
                  return (
                    <tr key={u.id} className="hover:bg-slate-800/30">
                      <td className="px-4 py-3.5">
                        <div className="flex items-center gap-2">
                          <span className="font-medium text-slate-100">
                            {u.display_name || u.name}
                          </span>
                          {isSelf && (
                            <ToneBadge tone="cyan">
                              {t("users.currentAccountBadge")}
                            </ToneBadge>
                          )}
                        </div>
                        <div className="mt-0.5 font-mono text-xs text-slate-400">
                          @{u.name}
                        </div>
                      </td>
                      <td className="px-4 py-3.5">
                        <div className="flex flex-wrap gap-1.5">
                          <ToneBadge tone={u.is_admin ? "blue" : "slate"}>
                            {u.is_admin
                              ? t("common.admin")
                              : t("users.roleStandard")}
                          </ToneBadge>
                          <ToneBadge tone={u.status === 1 ? "emerald" : "rose"}>
                            {u.status === 1
                              ? t("users.statusActive")
                              : t("users.statusDisabled")}
                          </ToneBadge>
                          <TwoFaBadge enabled={u.totp_enabled} />
                        </div>
                      </td>
                      <td className="px-4 py-3.5 text-xs text-slate-400">
                        <div>{u.email || "-"}</div>
                        {u.note && (
                          <div className="mt-0.5 text-slate-500">{u.note}</div>
                        )}
                      </td>
                      <td className="px-4 py-3.5 font-mono text-xs tabular-nums text-slate-400">
                        {formatTime(u.created_at)}
                      </td>
                      <td className="px-4 py-3.5">
                        <div className="flex flex-wrap items-center justify-end gap-1.5">
                          {u.totp_enabled && (
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => void handleResetTwoFa(u)}
                              className="inline-flex items-center gap-1 rounded-lg border border-amber-500/35 bg-amber-500/12 px-2.5 py-1.5 text-xs font-medium text-amber-300 hover:bg-amber-500/20 disabled:opacity-50"
                              title={t("users.resetTwoFaTooltip")}
                            >
                              {busy ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                              ) : (
                                <ShieldOff className="h-3.5 w-3.5" />
                              )}
                              <span>{t("users.resetTwoFaBtn")}</span>
                            </button>
                          )}
                          {!isSelf && (
                            <button
                              type="button"
                              disabled={busy}
                              onClick={() => void handleToggleStatus(u)}
                              className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-slate-700 bg-slate-800 text-slate-300 hover:bg-slate-700 disabled:opacity-50"
                              title={
                                u.status === 1
                                  ? t("users.disableTooltip")
                                  : t("users.enableTooltip")
                              }
                              aria-label={`${
                                u.status === 1
                                  ? t("users.disableTooltip")
                                  : t("users.enableTooltip")
                              }: ${u.name}`}
                            >
                              {busy ? (
                                <Loader2 className="h-3.5 w-3.5 animate-spin" />
                              ) : u.status === 1 ? (
                                <UserX className="h-3.5 w-3.5 text-amber-300" />
                              ) : (
                                <UserCheck className="h-3.5 w-3.5 text-emerald-300" />
                              )}
                            </button>
                          )}
                          <button
                            type="button"
                            disabled={busy}
                            onClick={() => {
                              setEditing(u);
                              setModalOpen(true);
                            }}
                            className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-slate-700 bg-slate-800 text-slate-300 hover:bg-slate-700 disabled:opacity-50"
                            title={t("users.editTooltip")}
                            aria-label={`${t("users.editTooltip")}: ${u.name}`}
                          >
                            <Pencil className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            disabled={isSelf || busy}
                            onClick={() => void handleDelete(u)}
                            className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-rose-500/30 bg-rose-500/10 text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-35"
                            title={
                              isSelf
                                ? t("users.cannotDeleteSelfTooltip")
                                : t("users.deleteTooltip")
                            }
                            aria-label={`${t("users.deleteTooltip")}: ${u.name}`}
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        </div>
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </div>

      <UserFormModal
        open={modalOpen}
        editing={editing}
        currentUserId={currentUser.id}
        onClose={() => setModalOpen(false)}
        onSuccess={onRefresh}
      />
    </div>
  );
}
