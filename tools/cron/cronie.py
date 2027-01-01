"""Next runs by cronnext of cronie 1.7.1, each asked from a minute after the last."""
import datetime, os, subprocess, sys, tempfile
program, zone, start = sys.argv[1:4]
start = int(datetime.datetime.fromisoformat(start.replace("Z", "+00:00")).timestamp())
env = {**os.environ, "TZ": zone}
for line in sys.stdin.read().splitlines():
    with tempfile.NamedTemporaryFile("w", suffix=".cron") as f:
        f.write(line + " true\n"); f.flush()
        t, out = start + 60, []
        for _ in range(8):
            r = subprocess.run([program, "-t", str(t), f.name], capture_output=True, text=True, env=env)
            last = r.stdout.strip().removeprefix("next: ")
            if not last.lstrip("-").isdigit() or int(last) < t:
                if os.environ.get("SHOW"): print(line, r.stdout, r.stderr, file=sys.stderr)
                break
            out.append(last); t = int(last) + 60
    print(f"{line}\t{' ' + ' '.join(out) if out else 'E'}")
