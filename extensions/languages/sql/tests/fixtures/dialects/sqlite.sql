-- SQLite 3: valid statements. The analyser must report nothing here.
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    `title` TEXT NOT NULL,
    [body] TEXT,
    "created" REAL DEFAULT (julianday('now'))
) STRICT;

CREATE TRIGGER notes_touch AFTER UPDATE ON notes
BEGIN
    UPDATE notes SET created = julianday('now') WHERE id = NEW.id;
    SELECT RAISE(IGNORE) WHERE NEW.title = '';
END;

BEGIN IMMEDIATE;
INSERT INTO notes (title) VALUES (?1), (:title), (@other), ($dollar);
COMMIT;

SELECT id, title FROM notes WHERE title GLOB 'a*' AND body LIKE '%x%' ESCAPE '\' LIMIT 5;
SELECT X'53514C', 'it''s', CASE WHEN 1 THEN 'a' END;
EXPLAIN QUERY PLAN SELECT * FROM notes;
