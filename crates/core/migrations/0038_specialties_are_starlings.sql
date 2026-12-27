-- Specialties are starlings only: songs live in the songs library (0036, seeded by 0037 with the same keys). The
-- specialties that were only a song go, the ones that were either become starlings, and the kind goes with them.

DELETE FROM specialties WHERE kind = 'song';
UPDATE specialties SET kind = 'starling' WHERE kind = 'both';
ALTER TABLE specialties DROP COLUMN kind;
