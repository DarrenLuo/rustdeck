import { useState, type FormEvent } from "react";
import { Pencil, Plus, Tag, Trash2, X } from "lucide-react";
import {
  addAbTag,
  deleteAbTags,
  renameAbTag,
  updateAbTag,
} from "../../api/addressbook";
import type { AbTag } from "../../api/types";
import { useI18n } from "../../i18n";
import { argbToHex, hexToArgb } from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";

interface AbTagBarProps {
  guid: string;
  tags: AbTag[];
  selectedTag: string;
  canWrite: boolean;
  onSelectTag: (tag: string) => void;
  onChanged: () => Promise<void>;
}

const PRESET_COLORS = [
  "#3b82f6",
  "#10b981",
  "#f59e0b",
  "#ef4444",
  "#8b5cf6",
  "#06b6d4",
  "#ec4899",
  "#64748b",
];

export function AbTagBar({
  guid,
  tags,
  selectedTag,
  canWrite,
  onSelectTag,
  onChanged,
}: AbTagBarProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [modalMode, setModalMode] = useState<"create" | "edit" | null>(null);
  const [editingTag, setEditingTag] = useState<AbTag | null>(null);
  const [name, setName] = useState("");
  const [color, setColor] = useState("#3b82f6");
  const [submitting, setSubmitting] = useState(false);

  const openCreate = () => {
    setEditingTag(null);
    setName("");
    setColor("#3b82f6");
    setModalMode("create");
  };

  const openEdit = (tag: AbTag) => {
    setEditingTag(tag);
    setName(tag.name);
    setColor(argbToHex(tag.color));
    setModalMode("edit");
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) {
      showToast(t("ab.tags.errNameRequired"), "warning");
      return;
    }
    const argb = hexToArgb(color);
    setSubmitting(true);
    try {
      if (modalMode === "create") {
        await addAbTag(guid, trimmed, argb);
        showToast(t("ab.tags.createSuccess", { name: trimmed }), "success");
      } else if (editingTag) {
        if (trimmed !== editingTag.name) {
          await renameAbTag(guid, editingTag.name, trimmed);
          if (selectedTag === editingTag.name) onSelectTag(trimmed);
        }
        await updateAbTag(guid, trimmed, argb);
        showToast(t("ab.tags.updateSuccess"), "success");
      }
      setModalMode(null);
      await onChanged();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("ab.tags.saveFailed"),
        "error",
      );
    } finally {
      setSubmitting(false);
    }
  };

  const handleDelete = async (tag: AbTag) => {
    const ok = await confirm({
      title: t("ab.tags.deleteTitle"),
      message: t("ab.tags.deleteMessage", { name: tag.name }),
      confirmText: t("common.delete"),
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteAbTags(guid, [tag.name]);
      if (selectedTag === tag.name) onSelectTag("");
      showToast(t("ab.tags.deleteSuccess"), "success");
      await onChanged();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("ab.tags.deleteFailed"),
        "error",
      );
    }
  };

  return (
    <>
      <div className="flex flex-wrap items-center gap-2 rounded-xl border border-slate-800/90 bg-slate-950/60 px-3.5 py-2.5">
        <span className="inline-flex items-center gap-1.5 text-xs font-medium text-slate-400">
          <Tag className="h-3.5 w-3.5" />
          <span>{t("ab.tags.filterLabel")}</span>
        </span>

        <button
          type="button"
          onClick={() => onSelectTag("")}
          className={`rounded-lg px-2.5 py-1 text-xs font-medium transition ${
            selectedTag === ""
              ? "bg-blue-600 text-white"
              : "border border-slate-800 bg-slate-900 text-slate-300 hover:bg-slate-800"
          }`}
        >
          {t("common.all")}
        </button>

        {tags.map((tag) => {
          const hex = argbToHex(tag.color);
          const active = selectedTag === tag.name;
          return (
            <div
              key={tag.name}
              className={`inline-flex items-center overflow-hidden rounded-lg border text-xs transition ${
                active
                  ? "border-blue-400/70 bg-blue-500/20 text-blue-200"
                  : "border-slate-800 bg-slate-900/90 text-slate-200 hover:border-slate-700"
              }`}
            >
              <button
                type="button"
                onClick={() => onSelectTag(active ? "" : tag.name)}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 font-medium"
              >
                <span
                  className="h-2.5 w-2.5 rounded-full"
                  style={{ backgroundColor: hex }}
                />
                <span>{tag.name}</span>
              </button>
              {canWrite && (
                <div className="flex items-center border-l border-slate-800/80 pr-1">
                  <button
                    type="button"
                    onClick={() => openEdit(tag)}
                    className="p-1 text-slate-400 hover:text-slate-100"
                    title={t("ab.tags.editTip")}
                  >
                    <Pencil className="h-3 w-3" />
                  </button>
                  <button
                    type="button"
                    onClick={() => handleDelete(tag)}
                    className="p-1 text-slate-400 hover:text-rose-400"
                    title={t("ab.tags.deleteTitle")}
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                </div>
              )}
            </div>
          );
        })}

        {selectedTag && (
          <button
            type="button"
            onClick={() => onSelectTag("")}
            className="inline-flex items-center gap-1 text-xs text-slate-400 hover:text-slate-200"
          >
            <X className="h-3 w-3" />
            <span>{t("ab.tags.clear")}</span>
          </button>
        )}

        {canWrite && (
          <button
            type="button"
            onClick={openCreate}
            className="ml-auto inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2.5 py-1 text-xs font-medium text-slate-200 transition hover:bg-slate-700"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>{t("ab.tags.createBtn")}</span>
          </button>
        )}
      </div>

      <Modal
        open={modalMode !== null}
        onClose={() => setModalMode(null)}
        title={
          modalMode === "create"
            ? t("ab.tags.modalCreateTitle")
            : t("ab.tags.modalEditTitle", { name: editingTag?.name ?? "" })
        }
        size="sm"
        footer={
          <>
            <button
              type="button"
              onClick={() => setModalMode(null)}
              className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
            >
              {t("common.cancel")}
            </button>
            <button
              type="submit"
              form="ab-tag-form"
              disabled={submitting}
              className="rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
            >
              {submitting ? t("common.saving") : t("common.save")}
            </button>
          </>
        }
      >
        <form id="ab-tag-form" onSubmit={handleSubmit} className="space-y-4">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("ab.tags.fieldName")}
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t("ab.tags.fieldNamePlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <div>
            <span className="mb-1.5 block text-xs font-medium text-slate-300">
              {t("ab.tags.fieldColor")}
            </span>
            <div className="flex flex-wrap items-center gap-2">
              <input
                type="color"
                value={color}
                onChange={(e) => setColor(e.target.value)}
                className="h-9 w-12 cursor-pointer rounded-lg border border-slate-700 bg-slate-950 p-1"
              />
              <input
                type="text"
                value={color}
                onChange={(e) => setColor(e.target.value)}
                className="w-28 rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-1.5 font-mono text-xs text-slate-100"
              />
              <div className="flex flex-wrap gap-1.5">
                {PRESET_COLORS.map((hex) => (
                  <button
                    key={hex}
                    type="button"
                    onClick={() => setColor(hex)}
                    className={`h-6 w-6 rounded-full border-2 transition ${
                      color.toLowerCase() === hex
                        ? "border-slate-100 ring-2 ring-blue-500/60 scale-110"
                        : "border-transparent"
                    }`}
                    style={{ backgroundColor: hex }}
                    aria-label={hex}
                  />
                ))}
              </div>
            </div>
          </div>
        </form>
      </Modal>
    </>
  );
}
