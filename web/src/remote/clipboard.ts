const MiB = 1024 * 1024;
const encoder = new TextEncoder();
export const MAX_CLIPBOARD_PNG = 4 * MiB;

type ClipboardPush = { type: "clipboard"; text: string } | { type: "clipboard_image"; png_b64: string };

export function clipboardFrame(payload: ClipboardPush): string | null {
  if (payload.type === "clipboard" && encoder.encode(payload.text).byteLength > MiB) return null;
  const json = JSON.stringify(payload);
  return encoder.encode(json).byteLength <= 6 * MiB ? json : null;
}
