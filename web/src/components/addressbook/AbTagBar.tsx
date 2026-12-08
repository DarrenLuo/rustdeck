import { useState, type FormEvent } from "react";
import { Loader2, Pencil, Plus, Settings2, Tag, Trash2, X } from "lucide-react";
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

const HEX_RE = /^#[0-9a-fA-F]{6}$/;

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
  const [formError, setFormError] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [managing, setManaging] = useState(false);
  const [deletingName, setDeletingName] = useState<string | null>(null);

  const openCreate = () => {
    setEditingTag(null);
    setName("");
    setColor("#3b82f6");
    setFormError("");
    setModalMode("create");
  };

  const openEdit = (tag: AbTag) => {
    setEditingTag(tag);
    setName(tag.name);
    setColor(argbToHex(tag.color));
    setFormError("");
    setModalMode("edit");
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) {
      setFormError(t("ab.tags.errNameRequired"));
      return;
    }
    const normalizedColor = color.trim();
    if (!HEX_RE.test(normalizedColor)) {
      setFormError(t("ab.tags.errInvalidHex"));
      return;
    }
    setFormError("");
    const argb = hexToArgb(normalizedColor);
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
      setFormError(
        err instanceof Error ? err.message : t("ab.tags.saveFailed"),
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
    setDeletingName(tag.name);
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
    } finally {
      setDeletingName(null);
    }
  };

  const pickerValue = HEX_RE.test(color.trim()) ? color.trim() : "#3b82f6";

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
          aria-pressed={selectedTag === ""}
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
              className={`group inline-flex items-center overflow-hidden rounded-lg border text-xs transition ${
                active
                  ? "border-blue-400/70 bg-blue-500/20 text-blue-200"
                  : "border-slate-800 bg-slate-900/90 text-slate-200 hover:border-slate-700"
              }`}
            >
              <button
                type="button"
                aria-pressed={active}
                onClick={() => onSelectTag(active ? "" : tag.name)}
                className="inline-flex items-center gap-1.5 px-2.5 py-1 font-medium"
              >
                <span
                  className="h-2.5 w-2.5 rounded-full"
                  style={{ backgroundColor: hex }}
                />
                <span>{tag.name}</span>
              </button>
              {canWrite && managing && (
                <div className="flex items-center border-l border-slate-800/80 pr-0.5">
                  <button
                    type="button"
                    onClick={() => openEdit(tag)}
                    className="p-1.5 text-slate-400 transition hover:text-slate-100"
                    title={t("ab.tags.editTip")}
                    aria-label={`${t("ab.tags.editTip")}: ${tag.name}`}
                  >
                    <Pencil className="h-3 w-3" />
                  </button>
                  <button
                    type="button"
                    disabled={deletingName === tag.name}
                    onClick={() => void handleDelete(tag)}
                    className="p-1.5 text-slate-400 transition hover:text-rose-400 disabled:opacity-40"
                    title={t("ab.tags.deleteTitle")}
                    aria-label={`${t("ab.tags.deleteTitle")}: ${tag.name}`}
                  >
                    {deletingName === tag.name ? (
                      <Loader2 className="h-3 w-3 animate-spin" />
                    ) : (
                      <Trash2 className="h-3 w-3" />
                    )}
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
          <div className="ml-auto flex items-center gap-1.5">
            {tags.length > 0 && (
              <button
                type="button"
                onClick={() => setManaging((v) => !v)}
                aria-pressed={managing}
                className={`inline-flex items-center gap-1 rounded-lg border px-2.5 py-1 text-xs font-medium transition ${
                  managing
                    ? "border-blue-500/40 bg-blue-500/15 text-blue-300"
                    : "border-slate-700/80 bg-slate-900 text-slate-300 hover:bg-slate-800"
                }`}
              >
                <Settings2 className="h-3.5 w-3.5" />
                <span>
                  {managing ? t("ab.tags.doneBtn") : t("ab.tags.manageBtn")}
                </span>
              </button>
            )}
            <button
              type="button"
              onClick={openCreate}
              className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2.5 py-1 text-xs font-medium text-slate-200 transition hover:bg-slate-700"
            >
              <Plus className="h-3.5 w-3.5" />
              <span>{t("ab.tags.createBtn")}</span>
            </button>
          </div>
        )}
      </div>

      <Modal
        open={modalMode !== null}
        onClose={() => {
          if (!submitting) setModalMode(null);
        }}
        closeOnBackdrop={false}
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
              disabled={submitting}
              onClick={() => setModalMode(null)}
              className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
            >
              {t("common.cancel")}
            </button>
            <button
              type="submit"
              form="ab-tag-form"
              disabled={submitting}
              className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
            >
              {submitting && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
              <span>{submitting ? t("common.saving") : t("common.save")}</span>
            </button>
          </>
        }
      >
        <form id="ab-tag-form" onSubmit={handleSubmit} className="space-y-4">
          {formError && (
            <div
              role="alert"
              className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
            >
              {formError}
            </div>
          )}
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("ab.tags.fieldName")}
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => {
                setName(e.target.value);
                if (formError) setFormError("");
              }}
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
                value={pickerValue}
                onChange={(e) => {
                  setColor(e.target.value);
                  if (formError) setFormError("");
                }}
                aria-label={t("ab.tags.fieldColor")}
                className="h-9 w-12 cursor-pointer rounded-lg border border-slate-700 bg-slate-950 p-1"
              />
              <input
                type="text"
                value={color}
                onChange={(e) => {
                  setColor(e.target.value);
                  if (formError) setFormError("");
                }}
                placeholder="#3b82f6"
                aria-label="Hex color"
                className={`w-28 rounded-lg border bg-slate-950 px-2.5 py-1.5 font-mono text-xs text-slate-100 outline-none ${
                  color.trim() && !HEX_RE.test(color.trim())
                    ? "border-rose-500/70 focus:border-rose-400"
                    : "border-slate-700 focus:border-blue-500"
                }`}
              />
              <div className="flex flex-wrap gap-1.5">
                {PRESET_COLORS.map((hex) => (
                  <button
                    key={hex}
                    type="button"
                    onClick={() => {
                      setColor(hex);
                      if (formError) setFormError("");
                    }}
                    className={`h-6 w-6 rounded-full border-2 transition ${
                      color.toLowerCase() === hex
                        ? "scale-110 border-slate-100 ring-2 ring-blue-500/60"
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
