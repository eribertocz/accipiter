-- The data of the values model, run in the DuckLake catalog the test creates (CFS-2): one column
-- for each kind of value, with an ordinary row, one of extremes and one of nulls.
CREATE SCHEMA gold;
CREATE TABLE gold.samples (sample_id INTEGER NOT NULL, flag BOOLEAN NULL, tiny TINYINT NULL, big BIGINT NULL, huge HUGEINT NULL, unsigned_big UBIGINT NULL, amount DECIMAL(18,3) NULL, single FLOAT NULL, ratio DOUBLE NULL, label VARCHAR NULL, raw BLOB NULL, code UUID NULL, day DATE NULL, hour TIME NULL, moment TIMESTAMP NULL, instant TIMESTAMP WITH TIME ZONE NULL);
INSERT INTO gold.samples VALUES
  (1, true, 7, 42, 43, 44, 12.345, 0.5, 0.1, 'Potosí, "quoted"', '\x00\xFF'::BLOB, '0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b', '2026-11-28', '06:30:15.25', '2026-11-28 06:30:15.123456', '2026-11-28 06:30:15.123456+00'),
  (2, false, -128, -9223372036854775808, 120000000000000000000000000000000000000, 18446744073709551615, -999999999999999.999, -1.5, 1e300, '', ''::BLOB, '00000000-0000-0000-0000-000000000000', '1969-12-31', '00:00:00', '1969-12-31 23:59:59.999999', '1969-12-31 23:59:59.999999+00'),
  (3, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
