-- The data of the pages model, run in the DuckLake catalog the test creates (CFS-2): 262144
-- pages of 64 documents, whose text is of 4096 letters. The text of every page is 1 GiB.
CREATE SCHEMA public;
CREATE TABLE public.documents (document_id INTEGER NOT NULL, body VARCHAR NOT NULL);
INSERT INTO public.documents SELECT i, repeat(chr(CAST(65 + i % 26 AS INTEGER)), 4096) FROM range(64) t(i);
CREATE TABLE public.pages (page_id INTEGER NOT NULL, document_id INTEGER NOT NULL);
INSERT INTO public.pages SELECT i, i % 64 FROM range(262144) t(i);
