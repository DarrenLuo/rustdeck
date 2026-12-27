export type ConsoleSseKind = "hello" | "devices" | "conns" | "relays" | "audits" | "all";

// Process CR immediately, then absorb an optional LF (even in the next chunk).
export function createSseParser(onEvent: (kind: ConsoleSseKind) => void) {
  const data: string[] = [];
  let line = "";
  let afterCR = false;
  let size = 0;
  return (chunk: string) => {
    for (const char of chunk) {
      const skip = afterCR && char === "\n";
      afterCR = char === "\r";
      if (skip) continue;
      if (++size > 64 * 1024) throw new RangeError("SSE event too large");
      if (!afterCR && char !== "\n") {
        line += char;
        continue;
      }
      if (line !== "") {
        if (line.startsWith("data:")) data.push(line.slice(5).trimStart());
        line = "";
        continue;
      }
      size = 0;
      if (!data.length) continue;
      const json = data.join("\n");
      data.length = 0;
      let kind: unknown;
      try {
        kind = JSON.parse(json)?.kind;
      } catch {
        continue;
      }
      if (kind === "hello" || kind === "devices" || kind === "conns" ||
          kind === "relays" || kind === "audits" || kind === "all") {
        onEvent(kind);
      }
    }
  };
}
