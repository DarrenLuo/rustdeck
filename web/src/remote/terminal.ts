export const WS_BIN_TERMINAL_DATA = 0x54;

export function* terminalFrames(text: string) {
  const bytes = new TextEncoder().encode(text);
  let start = 0;
  while (start < bytes.length) {
    let end = Math.min(start + 200 * 1024, bytes.length);
    // Keep split UTF-8 sequences together even if the peer decodes per frame.
    while (end < bytes.length && (bytes[end] & 0xc0) === 0x80) end--;
    const frame = new Uint8Array(2 + end - start);
    frame[0] = WS_BIN_TERMINAL_DATA;
    frame[1] = 0;
    frame.set(bytes.subarray(start, end), 2);
    yield frame;
    start = end;
  }
}
