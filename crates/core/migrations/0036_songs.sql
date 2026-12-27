-- The songs library: texts of instructions and know-how a starling carries for a work order. A song belongs to a
-- department; with no project it is the house's (the global layer, seen by every project), with one it is that
-- project's own. Its text is versioned in lines, one per layer: global (no project, no task), project (project P)
-- and order (project P, task T). A layer with no versions, or whose newest version inherits, takes the text of the
-- layer above.

CREATE TABLE songs (
  id            INTEGER PRIMARY KEY,
  department_id INTEGER NOT NULL REFERENCES departments(id) ON DELETE CASCADE,
  project_id    INTEGER REFERENCES projects(id) ON DELETE CASCADE, -- null = the house's, seen by every project
  key           TEXT    NOT NULL CHECK (length(key) BETWEEN 1 AND 40 AND key NOT GLOB '*[^a-z0-9_]*'),
  name          TEXT    NOT NULL CHECK (length(trim(name)) > 0),
  position      INTEGER NOT NULL,
  origin        TEXT    NOT NULL CHECK (origin IN ('seed', 'owner', 'silbo')),
  created_at    INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX songs_key ON songs(department_id, coalesce(project_id, 0), key);

-- Each line numbers its versions 1, 2, 3…; `inherit` = 1 sends the line back to the layer above from that version on.
CREATE TABLE song_versions (
  id          INTEGER PRIMARY KEY,
  song_id     INTEGER NOT NULL REFERENCES songs(id) ON DELETE CASCADE,
  project_id  INTEGER REFERENCES projects(id) ON DELETE CASCADE,
  task_id     INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
  version     INTEGER NOT NULL CHECK (version >= 1),
  body        TEXT    NOT NULL,
  inherit     INTEGER NOT NULL DEFAULT 0 CHECK (inherit IN (0, 1)),
  author      TEXT    NOT NULL CHECK (author IN ('seed', 'owner', 'silbo')),
  note        TEXT    NOT NULL DEFAULT '',
  created_at  INTEGER NOT NULL,
  CHECK (task_id IS NULL OR project_id IS NOT NULL),
  CHECK ((inherit = 1 AND body = '') OR (inherit = 0 AND length(trim(body)) > 0))
) STRICT;
CREATE UNIQUE INDEX song_versions_line
  ON song_versions(song_id, coalesce(project_id, 0), coalesce(task_id, 0), version);

-- A song taken out of a project (task 0) or out of one of its work orders (the order's task id).
CREATE TABLE song_vetoes (
  song_id     INTEGER NOT NULL REFERENCES songs(id) ON DELETE CASCADE,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  task_id     INTEGER NOT NULL DEFAULT 0 CHECK (task_id >= 0),
  created_at  INTEGER NOT NULL,
  PRIMARY KEY (song_id, project_id, task_id)
) STRICT;

-- An order's vetoes go with its task (task_id has no foreign key: 0 stands for the whole project).
CREATE TRIGGER song_vetoes_of_deleted_task AFTER DELETE ON tasks
BEGIN
  DELETE FROM song_vetoes WHERE task_id = old.id;
END;

-- Know-how a project kept missing: seen in `tasks` (space-separated task ids), proposed as a song, then adopted or
-- declined by the owner.
CREATE TABLE song_gaps (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  department  TEXT    NOT NULL CHECK (length(department) > 0 AND department NOT GLOB '*[^a-z0-9_]*'),
  title       TEXT    NOT NULL CHECK (length(trim(title)) > 0),
  name        TEXT    NOT NULL DEFAULT '',
  body        TEXT    NOT NULL DEFAULT '',
  seen        INTEGER NOT NULL DEFAULT 1 CHECK (seen >= 1),
  tasks       TEXT    NOT NULL DEFAULT '',
  state       TEXT    NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'proposed', 'adopted', 'declined')),
  decision_id INTEGER REFERENCES decisions(id) ON DELETE SET NULL,
  song_id     INTEGER REFERENCES songs(id) ON DELETE SET NULL,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX song_gaps_by_project ON song_gaps(project_id, state);

-- The house's first songs. Other departments' defaults come later.
INSERT INTO songs(department_id, project_id, key, name, position, origin, created_at)
SELECT d.id, NULL, s.column2, s.column3, s.column4, 'seed', CAST(unixepoch('subsec') * 1000 AS INTEGER)
FROM (VALUES
  ('engineering', 'optimisation',  'Optimisation (fast and frugal)',                 1),
  ('engineering', 'clean_code',    'Clean code (patterns, standards, maintainable)', 2),
  ('uiux',        'accessibility', 'Accessibility',                                  1),
  ('security',    'secrets',       'Secrets lookout',                                1)
) s
JOIN departments d ON d.project_id IS NULL AND d.key = s.column1;

INSERT INTO song_versions(song_id, project_id, task_id, version, body, inherit, author, note, created_at)
SELECT s.id, NULL, NULL, 1, b.column3, 0, 'seed', '', CAST(unixepoch('subsec') * 1000 AS INTEGER)
FROM (VALUES
  ('engineering', 'optimisation',
'Measure before you optimise. Find the hot path with a profiler, a benchmark or timings in the logs, and change only what the numbers point at; a guess is not a reason to make code harder to read.

Choose the right shape first: a better algorithm or data structure beats any micro-tuning. Avoid work in loops that can be done once outside them, repeated parsing, and quadratic scans over growing lists; use a map or a set for lookups.

Talk to slow things rarely. Batch database queries instead of one per row, fetch only the columns you use, add an index for each frequent filter, and never call the network or the disk inside a tight loop. Stream large inputs instead of loading them whole.

Be frugal with memory and allocations: borrow instead of cloning, reuse buffers, and keep caches bounded with a clear rule for when they are dropped.

Do not pay for what you do not use: no new dependency for one small function, no background job that polls when an event would do. Keep the fast version as simple as the slow one, and leave a test or a benchmark that shows the gain.'),
  ('engineering', 'clean_code',
'Follow the conventions already in the project before your own taste: its formatter, its linter, its naming, its folder layout and the patterns its nearby code uses. New code should look as if the same person wrote the whole file.

Name things for what they mean in the domain, not for their type. Keep functions short and doing one thing; when a function needs a comment to explain its steps, split it into steps with names. Prefer pure functions for the rules and keep input, output and the database at the edges, so the rules can be tested without them.

Do not repeat yourself: when the same logic appears a second time, move it to one shared helper and use it in both places. But do not build abstractions for cases that do not exist yet.

Handle errors where you can do something about them and pass them up with context otherwise; never swallow one silently. Make invalid states impossible with types and checks rather than with comments.

Leave no dead code, commented-out blocks, stray debug prints or unused imports. Every behaviour you add or change gets a test that would fail without it. Comments explain why, never what the code already says.'),
  ('uiux', 'accessibility',
'Every screen must work with a keyboard alone: every control reachable with Tab in a sensible order, a visible focus ring, Enter and Space acting on buttons, Escape closing dialogs and menus, and focus returning to where it was when a dialog closes.

Use the real element for the job: a button for actions, a link for navigation, a label tied to each input, headings in order, lists for lists. Reach for ARIA only when no native element fits, and then give it the right role, name and state.

Give every control an accessible name that says what it does, every meaningful image a short alternative text, and decorative images an empty one. Icon-only buttons need a label too.

Text must reach a contrast of at least 4.5 to 1 against its background, 3 to 1 for large text and for the borders of controls, in both light and dark themes. Never carry meaning by colour alone: add text, an icon or a pattern.

Respect the user: honour reduced motion, let text grow to 200 percent without breaking the layout, keep touch targets at least 24 pixels, and announce changes that appear on their own, such as errors or a finished task, through a live region.'),
  ('security', 'secrets',
'Nothing private may ever reach a repository: no passwords, API keys, tokens, cookies, private keys or certificates, no connection strings with credentials, no personal paths such as a home folder with a user name in it, no machine names, e-mail addresses or account ids, and no local configuration beyond the project defaults.

Keep secrets out of code from the start. Read them from environment variables or the platform keychain, ship an example file with empty values, and make sure the real local files (.env, local settings, editor and tool state) are listed in .gitignore before the first commit.

Before every commit, check what is staged, not only what you meant to change: read git diff --cached, look for long random strings, words such as key, token, secret or password, and absolute paths. Check logs, test fixtures, screenshots and generated files too; they leak as easily as code.

If a secret was ever committed, deleting it in a new commit is not enough: it stays in the history. Stop, tell the owner, have the credential revoked and replaced, and only then rewrite the history. Never print a secret in output, a log or a message, not even to report it.')
) b
JOIN departments d ON d.project_id IS NULL AND d.key = b.column1
JOIN songs s ON s.department_id = d.id AND s.project_id IS NULL AND s.key = b.column2;
