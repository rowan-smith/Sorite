#!/usr/bin/env python3
"""Write the comparison inputs to a directory (default ./corpus).

The dialect samples are copied from the analyser's test fixtures; the
large and pathological inputs are generated (seeded, so the same each run).
"""
import os, random, shutil, sys

out = sys.argv[1] if len(sys.argv) > 1 else "corpus"
here = os.path.dirname(os.path.abspath(__file__))
fixtures = os.path.join(here, "../../../extensions/languages/sql/tests/fixtures/dialects")
os.makedirs(out, exist_ok=True)
for name in os.listdir(fixtures):
    shutil.copy(os.path.join(fixtures, name), out)

random.seed(7)
templates = [
    "SELECT u.id, u.email, count(o.id) AS n FROM app.users u LEFT JOIN app.orders o ON o.user_id = u.id WHERE u.created > now() - interval '{d} days' AND u.email LIKE '%{s}%' GROUP BY u.id, u.email HAVING count(o.id) > {n} ORDER BY n DESC LIMIT 50;",
    "INSERT INTO app.orders (user_id, total, note) VALUES ({n}, {d}.50, 'note {s}'), ({d}, {n}.25, NULL);",
    "UPDATE app.users SET email = lower(email), profile = profile || '{{\"k\": {n}}}'::jsonb WHERE id IN (SELECT user_id FROM app.orders WHERE total > {d});",
    "-- comment {s}\nCREATE TABLE IF NOT EXISTS app.t{n} (\n    id bigint PRIMARY KEY,\n    name text NOT NULL,\n    created timestamptz DEFAULT now()\n);",
    "WITH recent AS (SELECT * FROM app.orders WHERE created > now() - interval '1 day')\nSELECT r.user_id, sum(r.total) FROM recent r GROUP BY r.user_id;",
    "DELETE FROM app.orders WHERE total < 0 AND note ILIKE '%x{s}%';",
]
parts, size = [], 0
while size < 10_000_000:
    t = random.choice(templates).format(d=random.randint(1, 99), n=random.randint(1, 9999), s=random.choice("abcdefgh"))
    parts.append(t)
    size += len(t) + 1
large = "\n".join(parts) + "\n"

def write(name, text):
    with open(os.path.join(out, name), "w") as f:
        f.write(text)

write("medium.sql", "\n".join(parts[:2000]) + "\n")
write("cap4m.sql", large.encode()[:4 * 1024 * 1024].decode(errors="ignore"))
write("many.sql", "SELECT 1;\n" * 500_000)
write("longstr.sql", "SELECT '" + "x" * 2_000_000 + "';")
write("deep.sql", "SELECT " + "(" * 100_000 + "1" + ")" * 100_000 + ";")
write("unclosed.sql", "(" * 10_000)
write("comments.sql", "/*" * 50_000)
write("syntax-errors.sql", "SELEC 1;\nSELECT FROM WHERE;\nSELECT a b c FROM t;\nINSERT INTO t VALUES;\n"
      "CREATE TABLE (a int);\nSELECT * FROM t WHERE a = ;\nUPDATE t SET WHERE a = 1;\nSELECT 1 +;\n")
print(f"wrote inputs to {out}")
