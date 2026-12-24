-- The organisation as data: departments in four areas, each with its head and its specialties, switched on and off
-- per project and per request. A department with no project is the house's and every project has it; a project
-- may add departments of its own. Tasks name the department that owns them by its key.

CREATE TABLE departments (
  id          INTEGER PRIMARY KEY,
  project_id  INTEGER REFERENCES projects(id) ON DELETE CASCADE, -- null = the house's, seen by every project
  key         TEXT    NOT NULL CHECK (length(key) BETWEEN 1 AND 40 AND key NOT GLOB '*[^a-z0-9_]*'),
  area        TEXT    NOT NULL CHECK (area IN ('coordinate', 'create', 'care', 'operate')),
  position    INTEGER NOT NULL,
  name        TEXT    NOT NULL CHECK (length(trim(name)) > 0),  -- English; the panel names house rows by key
  head        TEXT    NOT NULL CHECK (length(trim(head)) > 0),
  portrait    TEXT    NOT NULL DEFAULT '',                       -- the guide's picture; empty shows an initial
  provisional INTEGER NOT NULL DEFAULT 0 CHECK (provisional IN (0, 1)),
  activation  TEXT    NOT NULL
              CHECK (activation IN ('always', 'on_demand', 'per_project', 'exposed', 'scheduled')),
  created_at  INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX departments_key ON departments(coalesce(project_id, 0), key);

CREATE TABLE specialties (
  id            INTEGER PRIMARY KEY,
  department_id INTEGER NOT NULL REFERENCES departments(id) ON DELETE CASCADE,
  key           TEXT    NOT NULL CHECK (length(key) BETWEEN 1 AND 40 AND key NOT GLOB '*[^a-z0-9_]*'),
  name          TEXT    NOT NULL CHECK (length(trim(name)) > 0),
  kind          TEXT    NOT NULL CHECK (kind IN ('starling', 'song', 'both')), -- its own starling, or a song one carries
  position      INTEGER NOT NULL,
  UNIQUE (department_id, key)
) STRICT;

-- Who switched a department on or off: request 0 is the whole project, n is the project's request R-n. The owner's
-- row wins over Rumbo's; with neither, the department's default activation applies.
CREATE TABLE department_activations (
  project_id    INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  request       INTEGER NOT NULL DEFAULT 0 CHECK (request >= 0),
  department_id INTEGER NOT NULL REFERENCES departments(id) ON DELETE CASCADE,
  changed_by    TEXT    NOT NULL CHECK (changed_by IN ('owner', 'rumbo')),
  active        INTEGER NOT NULL CHECK (active IN (0, 1)),
  changed_at    INTEGER NOT NULL,
  PRIMARY KEY (project_id, request, department_id, changed_by)
) STRICT;

INSERT INTO departments(project_id, key, area, position, name, head, portrait, provisional, activation, created_at)
SELECT NULL, column1, column2, column3, column4, column5, column6, column7, column8,
       CAST(unixepoch('subsec') * 1000 AS INTEGER)
FROM (VALUES
  ('service',     'coordinate', 1,  'Customer service',                   'Trina',  'trina',  0, 'always'),
  ('direction',   'coordinate', 2,  'Project direction',                  'Rumbo',  'rumbo',  0, 'always'),
  ('product',     'create',     1,  'Product',                            'Diana',  '',       1, 'on_demand'),
  ('engineering', 'create',     2,  'Engineering',                        'Bit',    'bit',    0, 'on_demand'),
  ('uiux',        'create',     3,  'UI/UX',                              'Clic',   'clic',   0, 'on_demand'),
  ('research',    'create',     4,  'Research',                           'Lupe',   'lupe',   0, 'on_demand'),
  ('art',         'create',     5,  'Visual art',                         'Paleta', 'paleta', 0, 'on_demand'),
  ('audiovisual', 'create',     6,  'Audiovisual',                        'Toma',   '',       1, 'on_demand'),
  ('gamedesign',  'create',     7,  'Game design',                        'Dado',   'dado',   0, 'on_demand'),
  ('content',     'create',     8,  'Content and marketing',              'Pluma',  'pluma',  0, 'on_demand'),
  ('docs',        'create',     9,  'Documentation',                      'Folio',  'folio',  0, 'per_project'),
  ('quality',     'care',       1,  'Quality',                            'Visto',  'visto',  0, 'per_project'),
  ('security',    'care',       2,  'Security and compliance',            'Vigía',  'vigia',  0, 'exposed'),
  ('improvement', 'care',       3,  'Continuous improvement',             'Silbo',  'silbo',  0, 'per_project'),
  ('operations',  'operate',    1,  'Operations and recurring services',  'Tictac', 'tictac', 0, 'scheduled'),
  ('analytics',   'operate',    2,  'Analytics',                          'Cifra',  'cifra',  0, 'per_project')
);

INSERT INTO specialties(department_id, key, name, kind, position)
SELECT d.id, s.column2, s.column3, s.column4, s.column5
FROM (VALUES
  ('service',     'intake',           'Interview and intake interpreter',                                  'starling', 1),
  ('service',     'presentation',     'Visual reports and presentation',                                   'starling', 2),
  ('service',     'translation',      'Translation',                                                       'starling', 3),
  ('direction',   'classification',   'Request classification',                                            'starling', 1),
  ('direction',   'planning',         'Planning',                                                          'starling', 2),
  ('direction',   'usage_allocation', 'Usage allocation (budget per request)',                             'starling', 3),
  ('product',     'vision',           'Product vision',                                                    'starling', 1),
  ('product',     'priorities',       'Priorities',                                                        'starling', 2),
  ('product',     'acceptance',       'Acceptance criteria',                                               'starling', 3),
  ('product',     'ux',               'High-level user experience',                                        'starling', 4),
  ('engineering', 'architecture',     'Architecture and systems (classes, services and how they talk)',    'starling', 1),
  ('engineering', 'networking',       'Communications and networks (APIs, protocols, internet, real time)', 'starling', 2),
  ('engineering', 'frontend',         'Frontend',                                                          'starling', 3),
  ('engineering', 'backend',          'Backend',                                                           'starling', 4),
  ('engineering', 'data',             'Data',                                                              'starling', 5),
  ('engineering', 'implementation',   'Implementation (write and test the code)',                          'starling', 6),
  ('engineering', 'optimisation',     'Optimisation (fast and frugal)',                                    'both',     7),
  ('engineering', 'clean_code',       'Clean code (patterns, standards, maintainable)',                    'song',     8),
  ('uiux',        'flows',            'Flows',                                                             'starling', 1),
  ('uiux',        'usability',        'Usability',                                                         'starling', 2),
  ('uiux',        'accessibility',    'Accessibility',                                                     'song',     3),
  ('research',    'web',              'Web and repositories',                                              'starling', 1),
  ('research',    'comparisons',      'Comparisons',                                                       'starling', 2),
  ('research',    'state_of_the_art', 'State of the art',                                                  'starling', 3),
  ('research',    'scraping',         'Data collection (scraping)',                                        'starling', 4),
  ('art',         'illustration',     'Illustration',                                                      'starling', 1),
  ('art',         'iconography',      'Iconography',                                                       'starling', 2),
  ('art',         'brand',            'Brand and corporate image',                                         'starling', 3),
  ('art',         'modeling_3d',      '3D',                                                                'starling', 4),
  ('audiovisual', 'video_editing',    'Video editing',                                                     'starling', 1),
  ('audiovisual', 'audio_voice',      'Audio and voice',                                                   'starling', 2),
  ('audiovisual', 'animation',        'Animation and motion graphics',                                     'starling', 3),
  ('gamedesign',  'mechanics',        'Mechanics',                                                         'starling', 1),
  ('gamedesign',  'levels',           'Levels',                                                            'starling', 2),
  ('gamedesign',  'balance',          'Balance',                                                           'starling', 3),
  ('content',     'writing',          'Writing',                                                           'starling', 1),
  ('content',     'translation',      'Translation',                                                       'starling', 2),
  ('content',     'marketing',        'Marketing',                                                         'starling', 3),
  ('docs',        'for_agents',       'For agents',                                                        'starling', 1),
  ('docs',        'technical',        'Technical, with a code graph',                                      'starling', 2),
  ('docs',        'for_people',       'For people',                                                        'starling', 3),
  ('quality',     'tests',            'Tests',                                                             'starling', 1),
  ('quality',     'fresh_eyes',       'Fresh eyes',                                                        'starling', 2),
  ('quality',     'chorus_lenses',    'Chorus lenses (performance, clean code, security)',                 'starling', 3),
  ('security',    'secrets',          'Secrets',                                                           'starling', 1),
  ('security',    'licences',         'Licences',                                                          'starling', 2),
  ('security',    'privacy',          'Privacy',                                                           'starling', 3),
  ('security',    'vetoes',           'The owner''s limits (vetoes)',                                      'starling', 4),
  ('improvement', 'retrospective',    'Retrospective',                                                     'starling', 1),
  ('improvement', 'rules',            'Rules',                                                             'starling', 2),
  ('improvement', 'model_routes',     'Model routes',                                                      'starling', 3),
  ('improvement', 'new_songs',        'New songs',                                                         'starling', 4),
  ('operations',  'deployment',       'Deployment and deliveries',                                         'starling', 1),
  ('operations',  'scheduled_tasks',  'Scheduled tasks',                                                   'starling', 2),
  ('operations',  'backups',          'Backups',                                                           'starling', 3),
  ('operations',  'monitoring',       'Monitoring and 24-hour watch',                                      'starling', 4),
  ('analytics',   'usage_costs',      'Usage and costs',                                                   'starling', 1),
  ('analytics',   'metrics',          'Metrics',                                                           'starling', 2),
  ('analytics',   'experiments',      'Experiments',                                                       'starling', 3),
  ('analytics',   'dashboards',       'Dashboards',                                                        'starling', 4),
  ('analytics',   'context_read',     'Context read per starling',                                         'starling', 5)
) s
JOIN departments d ON d.project_id IS NULL AND d.key = s.column1;

-- Tasks name their department by key. The old engineering labels become engineering; anything else unknown, none.
ALTER TABLE tasks RENAME COLUMN domain TO department;
UPDATE tasks SET department = 'engineering' WHERE department IN ('architecture', 'frontend', 'backend', 'data');
UPDATE tasks SET department = ''
WHERE department <> '' AND department NOT IN (SELECT key FROM departments WHERE project_id IS NULL);

-- The product head, the final reviewer and the coach are now switched by their departments. A stage the owner had
-- switched off (in the project, or globally with no project value) becomes the owner's choice for that department.
INSERT OR IGNORE INTO department_activations(project_id, request, department_id, changed_by, active, changed_at)
SELECT p.id, 0, d.id, 'owner', 0, CAST(unixepoch('subsec') * 1000 AS INTEGER)
FROM projects p
JOIN (VALUES ('product_head.enabled', 'product'),
             ('final_reviewer.enabled', 'quality'),
             ('coach.enabled', 'improvement')) m
JOIN departments d ON d.project_id IS NULL AND d.key = m.column2
WHERE coalesce(
  (SELECT s.value FROM settings s WHERE s.project_id = p.id AND s.key = m.column1),
  (SELECT s.value FROM settings s WHERE s.project_id IS NULL AND s.key = m.column1)
) = 'false';
DELETE FROM settings WHERE key IN ('product_head.enabled', 'final_reviewer.enabled', 'coach.enabled');
