export interface Stats {
  median_ms: number;
  p95_ms: number;
  /** Only with at least 100 samples (null otherwise). */
  p99_ms: number | null;
  max_ms: number;
  samples: number;
}

export function stats(values: number[]): Stats | null {
  if (values.length === 0) return null;
  const v = [...values].sort((a, b) => a - b);
  const q = (p: number) => v[Math.round((v.length - 1) * p)]!;
  const round = (x: number) => Math.round(x * 1000) / 1000;
  return {
    median_ms: round(q(0.5)),
    p95_ms: round(q(0.95)),
    p99_ms: v.length >= 100 ? round(q(0.99)) : null,
    max_ms: round(v[v.length - 1]!),
    samples: v.length,
  };
}

export function nextFrame(): Promise<number> {
  return new Promise((resolve) => requestAnimationFrame(resolve));
}
