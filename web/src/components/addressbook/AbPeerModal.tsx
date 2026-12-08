import { useEffect, useState, type FormEvent } from "react";
import { Loader2, Save } from "lucide-react";
import { addAbPeer, updateAbPeer } from "../../api/addressbook";
import type { AbPeer, AbTag } from "../../api/types";
import { useI18n } from "../../i18n";
import { argbToHex, cleanDeviceId, formatRustDeskId } from "../../utils/format";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";

interface AbPeerModalProps {
  open: boolean;
  guid: string;
  editingPeer: AbPeer | null;
  tags: AbTag[];
  onClose: () => void;
  onSuccess: () => Promise<void>;
}

export function AbPeerModal({
  open,
  guid,
  editingPeer,
  tags,
  onClose,
  onSuccess,
}: AbPeerModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const [peerId, setPeerId] = useState("");
  const [alias, setAlias] = useState("");
  const [hostname, setHostname] = useState("");
  const [username, setUsername] = useState("");
  const [platform, setPlatform] = useState("Windows");
  const [note, setNote] = useState("");
  const [selectedTags, setSelectedTags] = useState<string[]>([]);
  const [forceRelay, setForceRelay] = useState(false);
  const [formError, setFormError] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    setFormError("");
    if (editingPeer) {
      setPeerId(editingPeer.id);
      setAlias(editingPeer.alias || "");
      setHostname(editingPeer.hostname || "");
      setUsername(editingPeer.username || "");
      setPlatform(editingPeer.platform || "Windows");
      setNote(editingPeer.note || "");
      setSelectedTags(editingPeer.tags ?? []);
      setForceRelay(editingPeer.forceAlwaysRelay === "true");
    } else {
      setPeerId("");
      setAlias("");
      setHostname("");
      setUsername("");
      setPlatform("Windows");
      setNote("");
      setSelectedTags([]);
      setForceRelay(false);
    }
  }, [open, editingPeer]);

  const toggleTag = (tagName: string) => {
    setSelectedTags((prev) =>
      prev.includes(tagName)
        ? prev.filter((item) => item !== tagName)
        : [...prev, tagName],
    );
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const cleaned = cleanDeviceId(peerId);
    if (!cleaned) {
      setFormError(t("ab.peerModal.errIdRequired"));
      return;
    }
    setFormError("");
    setSubmitting(true);
    try {
      const payload = {
        id: cleaned,
        alias: alias.trim(),
        hostname: hostname.trim(),
        username: username.trim(),
        platform,
        note: note.trim(),
        tags: selectedTags,
        forceAlwaysRelay: forceRelay,
      };
      if (editingPeer) {
        await updateAbPeer(guid, payload);
        showToast(t("ab.peerModal.updateSuccess"), "success");
      } else {
        await addAbPeer(guid, payload);
        showToast(t("ab.peerModal.addSuccess"), "success");
      }
      onClose();
      await onSuccess();
    } catch (err) {
      setFormError(
        err instanceof Error ? err.message : t("ab.peerModal.saveFailed"),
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
        editingPeer
          ? t("ab.peerModal.editTitle", { id: formatRustDeskId(editingPeer.id) })
          : t("ab.peerModal.addTitle")
      }
      size="md"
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
            form="ab-peer-form"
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
      <form id="ab-peer-form" onSubmit={handleSubmit} className="space-y-4">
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
              {t("ab.field.deviceId")} <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={peerId}
              disabled={Boolean(editingPeer)}
              onChange={(e) => {
                setPeerId(e.target.value);
                if (formError) setFormError("");
              }}
              placeholder={t("ab.field.deviceIdPlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500 disabled:opacity-60"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("ab.field.alias")}
            </span>
            <input
              type="text"
              value={alias}
              onChange={(e) => setAlias(e.target.value)}
              placeholder={t("ab.field.aliasPlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-3">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("ab.field.hostname")}
            </span>
            <input
              type="text"
              value={hostname}
              onChange={(e) => setHostname(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("ab.field.username")}
            </span>
            <input
              type="text"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("ab.field.platform")}
            </span>
            <select
              value={platform}
              onChange={(e) => setPlatform(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            >
              <option value="Windows">Windows</option>
              <option value="Mac OS">Mac OS</option>
              <option value="Linux">Linux</option>
              <option value="Android">Android</option>
              <option value="">{t("ab.field.platformOther")}</option>
            </select>
          </label>
        </div>

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("ab.field.note")}
          </span>
          <input
            type="text"
            value={note}
            onChange={(e) => setNote(e.target.value)}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </label>

        {tags.length > 0 && (
          <div>
            <span className="mb-1.5 block text-xs font-medium text-slate-300">
              {t("ab.field.tags")}
            </span>
            <div className="flex flex-wrap gap-1.5">
              {tags.map((tag) => {
                const active = selectedTags.includes(tag.name);
                return (
                  <button
                    key={tag.name}
                    type="button"
                    aria-pressed={active}
                    onClick={() => toggleTag(tag.name)}
                    className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-xs font-medium transition ${
                      active
                        ? "border-blue-400 bg-blue-500/20 text-blue-200"
                        : "border-slate-700 bg-slate-900 text-slate-300 hover:bg-slate-800"
                    }`}
                  >
                    <span
                      className="h-2.5 w-2.5 rounded-full"
                      style={{ backgroundColor: argbToHex(tag.color) }}
                    />
                    <span>{tag.name}</span>
                  </button>
                );
              })}
            </div>
          </div>
        )}

        <label className="flex items-center gap-2 text-xs text-slate-300">
          <input
            type="checkbox"
            checked={forceRelay}
            onChange={(e) => setForceRelay(e.target.checked)}
            className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
          />
          <span>{t("ab.field.forceRelay")}</span>
        </label>
      </form>
    </Modal>
  );
}
