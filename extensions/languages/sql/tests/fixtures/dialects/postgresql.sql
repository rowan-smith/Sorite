-- PostgreSQL 16: valid statements. The analyser must report nothing here.
CREATE SCHEMA IF NOT EXISTS app;

CREATE TABLE app.users (
    id bigserial PRIMARY KEY,
    email text NOT NULL UNIQUE,
    profile jsonb DEFAULT '{}'::jsonb,
    tags text[] DEFAULT ARRAY[]::text[],
    created timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX CONCURRENTLY IF NOT EXISTS users_email ON app.users (lower(email));

/* A nested /* comment */ is still one comment in PostgreSQL. */
CREATE OR REPLACE FUNCTION app.touch() RETURNS trigger
LANGUAGE plpgsql AS $body$
BEGIN
    NEW.created := now(); -- semicolons inside the body are not statement ends
    RETURN NEW;
END;
$body$;

DO $$ BEGIN RAISE NOTICE 'it''s %', 1; END $$;

SELECT u.id, u.profile->>'name' AS name, u.profile #> '{a,b}' AS path
FROM app.users AS u
WHERE u.email ILIKE $1 AND u.tags @> ARRAY['x'] AND u.id = ANY($2::bigint[])
ORDER BY 1 LIMIT 10 OFFSET 5;

SELECT E'line\nbreak \' quoted', U&'d\0061t\+000061', B'1010', X'1F', 1.5e-3, .5, 'a' || 'b';

INSERT INTO app.users (email) VALUES ('a@example.com')
ON CONFLICT (email) DO UPDATE SET email = excluded.email
RETURNING id;

WITH RECURSIVE t(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM t WHERE n < 5)
SELECT n FROM t;

BEGIN ISOLATION LEVEL SERIALIZABLE;
UPDATE app.users SET email = 'b@example.com' WHERE id = 1;
COMMIT;

SELECT "Mixed Case"."Column" FROM "Mixed Case";
SELECT count(*) FILTER (WHERE x > 0) OVER (PARTITION BY y) FROM generate_series(1, 3) AS g(x, y);
