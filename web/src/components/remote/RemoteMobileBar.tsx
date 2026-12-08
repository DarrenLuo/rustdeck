import { useEffect, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  CornerDownLeft,
  Delete,
  Keyboard,
  X,
} from "lucide-react";
import { useI18n } from "../../i18n";
import {
  buildTextSequenceCmd,
  ControlKey,
  type KeyCmdPayload,
  type TargetPlatform,
} from "../../remote/input";

interface RemoteMobileBarProps {
  targetPlatform?: TargetPlatform;
  onSendKeyCmd: (cmd: KeyCmdPayload) => void;
  onClose?: () => void;
}

type StickyMod = {
  id: "ctrl" | "alt" | "shift" | "win";
  label: string;
  controlKey: number;
};

const STICKY_MODS: StickyMod[] = [
  { id: "ctrl", label: "Ctrl", controlKey: ControlKey.Control },
  { id: "alt", label: "Alt", controlKey: ControlKey.Alt },
  { id: "shift", label: "Shift", controlKey: ControlKey.Shift },
  { id: "win", label: "Win", controlKey: ControlKey.Meta },
];

export function RemoteMobileBar({
  targetPlatform = "windows",
  onSendKeyCmd,
  onClose,
}: RemoteMobileBarProps) {
  const { t } = useI18n();
  const [latched, setLatched] = useState<Record<string, boolean>>({});
  const [keyboardOpen, setKeyboardOpen] = useState(false);
  const [textDraft, setTextDraft] = useState("");
  const [viewportBottomPx, setViewportBottomPx] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const latchedRef = useRef(latched);
  latchedRef.current = latched;
  const onSendRef = useRef(onSendKeyCmd);
  onSendRef.current = onSendKeyCmd;

  // Track visualViewport keyboard height on mobile iOS/Android so the bar rides cleanly above soft keyboard
  useEffect(() => {
    const vv = window.visualViewport;
    if (!vv) return;
    const syncOffset = () => {
      const obscured = Math.max(
        0,
        Math.round(window.innerHeight - vv.height - vv.offsetTop),
      );
      setViewportBottomPx(obscured);
    };
    syncOffset();
    vv.addEventListener("resize", syncOffset);
    vv.addEventListener("scroll", syncOffset);
    return () => {
      vv.removeEventListener("resize", syncOffset);
      vv.removeEventListener("scroll", syncOffset);
    };
  }, []);

  // Release any latched modifiers cleanly on unmount
  useEffect(() => {
    return () => {
      for (const mod of STICKY_MODS) {
        if (latchedRef.current[mod.id]) {
          onSendRef.current({
            type: "key",
            down: false,
            control_key: mod.controlKey,
            mode: 0,
          });
        }
      }
    };
  }, []);

  const toggleMod = (mod: StickyMod) => {
    const nextDown = !latched[mod.id];
    setLatched((prev) => ({ ...prev, [mod.id]: nextDown }));
    onSendKeyCmd({
      type: "key",
      down: nextDown,
      control_key: mod.controlKey,
      mode: 0,
    });
  };

  const releaseAllLatched = () => {
    const active = STICKY_MODS.filter((m) => latchedRef.current[m.id]);
    if (active.length === 0) return;
    setLatched({});
    for (const mod of active) {
      onSendKeyCmd({
        type: "key",
        down: false,
        control_key: mod.controlKey,
        mode: 0,
      });
    }
  };

  const tapControlKey = (controlKey: number) => {
    const activeModKeys = STICKY_MODS.filter((m) => latched[m.id]).map(
      (m) => m.controlKey,
    );
    onSendKeyCmd({
      type: "key",
      down: true,
      control_key: controlKey,
      modifiers: activeModKeys.length > 0 ? activeModKeys : undefined,
      mode: 0,
    });
    onSendKeyCmd({
      type: "key",
      down: false,
      control_key: controlKey,
      modifiers: activeModKeys.length > 0 ? activeModKeys : undefined,
      mode: 0,
    });
    releaseAllLatched();
  };

  const sendComboChar = (ch: string) => {
    const modKey =
      targetPlatform === "macos" ? ControlKey.Meta : ControlKey.Control;
    const code = ch.toLowerCase().charCodeAt(0);
    onSendKeyCmd({ type: "key", down: true, control_key: modKey, mode: 0 });
    onSendKeyCmd({
      type: "key",
      down: true,
      chr: code,
      modifiers: [modKey],
      mode: 0,
    });
    onSendKeyCmd({
      type: "key",
      down: false,
      chr: code,
      modifiers: [modKey],
      mode: 0,
    });
    onSendKeyCmd({ type: "key", down: false, control_key: modKey, mode: 0 });
  };

  const handleSendText = () => {
    if (!textDraft) return;
    const activeModKeys = STICKY_MODS.filter((m) => latched[m.id]).map(
      (m) => m.controlKey,
    );
    // If a modifier is latched and the user entered a single ASCII key, emit it as a real hotkey
    if (activeModKeys.length > 0 && textDraft.length === 1) {
      const code = textDraft.toLowerCase().charCodeAt(0);
      if (code >= 0x20 && code <= 0x7e) {
        onSendKeyCmd({
          type: "key",
          down: true,
          chr: code,
          modifiers: activeModKeys,
          mode: 0,
        });
        onSendKeyCmd({
          type: "key",
          down: false,
          chr: code,
          modifiers: activeModKeys,
          mode: 0,
        });
        setTextDraft("");
        releaseAllLatched();
        return;
      }
    }
    const cmd = buildTextSequenceCmd(textDraft);
    if (cmd) onSendKeyCmd(cmd);
    setTextDraft("");
    releaseAllLatched();
  };

  const primaryModPrefix = targetPlatform === "macos" ? "⌘" : "Ctrl+";

  return (
    <div
      className="pointer-events-none fixed right-2 left-2 z-30 flex flex-col items-center gap-2 transition-[bottom] duration-150"
      style={{
        bottom:
          viewportBottomPx > 0
            ? `${viewportBottomPx + 8}px`
            : "max(0.75rem, env(safe-area-inset-bottom))",
      }}
    >
      {/* Keep input mounted so clicking the keyboard toggle can focus synchronously on iOS Safari */}
      <div
        className={
          keyboardOpen
            ? "pointer-events-auto flex w-full max-w-md items-center gap-1.5 rounded-xl border border-blue-500/40 bg-slate-900/95 px-2.5 py-1.5 shadow-2xl backdrop-blur-xl"
            : "pointer-events-none fixed -top-[9999px] h-0 w-0 overflow-hidden opacity-0"
        }
        aria-hidden={!keyboardOpen}
      >
        <input
          ref={inputRef}
          type="text"
          tabIndex={keyboardOpen ? 0 : -1}
          value={textDraft}
          onChange={(e) => setTextDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing) {
              e.preventDefault();
              if (textDraft) {
                handleSendText();
              } else {
                tapControlKey(ControlKey.Return);
              }
            } else if (e.key === "Backspace" && !textDraft) {
              e.preventDefault();
              tapControlKey(ControlKey.Backspace);
            }
          }}
          placeholder={t("remote.mobile.inputPlaceholder")}
          className="min-w-0 flex-1 bg-transparent text-base text-slate-100 placeholder-slate-400 focus:outline-none sm:text-sm"
        />
        <button
          type="button"
          tabIndex={keyboardOpen ? 0 : -1}
          onClick={handleSendText}
          disabled={!textDraft}
          className="rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white disabled:opacity-40"
        >
          {t("remote.mobile.sendText")}
        </button>
        <button
          type="button"
          tabIndex={keyboardOpen ? 0 : -1}
          onClick={() => {
            setKeyboardOpen(false);
            inputRef.current?.blur();
          }}
          aria-label={t("common.close")}
          className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>

      <div className="pointer-events-auto flex max-w-full items-center gap-1 overflow-x-auto rounded-2xl border border-slate-700/80 bg-slate-900/92 px-2 py-1.5 text-xs whitespace-nowrap shadow-2xl backdrop-blur-xl">
        {/* Soft Keyboard Toggle (synchronous focus for iOS Safari) */}
        <button
          type="button"
          onClick={() => {
            if (keyboardOpen) {
              setKeyboardOpen(false);
              inputRef.current?.blur();
            } else {
              setKeyboardOpen(true);
              inputRef.current?.focus();
            }
          }}
          aria-pressed={keyboardOpen}
          aria-label={t("remote.mobile.softKeyboard")}
          title={t("remote.mobile.softKeyboard")}
          className={`inline-flex shrink-0 items-center gap-1 rounded-lg border px-2 py-1 font-medium transition ${
            keyboardOpen
              ? "border-blue-500/50 bg-blue-600/25 text-blue-200"
              : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
          }`}
        >
          <Keyboard className="h-3.5 w-3.5" />
        </button>

        <div className="mx-0.5 h-4 w-px shrink-0 bg-slate-700/80" />

        {/* One-tap Copy/Paste/All/Undo */}
        {(["c", "v", "a", "z"] as const).map((k) => (
          <button
            key={k}
            type="button"
            onClick={() => sendComboChar(k)}
            className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 font-mono text-[11px] text-cyan-200 hover:bg-slate-700"
          >
            {primaryModPrefix}
            {k.toUpperCase()}
          </button>
        ))}

        <div className="mx-0.5 h-4 w-px shrink-0 bg-slate-700/80" />

        {/* Sticky Modifiers */}
        {STICKY_MODS.map((mod) => (
          <button
            key={mod.id}
            type="button"
            onClick={() => toggleMod(mod)}
            aria-pressed={Boolean(latched[mod.id])}
            className={`shrink-0 rounded-lg border px-2 py-1 font-mono text-[11px] font-medium transition ${
              latched[mod.id]
                ? "border-blue-400 bg-blue-600 text-white shadow-sm"
                : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
            }`}
          >
            {mod.label}
          </button>
        ))}

        <div className="mx-0.5 h-4 w-px shrink-0 bg-slate-700/80" />

        {/* Instant Control Keys */}
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.Escape)}
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 font-mono text-[11px] text-slate-200 hover:bg-slate-700"
        >
          Esc
        </button>
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.Tab)}
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 font-mono text-[11px] text-slate-200 hover:bg-slate-700"
        >
          Tab
        </button>
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.Return)}
          title="Enter"
          aria-label="Enter"
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-200 hover:bg-slate-700"
        >
          <CornerDownLeft className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.Backspace)}
          title="Backspace"
          aria-label="Backspace"
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-200 hover:bg-slate-700"
        >
          <Delete className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.Delete)}
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 font-mono text-[11px] text-slate-200 hover:bg-slate-700"
        >
          Del
        </button>

        <div className="mx-0.5 h-4 w-px shrink-0 bg-slate-700/80" />

        {/* Arrow Keys */}
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.LeftArrow)}
          aria-label="Left"
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-200 hover:bg-slate-700"
        >
          <ArrowLeft className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.UpArrow)}
          aria-label="Up"
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-200 hover:bg-slate-700"
        >
          <ArrowUp className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.DownArrow)}
          aria-label="Down"
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-200 hover:bg-slate-700"
        >
          <ArrowDown className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => tapControlKey(ControlKey.RightArrow)}
          aria-label="Right"
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-200 hover:bg-slate-700"
        >
          <ArrowRight className="h-3.5 w-3.5" />
        </button>

        {onClose && (
          <button
            type="button"
            onClick={onClose}
            aria-label={t("common.close")}
            className="ml-0.5 shrink-0 rounded-lg p-1 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        )}
      </div>
    </div>
  );
}
