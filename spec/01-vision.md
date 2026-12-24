# 1. Vision

## What Accipiter is

Accipiter is the semantic query service of Ornis. It receives a business question, checks who is
asking, asks Menura for the exact query with the permissions already inside it, runs that query
on the data Mergus published, and returns the result with a signed receipt that states which
model, which data and which moment it came from.

## Who it serves

Three kinds of client, through three doors: applications such as Ceyx and Nucifraga (API), AI
agents of other makers (MCP), and analysts using Python or R (Arrow Flight SQL).

## What it promises

1. The same number for the same question, through any door.
2. Every user sees only what their permissions allow, and cannot find out what else exists.
3. Every number can be proven: a signed receipt, a sealed audit log and an exact repeat.
4. A dashboard does not change its figures while someone is looking at it: a session pins the
   model, the data and "today".
5. Nobody leaves the others without service.

## What it is not

| It is not | Who does it |
|---|---|
| A semantic compiler: it does not decide joins, metrics or row permissions | Menura |
| A data loader or transformer | Mergus |
| An application with screens | Ceyx |
| Artificial intelligence or a natural-language translator | Nucifraga |
| An identity provider: it stores no users and no passwords | The company's identity provider |
| A data warehouse: it stores no business data permanently | DuckLake and ClickHouse |
| A free-form SQL server | — |

What version 1.0.0 guarantees, and what it rejects, is in [`roadmap.md`](roadmap.md), RDM-6.
