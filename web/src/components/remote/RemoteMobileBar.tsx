import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, CornerDownLeft, Delete, X } from "lucide-react";
import { useI18n } from "../../i18n";
import {
  buildTextSequenceCmd, ControlKey, type KeyCmdPayload, type TargetPlatform,
} from "../../remote/input";

interface RemoteMobileBarProps {
  targetPlatform: TargetPlatform;
  onSendKeyCmd: (cmd: KeyCmdPayload) => void;
  onClose: () => void;
  autoFocus: boolean;
}

const SENTINEL = "\u200b";
const keyStyle = "inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-xl border border-white/10 bg-[#1a1e27] px-2.5 text-[12px] font-medium text-zinc-100 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] active:bg-[#252b38] disabled:opacity-40 aria-pressed:border-orange-500/70 aria-pressed:bg-orange-600 aria-pressed:text-white";

export function RemoteMobileBar({
  targetPlatform, onSendKeyCmd, onClose, autoFocus,
}: RemoteMobileBarProps) {
  const { t } = useI18n();
  const [latched, setLatched] = useState<number[]>([]);
  const [batch, setBatch] = useState(false);
  const [draft, setDraft] = useState("");
  const [viewportBottomPx, setViewportBottomPx] = useState(0);
  const liveRef = useRef<HTMLInputElement>(null);
  const batchRef = useRef<HTMLTextAreaElement>(null);
  const composing = useRef(false);

  function anchorCaret({ currentTarget }: React.SyntheticEvent<HTMLInputElement>) {
    if (!composing.current) currentTarget.setSelectionRange(1, 1);
  }
  const mac = targetPlatform === "macos";

  useLayoutEffect(() => {
    if (autoFocus) (batch ? batchRef : liveRef).current!.focus({ preventScroll: true });
  }, [autoFocus, batch]);

  useEffect(() => {
    const vv = window.visualViewport;
    if (!vv) return;
    const sync = () => setViewportBottomPx(Math.max(0, window.innerHeight - vv.height - vv.offsetTop));
    sync();
    vv.addEventListener("resize", sync);
    vv.addEventListener("scroll", sync);
    return () => {
      vv.removeEventListener("resize", sync);
      vv.removeEventListener("scroll", sync);
    };
  }, []);

  // Latches are local until the next key. Closing the bar can never leave a
  // modifier held on the remote peer.
  function tap(key: Pick<KeyCmdPayload, "control_key" | "chr">, mods = latched) {
    const emit = (cmd: Omit<KeyCmdPayload, "type">) => onSendKeyCmd({ type: "key", mode: 0, ...cmd });
    for (const control_key of mods) emit({ control_key, down: true });
    const modifiers = mods.length ? mods : undefined;
    emit({ ...key, down: true, modifiers });
    emit({ ...key, down: false, modifiers });
    for (const control_key of mods.toReversed()) emit({ control_key, down: false });
    if (latched.length) setLatched([]);
  }

  function sendText(text: string) {
    if (latched.length && /^[ -~]/.test(text)) {
      tap({ chr: text[0].toLowerCase().charCodeAt(0) });
      text = text.slice(1);
    }
    const cmd = buildTextSequenceCmd(text);
    if (cmd) onSendKeyCmd(cmd);
  }

  function sendDraft() {
    sendText(draft);
    setDraft("");
  }

  // React's synthetic beforeinput omits inputType on some mobile keyboards.
  // A cancelled native event won't produce input. Non-cancellable deletions
  // are handled by the sentinel-backed input event below.
  const beforeInput = useEffectEvent((event: InputEvent) => {
    if (event.isComposing || composing.current) return;
    if (event.inputType === "deleteContentBackward" && event.cancelable) {
      event.preventDefault();
      tap({ control_key: ControlKey.Backspace });
    } else if (event.inputType === "insertLineBreak" || event.inputType === "insertParagraph") {
      event.preventDefault();
      tap({ control_key: ControlKey.Return });
    }
  });

  useLayoutEffect(() => {
    if (batch) return;
    const el = liveRef.current!;
    const handle = (event: InputEvent) => beforeInput(event);
    el.addEventListener("beforeinput", handle);
    return () => el.removeEventListener("beforeinput", handle);
  }, [batch]);

  const modifiers = [
    [ControlKey.Control, "Ctrl"], [ControlKey.Alt, mac ? "Opt" : "Alt"],
    [ControlKey.Shift, "Shift"], [ControlKey.Meta, mac ? "Cmd" : "Win"],
  ] as const;
  const controls = [
    [ControlKey.Escape, "Esc"], [ControlKey.Tab, "Tab"],
    [ControlKey.Return, "Enter", CornerDownLeft], [ControlKey.Backspace, "Backspace", Delete],
    [ControlKey.Delete, "Del"], [ControlKey.LeftArrow, t("remote.mobile.arrowLeft"), ArrowLeft],
    [ControlKey.UpArrow, t("remote.mobile.arrowUp"), ArrowUp],
    [ControlKey.DownArrow, t("remote.mobile.arrowDown"), ArrowDown],
    [ControlKey.RightArrow, t("remote.mobile.arrowRight"), ArrowRight],
  ] as const;

  return (
    <section data-remote-controls aria-label={t("remote.hud.mobileBar")}
      className="fixed inset-x-[max(8px,env(safe-area-inset-left),env(safe-area-inset-right))] z-50 mx-auto flex max-w-2xl flex-col gap-1.5 rounded-2xl border border-white/12 bg-[#11141b]/95 p-2 text-zinc-100 shadow-[0_14px_38px_rgba(0,0,0,0.72)] backdrop-blur-xl [color-scheme:dark]"
      style={{ bottom: viewportBottomPx ? viewportBottomPx + 6 : "max(8px, env(safe-area-inset-bottom))" }}
      onPointerDown={(e) => { if ((e.target as HTMLElement).closest("button")) e.preventDefault(); }}
    >
      <div className="flex items-center gap-1.5">
        <button type="button" className={keyStyle} onClick={() => setBatch(!batch)}
          aria-pressed={batch} aria-label={t(batch ? "remote.mobile.live" : "remote.mobile.batch")}>
          {t(batch ? "remote.mobile.live" : "remote.mobile.batch")}
        </button>
        {batch ? (
          <>
            <textarea
              ref={batchRef}
              rows={2}
              value={draft}
              onChange={(e) => setDraft(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.nativeEvent.isComposing && !e.shiftKey) {
                  e.preventDefault();
                  if (draft) sendDraft();
                  else tap({ control_key: ControlKey.Return });
                }
              }}
              placeholder={t("remote.mobile.inputPlaceholder")}
              className="min-w-0 flex-1 resize-none rounded-xl border border-white/10 bg-[#090b0f] px-3 py-2 text-base text-zinc-100 placeholder-zinc-500 focus:border-orange-500/70 focus:outline-none sm:pointer-fine:text-sm"
            />
            <button type="button" className={`${keyStyle} border-orange-500/50 bg-orange-600 text-white active:bg-orange-500`} disabled={!draft} onClick={sendDraft}>{t("remote.mobile.sendText")}</button>
          </>
        ) : (
          <div className="relative min-w-0 flex-1">
            <input
              ref={liveRef}
              defaultValue={SENTINEL}
              onFocus={anchorCaret}
              onClick={anchorCaret}
              onSelect={anchorCaret}
              aria-label={t("remote.mobile.liveHint")}
              autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false}
              className="peer min-h-11 w-full rounded-xl border border-white/10 bg-[#090b0f] px-3 text-base text-zinc-100 focus:border-orange-500/70 focus:outline-none sm:pointer-fine:text-sm"
              onKeyDown={(e) => {
                if (composing.current || e.nativeEvent.isComposing) return;
                if (e.key === "Backspace" || e.key === "Enter") {
                  e.preventDefault();
                  tap({ control_key: e.key === "Backspace" ? ControlKey.Backspace : ControlKey.Return });
                }
              }}
              onCompositionStart={() => { composing.current = true; }}
              onCompositionEnd={(e) => {
                composing.current = false;
                sendText(e.data);
                e.currentTarget.value = SENTINEL;
                e.currentTarget.setSelectionRange(1, 1);
              }}
              onInput={(e) => {
                const event = e.nativeEvent as InputEvent;
                if (composing.current || event.isComposing) return;
                const el = e.currentTarget;
                if (event.inputType === "deleteContentBackward") tap({ control_key: ControlKey.Backspace });
                else if (event.inputType !== "insertFromComposition" && event.inputType !== "insertCompositionText") {
                  sendText(el.value.replace(SENTINEL, ""));
                }
                el.value = SENTINEL;
                el.setSelectionRange(1, 1);
              }}
            />
            <span className="pointer-events-none absolute inset-x-3 top-1/2 -translate-y-1/2 truncate text-[12px] text-zinc-400 peer-focus:opacity-60">{t("remote.mobile.liveHint")}</span>
          </div>
        )}
        <button type="button" className={keyStyle} aria-label={t("common.close")} onClick={onClose}><X className="size-4" aria-hidden="true" /></button>
      </div>
      <div className="flex items-center gap-1 overflow-x-auto overscroll-contain">
        {modifiers.map(([key, label]) => (
          <button type="button" key={key} className={`${keyStyle} font-mono`} aria-pressed={latched.includes(key)}
            onClick={() => setLatched((held) => held.includes(key) ? held.filter((k) => k !== key) : [...held, key])}>
            {label}
          </button>
        ))}
        <span aria-hidden="true" className="mx-0.5 h-6 w-px shrink-0 bg-white/10" />
        {controls.map(([key, label, Icon]) => (
          <button type="button" key={key} className={`${keyStyle} font-mono`} aria-label={label} onClick={() => tap({ control_key: key })}>
            {Icon ? <Icon className="size-4" aria-hidden="true" /> : label}
          </button>
        ))}
        <span aria-hidden="true" className="mx-0.5 h-6 w-px shrink-0 bg-white/10" />
        {["c", "v", "a", "z"].map((key) => (
          <button type="button" key={key} className={`${keyStyle} font-mono text-teal-200`} onClick={() => tap({ chr: key.charCodeAt(0) }, [mac ? ControlKey.Meta : ControlKey.Control])}>
            {mac ? "⌘" : "Ctrl+"}{key.toUpperCase()}
          </button>
        ))}
      </div>
    </section>
  );
}
