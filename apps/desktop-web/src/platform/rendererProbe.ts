// One-time WebGL probe for the host's renderer choice (ADR 0028). Loaded
// lazily, only when `hello.engine.renderer.probe` asks for it: the host kept
// the GPU path but could not tell whether the driver really accelerates.

/** The GL renderer string, or null when WebGL is unavailable. */
export function webglRenderer(): string | null {
  const canvas = document.createElement("canvas");
  const gl = canvas.getContext("webgl");
  if (!gl) return null;
  try {
    const info = gl.getExtension("WEBGL_debug_renderer_info");
    const value: unknown = gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER);
    return typeof value === "string" ? value.slice(0, 256) : null;
  } finally {
    gl.getExtension("WEBGL_lose_context")?.loseContext();
  }
}
