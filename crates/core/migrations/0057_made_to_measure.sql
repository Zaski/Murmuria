-- The song-kind custom specialties a work order carries, as a JSON array of custom_specialties ids in the head's
-- order. A starling-kind one needs no column: its key sits in work_orders.specialty.
ALTER TABLE work_orders ADD COLUMN custom_songs TEXT NOT NULL DEFAULT '[]'
  CHECK (json_valid(custom_songs) AND json_type(custom_songs) = 'array');
