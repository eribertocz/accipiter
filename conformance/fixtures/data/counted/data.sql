-- The data of the counted model, run in the database the test creates (CFS-2): three visits.
CREATE SCHEMA public;
CREATE TABLE public.visits (visit_id INTEGER NOT NULL);
INSERT INTO public.visits VALUES (1), (2), (3);
