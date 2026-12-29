-- The data of the model of the unusable elements, run in the DuckLake catalog the test creates
-- (CFS-2). No question of its test reaches it.
CREATE SCHEMA gold;
CREATE TABLE gold.clients (client_id INTEGER NOT NULL, district VARCHAR NOT NULL);
INSERT INTO gold.clients VALUES (1, 'NORTH');
CREATE TABLE gold.visits (visit_id INTEGER NOT NULL, client_ref INTEGER NOT NULL, reason VARCHAR NOT NULL);
INSERT INTO gold.visits VALUES (1, 1, 'review');
