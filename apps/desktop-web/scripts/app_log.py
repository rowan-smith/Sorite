"""Launch the app with its info log on stderr and wait for log lines.

Window-driving checks (input_check.py, keyboard_ime_check.py) wait for
"frontend connected" and "document opened" instead of fixed sleeps, so a
slow debug build or CI runner does not fail them.
"""
import os
import queue
import shutil
import subprocess
import threading
import time


class App:
    def __init__(self, argv: list[str], env: dict[str, str] | None = None):
        env = dict(env or os.environ)
        env.setdefault("RUST_LOG", "sorite_web=info")
        self.proc = subprocess.Popen(argv, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                                     text=True, env=env)
        self.lines: queue.Queue[str] = queue.Queue()
        self.seen: list[str] = []
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        assert self.proc.stderr
        for line in self.proc.stderr:
            self.lines.put(line)

    def wait_for(self, text: str, timeout: float = 60) -> bool:
        """True once a log line containing `text` appears (counting lines
        already seen since the last wait for the same text is not done:
        each call consumes up to the matching line)."""
        deadline = time.time() + timeout
        while time.time() < deadline:
            try:
                line = self.lines.get(timeout=0.2)
            except queue.Empty:
                if self.proc.poll() is not None and self.lines.empty():
                    return False
                continue
            self.seen.append(line)
            if text in line:
                return True
        return False

    def tail(self, n: int = 20) -> str:
        return "".join(self.seen[-n:])

    def stop(self) -> None:
        self.proc.terminate()
        try:
            self.proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def screenshot(name: str) -> str:
    """Save the X screen to $SORITE_SHOTS/<name>.png (CI uploads it) when
    that is set and ImageMagick's `import` exists. Returns a note for the
    failure detail."""
    folder = os.environ.get("SORITE_SHOTS")
    if not folder or not shutil.which("import"):
        return ""
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, f"{name}.png")
    done = subprocess.run(["import", "-window", "root", path], capture_output=True, text=True)
    return f"\nscreenshot: {path}" if done.returncode == 0 else f"\nscreenshot failed: {done.stderr.strip()}"
