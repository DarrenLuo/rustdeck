interface BatchResult {
  succeeded: string[];
  failed: { device_id: string; error: string }[];
}

export async function runDeviceBatches(
  ids: string[],
  send: (chunk: string[]) => Promise<BatchResult>,
  missing: string,
): Promise<BatchResult> {
  const result: BatchResult = { succeeded: [], failed: [] };
  for (let i = 0; i < ids.length; i += 200) {
    const chunk = ids.slice(i, i + 200);
    try {
      const response = await send(chunk);
      const ok = new Set(response.succeeded);
      const errors = new Map(response.failed.map((f) => [f.device_id, f.error]));
      for (const device_id of chunk) {
        if (ok.has(device_id) && !errors.has(device_id)) result.succeeded.push(device_id);
        else result.failed.push({ device_id, error: errors.get(device_id) || missing });
      }
    } catch (err) {
      // Do not retry side effects or issue further chunks after a transport failure.
      for (const device_id of ids.slice(i)) {
        result.failed.push({ device_id, error: err instanceof Error ? err.message : missing });
      }
      break;
    }
  }
  return result;
}
