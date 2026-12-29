-- The data of the doors model, run in the DuckLake catalog the test creates (CFS-2): four samples
-- of NORTH, with the largest numbers, nulls and a text with control characters, and one of SOUTH.
-- The largest `huge` is a power of two: a Parquet file holds this type as a double.
CREATE SCHEMA gold;
CREATE TABLE gold.samples (sample_id INTEGER NOT NULL, region VARCHAR NOT NULL, big BIGINT NULL, huge HUGEINT NULL, amount DECIMAL(18,3) NULL, ratio DOUBLE NULL, label VARCHAR NULL, day DATE NULL);
INSERT INTO gold.samples VALUES
  (1, 'NORTH', 42, 43, 12.345, 0.1, 'Potosí, "quoted"', '2026-11-28'),
  (2, 'NORTH', 9223372036854775807, CAST('1267650600228229401496703205376' AS HUGEINT), 999999999999999.999, 1e300, 'bell' || chr(7) || ' escape' || chr(27) || '[31m line' || chr(10) || 'end', '1969-12-31'),
  (3, 'NORTH', -9223372036854775808, -1, -0.001, -1.5, '', '9999-12-31'),
  (4, 'NORTH', NULL, NULL, NULL, NULL, NULL, NULL),
  (5, 'SOUTH', 7, 7, 7.000, 7.5, 'southern', '2026-11-28');
CREATE TABLE gold.payroll (payroll_id INTEGER NOT NULL);
INSERT INTO gold.payroll VALUES (1);
