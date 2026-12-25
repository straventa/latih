/** The first `max` bytes of a body. The rest is not read. */
export async function readStart(body: ReadableStream<Uint8Array> | null, max: number): Promise<Uint8Array> {
  const out = new Uint8Array(max);
  let size = 0;
  if (body) {
    const reader = body.getReader();
    while (size < max) {
      const { done, value } = await reader.read();
      if (done) break;
      const part = value.subarray(0, max - size);
      out.set(part, size);
      size += part.length;
    }
    await reader.cancel();
  }
  return out.subarray(0, size);
}

export function randomHex(bytes: number): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(bytes)), (b) => b.toString(16).padStart(2, "0")).join("");
}
