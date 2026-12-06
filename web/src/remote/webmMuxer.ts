/**
 * Clean-room Apache-2.0 live WebM (EBML / Matroska) muxer for low-latency
 * MediaSource Extensions (MSE) playback of raw VP9 / VP8 frames over plain HTTP.
 *
 * Emits a streaming WebM init segment (unknown-size Segment) followed by
 * definite-size single-frame Clusters so Chrome, Edge, and Firefox decode
 * every incoming frame immediately without waiting for subsequent frames.
 */

const textEncoder = new TextEncoder();

function encodeVintSize(size: number): Uint8Array {
  if (size <= 0x7e) {
    return new Uint8Array([0x80 | size]);
  }
  if (size <= 0x3ffe) {
    return new Uint8Array([0x40 | ((size >> 8) & 0x3f), size & 0xff]);
  }
  if (size <= 0x1ffffe) {
    return new Uint8Array([
      0x20 | ((size >> 16) & 0x1f),
      (size >> 8) & 0xff,
      size & 0xff,
    ]);
  }
  return new Uint8Array([
    0x10 | ((size >>> 24) & 0x0f),
    (size >>> 16) & 0xff,
    (size >>> 8) & 0xff,
    size & 0xff,
  ]);
}

function encodeUint(value: number): Uint8Array {
  const v = Math.max(0, Math.floor(value));
  if (v <= 0xff) return new Uint8Array([v]);
  if (v <= 0xffff) return new Uint8Array([(v >> 8) & 0xff, v & 0xff]);
  if (v <= 0xffffff) {
    return new Uint8Array([(v >> 16) & 0xff, (v >> 8) & 0xff, v & 0xff]);
  }
  const hi = Math.floor(v / 0x100000000);
  const lo = v >>> 0;
  if (hi === 0) {
    return new Uint8Array([
      (lo >>> 24) & 0xff,
      (lo >>> 16) & 0xff,
      (lo >>> 8) & 0xff,
      lo & 0xff,
    ]);
  }
  return new Uint8Array([
    (hi >>> 24) & 0xff,
    (hi >>> 16) & 0xff,
    (hi >>> 8) & 0xff,
    hi & 0xff,
    (lo >>> 24) & 0xff,
    (lo >>> 16) & 0xff,
    (lo >>> 8) & 0xff,
    lo & 0xff,
  ]);
}

function concatBytes(parts: Uint8Array[]): Uint8Array {
  let total = 0;
  for (const p of parts) total += p.byteLength;
  const out = new Uint8Array(total);
  let offset = 0;
  for (const p of parts) {
    out.set(p, offset);
    offset += p.byteLength;
  }
  return out;
}

function ebmlElement(id: number[], payload: Uint8Array): Uint8Array {
  const idBytes = new Uint8Array(id);
  const sizeBytes = encodeVintSize(payload.byteLength);
  return concatBytes([idBytes, sizeBytes, payload]);
}

function ebmlUint(id: number[], value: number): Uint8Array {
  return ebmlElement(id, encodeUint(value));
}

function ebmlAscii(id: number[], text: string): Uint8Array {
  return ebmlElement(id, textEncoder.encode(text));
}

export type WebmVideoCodec = "vp9" | "vp8";

/**
 * Builds the WebM EBML header + unknown-size Segment + Info + Video TrackEntry.
 */
export function buildWebmInitSegment(
  codec: WebmVideoCodec,
  width: number,
  height: number,
): Uint8Array {
  const safeW = Math.max(16, Math.min(8192, Math.round(width) || 1920));
  const safeH = Math.max(16, Math.min(8192, Math.round(height) || 1080));

  const ebmlHeader = ebmlElement(
    [0x1a, 0x45, 0xdf, 0xa3],
    concatBytes([
      ebmlUint([0x42, 0x86], 1), // EBMLVersion
      ebmlUint([0x42, 0xf7], 1), // EBMLReadVersion
      ebmlUint([0x42, 0xf2], 4), // EBMLMaxIDLength
      ebmlUint([0x42, 0xf3], 8), // EBMLMaxSizeLength
      ebmlAscii([0x42, 0x82], "webm"), // DocType
      ebmlUint([0x42, 0x87], 4), // DocTypeVersion
      ebmlUint([0x42, 0x85], 2), // DocTypeReadVersion
    ]),
  );

  // Unknown-size Segment header: ID 0x18538067 + 8-byte all-ones VINT
  const segmentHeader = new Uint8Array([
    0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
  ]);

  const info = ebmlElement(
    [0x15, 0x49, 0xa9, 0x66],
    concatBytes([
      ebmlUint([0x2a, 0xd7, 0xb1], 1_000_000), // TimecodeScale = 1ms
      ebmlAscii([0x4d, 0x80], "RustDeck"), // MuxingApp
      ebmlAscii([0x57, 0x41], "RustDeck"), // WritingApp
    ]),
  );

  const videoEl = ebmlElement(
    [0xe0],
    concatBytes([
      ebmlUint([0xb0], safeW), // PixelWidth
      ebmlUint([0xba], safeH), // PixelHeight
    ]),
  );

  const trackEntry = ebmlElement(
    [0xae],
    concatBytes([
      ebmlUint([0xd7], 1), // TrackNumber = 1
      ebmlUint([0x73, 0xc5], 1), // TrackUID = 1
      ebmlUint([0x83], 1), // TrackType = Video (1)
      ebmlUint([0x9c], 0), // FlagLacing = 0
      ebmlAscii([0x86], codec === "vp9" ? "V_VP9" : "V_VP8"), // CodecID
      videoEl,
    ]),
  );

  const tracks = ebmlElement([0x16, 0x54, 0xae, 0x6b], trackEntry);

  return concatBytes([ebmlHeader, segmentHeader, info, tracks]);
}

/**
 * Wraps one raw VP9 or VP8 frame into a self-contained definite-size WebM Cluster.
 */
export function buildWebmFrameCluster(
  timestampMs: number,
  isKey: boolean,
  frameData: Uint8Array,
): Uint8Array {
  const timecodeEl = ebmlUint([0xe7], Math.max(0, Math.floor(timestampMs)));

  const blockHeader = new Uint8Array([
    0x81, // TrackNumber = 1 (VINT)
    0x00,
    0x00, // Relative timecode = 0ms (Cluster timecode carries exact timestamp)
    isKey ? 0x80 : 0x00, // Flags: bit 7 = Keyframe
  ]);

  const simpleBlockSize = encodeVintSize(4 + frameData.byteLength);
  const simpleBlockPayloadLen =
    1 + simpleBlockSize.byteLength + 4 + frameData.byteLength;
  const clusterBodyLen = timecodeEl.byteLength + simpleBlockPayloadLen;
  const clusterSize = encodeVintSize(clusterBodyLen);

  const out = new Uint8Array(4 + clusterSize.byteLength + clusterBodyLen);
  let pos = 0;
  // Cluster ID: 0x1F43B675
  out[pos++] = 0x1f;
  out[pos++] = 0x43;
  out[pos++] = 0xb6;
  out[pos++] = 0x75;
  out.set(clusterSize, pos);
  pos += clusterSize.byteLength;
  out.set(timecodeEl, pos);
  pos += timecodeEl.byteLength;
  // SimpleBlock ID: 0xA3
  out[pos++] = 0xa3;
  out.set(simpleBlockSize, pos);
  pos += simpleBlockSize.byteLength;
  out.set(blockHeader, pos);
  pos += 4;
  out.set(frameData, pos);
  return out;
}
