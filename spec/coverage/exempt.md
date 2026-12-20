# Rules exempt from the coverage scope

Rules with no observable behavior of their own (CFS-4.3): definitions, architecture and process.
Each group names the check or review item that covers it. Only the specification author edits this file.

| Rules | Why exempt | Covered by |
|---|---|---|
| CNV-1.1, CNV-1.2, CNV-2.1, CNV-2.2, CNV-2.3, CNV-3.1, CNV-3.2 | Conventions of the specification itself | Check `spec-structure` |
| PRI-0, PRI-1, PRI-2, PRI-3, PRI-4, PRI-5, PRI-6, PRI-7, PRI-8, PRI-9, PRI-10, PRI-11, PRI-12, PRI-13, PRI-14, PRI-15, PRI-16 | Principles; each is stated as rules in the file its table names | The rules it names |
| ENG-1.1, ENG-1.2, ENG-1.3, ENG-1.4, ENG-1.5, ENG-1.6, ENG-2.1, ENG-2.2, ENG-2.3, ENG-2.4, ENG-2.5, ENG-2.6, ENG-2.7, ENG-2.8 | Architecture of the crates | Checks `dependency-graph` and `boundaries`; ENG-2.6 by the lint `unreachable_pub` of check `lint` |
| ENG-3.1, ENG-3.2, ENG-3.3, ENG-3.4, ENG-3.5, ENG-3.6, ENG-3.7, ENG-3.8, ENG-3.9 | Code quality | Checks `format`, `lint`, `unsafe`, `size`; review |
| ENG-4.2, ENG-4.3 | Determinism of the code: clock and randomness only through their interfaces | Check `boundaries` |
| ENG-5.1, ENG-5.2, ENG-5.3, ENG-5.4, ENG-5.5, ENG-6.1, ENG-6.2, ENG-6.3, ENG-6.4 | How tests and changes are made | Check `rule-coverage`; review |
| TEC-1.1, TEC-1.2, TEC-1.3, TEC-1.4, TEC-1.5, TEC-1.6, TEC-1.7, TEC-1.8, TEC-2.1, TEC-2.2, TEC-2.3, TEC-2.4, TEC-3.1, TEC-3.2, TEC-3.3, TEC-3.4, TEC-3.5, TEC-4.1, TEC-4.2, TEC-5.1, TEC-5.2, TEC-5.3, TEC-5.4, TEC-6.1, TEC-6.2, TEC-6.3 | Language, dependencies, tools and licenses | Checks `dependencies`, `unsafe`, `lint`, `platforms` |
| OPS-6.1, OPS-6.2, OPS-6.3, OPS-6.4, OPS-6.5 | Dependency rules | Check `dependencies` |
| OPS-3.4, OPS-4.4 | Architecture: the remedy if a multi-replica behavior stops being acceptable; the signing interface that admits a hardware module | Review; check `boundaries` (signing only through the interface of `accipiter-ports`) |
| TST-1.1, TST-1.2, TST-1.3, TST-1.4, TST-1.5, TST-1.6, TST-2.1, TST-2.2, TST-2.3, TST-2.6, TST-2.7, TST-2.8, TST-2.8a, TST-2.9, TST-2.10, TST-2.11, TST-2.12, TST-2.13, TST-2.14, TST-3.1, TST-3.2, TST-3.3, TST-3.4, TST-3.5, TST-3.6 | Rules about the tests themselves | Check `rule-coverage` and the gates of RDM-3 |
| CFS-1.1, CFS-1.2, CFS-1.3, CFS-1.4, CFS-1.5, CFS-2.1, CFS-2.2, CFS-3.1, CFS-3.2, CFS-3.3, CFS-3.4, CFS-3.5, CFS-3.6, CFS-3.7, CFS-3.8, CFS-3.9, CFS-3.10, CFS-3.11, CFS-3.12, CFS-4.1, CFS-4.2, CFS-4.3, CFS-4.4, CFS-4.5, CFS-4.6, CFS-4.7, CFS-4.8, CFS-5.1, CFS-5.2, CFS-6.1, CFS-6.2, CFS-6.3 | Format and rules of the conformance suite | The suite runner and check `rule-coverage` |
| CIN-1.1, CIN-1.2, CIN-1.3, CIN-1.4, CIN-1.5, CIN-1.6, CIN-1.7, CIN-1.8, CIN-1.9, CIN-1.10, CIN-2.1, CIN-2.2, CIN-2.3, CIN-2.4, CIN-2.5, CIN-3.1, CIN-3.2, CIN-3.3, CIN-3.4, CIN-3.5, CIN-3.6, CIN-4.1, CIN-4.2, CIN-4.3, CIN-4.4, CIN-4.5, CIN-4.6, CIN-4.7, CIN-5.1, CIN-5.2, CIN-5.3, CIN-5.4 | What CI and the release workflow do | The workflows themselves; branch protection; each scheduled check of CIN-2 from its version, confirmed by the engineering review (RDM-3.3) |
| FLU-1.0, FLU-1.1, FLU-1.2, FLU-3.1, FLU-3.2, FLU-3.3, FLU-3.4, FLU-3.5, FLU-3.6, FLU-4.1, FLU-4.2, FLU-4.3, FLU-5.1, FLU-5.2, FLU-5.3, FLU-5.4, FLU-5.5, FLU-5.6, FLU-5.7, FLU-5.8, FLU-5.9, FLU-6.1, FLU-6.2, FLU-6.3, FLU-7.1, FLU-7.2, FLU-7.3, FLU-8.1, FLU-8.2, FLU-8.3, FLU-9.1, FLU-9.2, FLU-10.1, FLU-10.2, FLU-11.1, FLU-11.2, FLU-11.3, FLU-11.4, FLU-12.1, FLU-12.2, FLU-12.3, FLU-12.4, FLU-12.5, FLU-12.6, FLU-12.7, FLU-12.8, FLU-12.9, FLU-12.10, FLU-12.11, FLU-12.12, FLU-13.1, FLU-13.2, FLU-13.3, FLU-13.4, FLU-13.5, FLU-13.6, FLU-13.7, FLU-13.8, FLU-14.1, FLU-14.2, FLU-14.3, FLU-14.4, FLU-14.5, FLU-14.6 | How people and agents work | Checks `scope`, `co-author`, `issue-label`, `language`; denied commands; review |
| RDM-1.1, RDM-1.2, RDM-1.3, RDM-1.4, RDM-1.5, RDM-2.1, RDM-3.1, RDM-3.2, RDM-3.3, RDM-5.1, RDM-5.2, RDM-5.3, RDM-5.4, RDM-5.5, RDM-5.6, RDM-5.7, RDM-8.1, RDM-8.2, RDM-8.3, RDM-8.4, RDM-8.5, RDM-8.6, RDM-8.7, RDM-8.8, RDM-8.9, RDM-8.10, RDM-8.11, RDM-8.12 | Planning and release rules | The gates and the release conditions (CIN-4.2) |
| THR-1.1, THR-1.2, THR-1.3, THR-1.4, THR-2.1, THR-2.2 | Definitions of the threat model and how its catalog is used | Check `rule-coverage` (the rows); review |
