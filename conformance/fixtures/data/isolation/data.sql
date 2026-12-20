-- The data of the isolation model, run in the DuckLake catalog the test creates (CFS-2). The
-- orders of NORTH total 150 and those of SOUTH 2000; the stock totals 42.
CREATE SCHEMA gold;
CREATE TABLE gold.orders (order_id INTEGER NOT NULL, region VARCHAR NOT NULL, amount INTEGER NOT NULL);
INSERT INTO gold.orders VALUES (1, 'NORTH', 100), (2, 'NORTH', 50), (3, 'SOUTH', 2000);
CREATE SCHEMA public;
CREATE TABLE public.stock (item_id INTEGER NOT NULL, quantity INTEGER NOT NULL);
INSERT INTO public.stock VALUES (1, 40), (2, 2);
