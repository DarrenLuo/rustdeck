export interface ParsedCursorData {
  id: string;
  hotx: number;
  hoty: number;
  width: number;
  height: number;
  cssCursor: string;
  dataUrl: string;
}

const MAX_CSS_CURSOR_DIM = 128;

/**
 * Decodes a binary `0x02` CursorData packet from RustDeck into a cached CSS `url(...)` cursor.
 * Header layout: `[0x02, hotx(i16le), hoty(i16le), width(u16le), height(u16le), id(u64le), rgba...]`
 * Automatically downscales cursors larger than 128×128 so browsers do not silently ignore them.
 */
export function parseCursorBinaryPacket(buf: ArrayBuffer): ParsedCursorData | null {
  if (buf.byteLength < 17) return null;
  const view = new DataView(buf);
  if (view.getUint8(0) !== 0x02) return null;

  const hotx = view.getInt16(1, true);
  const hoty = view.getInt16(3, true);
  const width = view.getUint16(5, true);
  const height = view.getUint16(7, true);
  const id = view.getBigUint64(9, true).toString();

  const expectedBytes = width * height * 4;
  if (width === 0 || height === 0 || width > 512 || height > 512) return null;
  if (buf.byteLength < 17 + expectedBytes) return null;

  const rgba = new Uint8ClampedArray(buf, 17, expectedBytes);
  const srcCanvas = document.createElement("canvas");
  srcCanvas.width = width;
  srcCanvas.height = height;
  const srcCtx = srcCanvas.getContext("2d");
  if (!srcCtx) return null;
  srcCtx.putImageData(new ImageData(new Uint8ClampedArray(rgba), width, height), 0, 0);

  let finalW = width;
  let finalH = height;
  let finalHotX = hotx;
  let finalHotY = hoty;
  let outCanvas = srcCanvas;

  if (width > MAX_CSS_CURSOR_DIM || height > MAX_CSS_CURSOR_DIM) {
    const scale = Math.min(MAX_CSS_CURSOR_DIM / width, MAX_CSS_CURSOR_DIM / height);
    finalW = Math.max(1, Math.round(width * scale));
    finalH = Math.max(1, Math.round(height * scale));
    finalHotX = Math.round(hotx * scale);
    finalHotY = Math.round(hoty * scale);
    const dst = document.createElement("canvas");
    dst.width = finalW;
    dst.height = finalH;
    const dstCtx = dst.getContext("2d");
    if (dstCtx) {
      dstCtx.imageSmoothingEnabled = true;
      dstCtx.drawImage(srcCanvas, 0, 0, finalW, finalH);
      outCanvas = dst;
    }
  }

  const dataUrl = outCanvas.toDataURL("image/png");
  const clampedHotX = Math.max(0, Math.min(finalW - 1, finalHotX));
  const clampedHotY = Math.max(0, Math.min(finalH - 1, finalHotY));

  return {
    id,
    hotx: clampedHotX,
    hoty: clampedHotY,
    width: finalW,
    height: finalH,
    dataUrl,
    cssCursor: `url(${dataUrl}) ${clampedHotX} ${clampedHotY}, auto`,
  };
}
