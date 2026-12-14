# Distance kernels with the CPU instruction set and cosine loads — PRD

**Version**: 1.0
**Date**: 2026-12-14
**Parent document**: [Approximate Vector Indexes — PRD](tables-vector-indexes.prd.en.md) (v1.2)

> English translation of [tables-vector-kernels.prd.md](tables-vector-kernels.prd.md). The Spanish original is
> authoritative if they differ.

## Objective and context

Today the distance kernels of Krummi are compiled for the common minimum of x86-64 (SSE2): two `f64` numbers per
instruction, even though almost every current CPU supports AVX2 (four) and many support AVX-512 (eight). In the L2
threshold query of 17.4, which computes the exact distance of all 100,000 rows, that computation took 62.7 % of the
cycles in the last profile, and it is the only one of the three queries of 17.4 where PostgreSQL with pgvector is still
ahead (by 6 to 9 % round by round in the comparison of 2026-12-14). In addition, the most common use case of vectors,
semantic search for retrieval-augmented generation (RAG), uses the cosine metric over normalized embeddings, and no
benchmark load measures it: those of 17.4 are L2 over random, unnormalized vectors. And a cosine column stores the norm
of each vector (N4 of the tables), but the exact search and the index compute it again on every row.

This PRD:

- makes the distance kernels use the **best instruction set of the CPU**, chosen at run time, **with the same bits** as
  today on every platform;
- makes the exact search and the index with cosine **use the stored norm**;
- adds **two cosine loads** to the benchmark, W40 and W41, and cosine queries to the comparison with pgvector;
- adds a **diagnostic query** that says which instruction set the kernels use.

No existing operation changes its result: neither the rows, nor their order, nor the distances, unless a stored norm is
damaged (NV6). The format of the store does not change.

### Product decisions

| ID | Decision |
|---|---|
| NV1 | **Instruction set chosen at run time** (user: «Exactos e índice (Recommended)»): on x86-64, the kernels of the `f32` vector elements choose among SSE2, AVX2 and AVX-512 the widest one that the CPU has and the operating system enables, without going past the cap of NV4. They are the exact ones of the exact search, of the thresholds and of the rest of the distances of 17.4, which compute in `f64`; that of the norm, also when writing; and those of the vector index when training, assigning and comparing with the SQ8 codes, which compute in `f32` over the vectors that the index uses, including those of an `f16` or `i8` column. The exact kernels of `f16`, `i8` and `bit` may use the same mechanism, without obligation. There is **a single choice per process**, the same for all the kernels that use it: it is made at most once, before the first computation that needs it or the first read of the diagnostic of NV5, gives the same result from any thread and does not change while the process lives. |
| NV2 | **Same bits with any set** (makes VI2 of 7.6 and VQ3 of 17.4 precise): with any of the three sets, each kernel gives the same bits as today, with the summation order of document 5, without fused multiply-add (FMA) and without changing the precision (`f64` in the exact ones, `f32` in those of the index). The exact search, the approximate one with the same store file and every distance of 17.4 give the same rows, in the same order and with the same distances as before this PRD, on every platform and with any set. |
| NV3 | **Unsafe code, inside a dependency** (user: «Dependencia externa (Recommended)»; applies the annotation of D12 of the root, which admits dependencies with unsafe code case by case): calling a kernel compiled for an instruction set chosen at run time requires Rust unsafe code, and there is no reasonable safe alternative: safe Rust only vectorizes for the set fixed at compile time, and compiling the library for AVX2 or AVX-512 would make it fail on the CPUs that do not have it (a packaging decision of document 6, out of scope). It is done by a Rust-only dependency (no C), widely used and maintained, which encapsulates that code behind a safe interface; the library still has no unsafe code outside the Pager and the C interface, and its check of D12 keeps passing. The execution chooses the dependency and annotates it, with its reason, in D12 of the root, as that annotation requires. It is the only new dependency of the library. |
| NV4 | **Cap at compile time** (user: «Opción de compilación (Recommended)» and «Es un tope (Recommended)»): a compile option of the library, for tests and measurements, fixes the highest set that the kernels may use: SSE2, AVX2 or AVX-512. Without it, the cap is AVX-512; if several are set, the lowest one applies. The kernels use the widest one that the CPU has without going past the cap; a CPU without the set of the cap uses the widest one it has, without failing. No binary changes path because of the process environment: there is no environment variable or run-time option that changes it. The cap names the path that the kernels choose, not what the compiler vectorizes if it is compiled with other CPU options (out of scope). |
| NV5 | **Diagnostic of the chosen set** (user: «En informes del banco (Recommended)»): a new public operation of the library, read-only, that takes no arguments, does not need an open store and cannot fail, returns the name of the set that the kernels of NV1 use in this process: `sse2`, `avx2` or `avx512`. It never names one that the CPU does not have or one above the cap of NV4, and within a process it always gives the same one. It does not change the information of the store or any other public output. |
| NV6 | **Stored norm in cosine** (user: «Sí, en este PRD (Recommended)» and «Error de daño (Recommended)»): the exact search with the cosine metric, every cosine distance of 17.4 and the vector index of a cosine column use the norm that the column stores with each vector (N4) instead of computing it again on every row. It is the same computation that the write did, so the distances and the index give the same bits as today (NV2). It is checked that it is finite and positive, as the write leaves it, on every row whose cosine distance is computed (those that a prior filter discards are not read); if it is not, the search or the query fails with the damage error class (G6 of the root), without returning any distance computed with it, and a batch of the index worker fails like any other damage it reads, with VI13: the index stays as it was before that batch, without informing anyone, and the rows stay pending. |
| NV7 | **Cosine loads** (CS14 of the queries; user: «Exacta y aproximada (Recommended)», «768 normalizados (Recommended)» and «Con cat = v (Recommended)»): two new overhead loads, **W40** `consulta-vecinos-coseno-exactos` and **W41** `consulta-vecinos-coseno-aproximados`, like W38 and W39 of VQ16 (same table, statements, filter, `k`, checksum of CU22, threshold of 0.80 against its direct operation of 7.6, reduced run, `no aplica` in the other engines, and W41 in the process and over the table of W40, like W39 with W38), except in this: the column is `vector(f32, 768)` with the cosine metric and its vector index is cosine; the vectors, of the rows and of the queries, are generated like those of W38 with another fixed seed and then normalized (each one divided by its norm in `f64` and rounded to `f32`); and the distance of the statements and of the direct operations is the cosine one. In the reduced run W41 takes the exact path, like W39, because the table stays below the threshold of VI6. An unmet threshold of 0.80 follows K13 of the benchmark (CS14). |
| NV8 | **Comparison with pgvector** (follows VQ16, not the recall@10 rule of VI15): the comparison of the closing report of 17.4 (W38, W39 and the L2 threshold) adds three cosine queries over the data of NV7, in Krummi and in PostgreSQL with pgvector (cosine distance operator and cosine IVFFlat index with the lists and probes of W39), on one thread, without a threshold: W40, W41 and a cosine distance threshold without a filter. Its radius is a constant of the data of NV7, fixed once so that about 0.1 % of the rows pass with its seed, the same in both engines. It reports the recall@10 of the approximate queries and the set of NV5. |
| NV9 | **Performance goal** (user: «Frente a SSE2 forzado (Recommended)» and «1,3× solo en el umbral L2 (Recommended)»): on the Linux measurement machine, the L2 threshold query of 17.4 performs at least **1.3 times** better with the AVX2 cap than with the SSE2 cap (NV4): in a paired A/B of 20 rounds with the same commit, the same data and the same machine, each round runs the comparison of 17.4 with the two binaries, in alternating order and with the same fixed-seed data, and its ratio is the p50 with SSE2 divided by the p50 with AVX2; the figure is the median of the 20 ratios. With the same A/B, the ratio of W40 and those of the AVX-512 cap against SSE2 and against AVX2 are reported without a threshold. As in VI15, if the ratio of the L2 threshold stays below 1.3, the PRD stays not closed until the user decides; if AVX-512 performs worse than AVX2, the report says so and the user decides the default cap, without that preventing the PRD from closing. |
| NV10 | **Measurement of the existing loads** (N11 of the tables and its annotation of 2026-11-20, CS14): the closing report measures before and after the change, on Windows and on Linux, all the benchmark loads with the rule of N11, with 10 to 20 rounds of W38 and W39, which are the affected ones. W40 and W41 are measured only after, because they do not exist before. W38 and W39 keep their threshold of 0.80. A regression of W38 or W39 confirmed in those rounds is reported in the closing report and the user decides; it does not prevent closing the PRD, not even if it misses its threshold of 0.80, which follows K13 (CS14: it becomes a separate change). |
| NV11 | **Tests** (D3 of the root): the tests of the kernels run on Windows x64 and on Linux x86-64, with each cap of NV4 that the CPU of the machine has; continuous integration runs them with the SSE2 and AVX2 caps and with no cap. With a cap that the CPU does not have, the tests run with the set that the diagnostic gives (NV4) and check that it is the widest one that the CPU has without going past the cap; the AVX-512 cap, with real AVX-512, is tested on the Linux measurement machine, which has it. It restores Windows in AC-VI10, which the annotation of 7.6 of 2026-11-25 had left on Linux only. |

### Starting state

Verified on 2026-12-14 in the code and in the measurements:

- The exact kernels convert each element to `f64` and accumulate in 16 lanes with a fixed summation tree and the tail in
  order (document 5, *Arithmetic in `f64`* and *Determinism*); those of the index do the same in `f32` over the vectors
  that the index uses, to which an `f16` or `i8` column is converted. A golden test fixes the bits of the exact L2, dot
  product and cosine distances and of the norm of `f32` vectors; the other kernels (those of the index, `f16` and `i8`)
  are compared with a reference, the comparison with the SQ8 codes with a tolerance.
- The compiler vectorizes the kernels with SSE2, the x86-64 minimum for which the library is compiled; there is no
  run-time choice of the instruction set and no compile option that changes it.
- Document 5 forbids choosing at run time between kernels with a different number of lanes, not between instruction
  sets with the same lanes: «AVX2 and SSE2 produce the same bits for the same `L`». Its table of approaches leaves for
  later a dependency that chooses at run time with its unsafe code inside.
- The library forbids unsafe code outside the Pager and the C interface (D12), with an automatic check; the root admits,
  case by case, Rust-only dependencies with unsafe code, annotated with their reason in the PRD that introduces them. A
  test of 7.7 checks that the dependencies of the library are only its own.
- A cosine column stores the `f64` norm after each vector (N4); reading the row removes it, and the exact search and the
  index compute it again on every row with the same computation.
- The benchmark has loads W1 to W39; the vector ones, W38 and W39 (VQ16), use L2 over `vector(f32, 128)` with uniform
  random elements in [-1, 1), unnormalized. No load and no comparison with pgvector uses cosine. The header of the
  benchmark report does not say which instruction set Krummi uses.
- Platforms: Windows x64 and Linux x86-64 with glibc (D3); ARM64 is out of scope in the root. Continuous integration
  tests on both, without fixing the instruction set.
- Comparison of 2026-12-14 on the Linux measurement machine (AMD Ryzen 7 8700G, with AVX2 and AVX-512, 16 MB of L3
  cache; three rounds, p50): W38 4.07–4.15 ms in Krummi and 4.41–4.44 ms in pgvector; W39 0.23 ms and 0.84–0.94 ms; L2
  threshold 13.81–14.40 ms and 12.97–13.22 ms.
- The profile of the L2 threshold of 17.4 that attributes 62.7 % of the cycles to the exact distance is from 2026-12-12,
  before the `vector-query-performance` execution, which prepared the query vector in `f64` once and sped up that query
  by about 9 %; it was not profiled again afterwards.

## Actors

- **Application developer (Rust)**: searches, filters and queries with distances as today and gets the same results; may
  read the diagnostic of NV5.
- **Maintainer**: compiles with the cap of NV4 for the tests and the A/B, runs W40 and W41 in the benchmark and the
  comparison with pgvector, and reads the chosen set in the reports.

## Flow

1. The application makes its first distance computation or reads the diagnostic; at that moment the widest set of the CPU
   without going past the cap is chosen, once for the whole process (NV1, NV4).
2. All the distances of the process use that set and give the usual bits (NV2).
3. A search with cosine uses the stored norm of each row, after checking it (NV6).
4. The maintainer runs the benchmark and the comparison with pgvector; their reports say which set they used (NV5, NV7,
   NV8).
5. The maintainer compiles with the SSE2 cap and with the AVX2 cap and compares the two binaries (NV9).

## Validations and messages

| Situation | Rule | Message |
|---|---|---|
| Reading the diagnostic | NV5 | It does not fail; there is no message |
| A cap above what the CPU has | NV4 | It is not an error; the diagnostic says the set used |
| A stored norm that is not finite and positive, in a row whose cosine distance a search or a query computes | NV6 | The operation fails with the damage error class and the error data that class already has |
| The same norm, read by the index worker | NV6, VI13 | None: the batch fails without informing anyone and is retried |
| Requesting W40 or W41 in the benchmark | NV7 | Like the other loads; an unknown identifier fails with the message the benchmark already has |

There are no other new errors or messages: those of the ancestors apply.

## Output

The existing operations do not change in form or result (NV2). The diagnostic of NV5 returns one of three names:
`sse2`, `avx2` or `avx512`.

The benchmark report adds in its header, right after the *Krummi* line and in every run (also the reduced one and with
`--solo-krummi-voron`), a line with the set chosen by the processes that measure Krummi; the *Núcleos* line of B5 stays
right after *Procesador*. For example:

```text
- Krummi: 0.1.0 (f42d9ce8)
- Instrucciones de las distancias: avx512
```

W40 and W41 appear in the benchmark report like the other loads, with their name from NV7, their ratio against the
direct operation and their threshold of 0.80; in the reduced run, without a threshold, and W41 with its path like W39.
The threshold count of the report becomes 41.

The report of the comparison of 17.4 for Krummi adds, after its vector index line, the same line with the chosen set,
and after its table of 17.4, always, a cosine section with the same columns; that of pgvector, its own. For example:

```text
## Krummi, consultas de coseno (100000 filas de 768 dimensiones)

| Consulta | Filas por consulta | recall@10 | p50 ms | p95 ms |
|---|---|---|---|---|
| W40: `nearest` exacto con coseno, k = 10, `cat = v` | 10.0 | exacto | … | … |
| W41: `nearest` con permiso con coseno, k = 10, sin filtro | 10.0 | … | … | … |
| Umbral: distancia `cosine` < … | … | exacto | … | … |
```

## Reuse

- The 16-lane kernels, their summation order and their golden test (document 5): they are compiled for several sets,
  not rewritten with another order.
- The norm that the cosine column already stores (N4) and the damage error class (G6).
- Loads W38 and W39 (VQ16) and the overhead loads of the queries (CS14).
- The comparison of 17.4 with pgvector and its script (VI15, VQ16).

## Out of scope

- ARM64, NEON and every platform outside D3 of the root: the diagnostic only names x86-64 sets.
- Compiling the library with compiler CPU options (for example, for the native CPU): the cap and the diagnostic keep
  naming the path that the kernels choose.
- Changing the precision of the kernels (computing the exact ones in `f32`), using FMA, changing the number of lanes or the
  summation order, or changing any distance that Krummi returns.
- Choosing the set by its measured speed instead of by its width (NV1), or with an environment variable or a run-time
  option (NV4).
- Distributing a binary compiled only for AVX2 or AVX-512 (a packaging decision of document 6).
- Offering the diagnostic of NV5 in the C interface, in the binding or in a command line.
- Using the instruction set of the CPU in other computations (checksums, hashing, compression).
- Storing norms for L2 or for the dot product, or computing L2 from norms.
- The copy of the kernels of the approximate index laboratory, which is not part of the library.
- Loads or comparisons with real downloaded embeddings, with the dot product or with other dimensions.
- Parallelizing a search, changing the vector index, its training or its quantization, or the format of the store.

## Left to the implementation

- Which dependency of NV3 is used, as long as it meets the annotation of D12 of the root; the execution annotates it.
- The name of the compile option of NV4 and of the diagnostic operation of NV5.
- Which extensions each name requires besides its base (AVX2 or AVX-512), as long as the CPU and the system enable them
  and the computation does not use FMA (NV2).
- Which exact kernels of `f16`, `i8` and `bit` also use the mechanism (NV1); those that do meet NV2 and NV11.
- The value of the radius of the cosine threshold of NV8; the report states it.
- How the pgvector script loads the cosine data, as long as the queries are those of NV8.

## Acceptance criteria

Those of the ancestors apply; AC-VI10 applies with each cap and again on Windows (NV11).

1. **AC-NV1** — Given the golden test extended to all the kernels that use the mechanism of NV1 (exact ones and that of
   the `f32` norm, and those of the index when training, assigning and comparing with the SQ8 codes, without
   tolerance), with vectors of extreme values (near overflow, subnormals, lengths that leave a tail), when it runs with
   each cap of NV4 that the CPU has, on Windows x64 and on Linux x86-64, then every result gives exactly the bits that
   the test fixes, which are those of the base commit of the execution, and no distance or norm of the exact kernels is
   NaN or infinite; continuous integration runs it with the SSE2 and AVX2 caps and with no cap; and on the Linux
   measurement machine it runs with the three caps, each with its set (NV2, NV11).
2. **AC-NV2** — Given each machine where it is tested, when the diagnostic is read, then it is the widest one that the
   CPU has without going past the cap with which it was compiled; on the Linux measurement machine, with no cap it
   returns `avx512`, with the AVX2 cap `avx2`, with the SSE2 cap `sse2` and with the AVX2 and SSE2 caps together `sse2`;
   and two reads in the same process, one before and one after computing distances and from different threads, give the
   same (NV1, NV4, NV5).
3. **AC-NV3** — Given a store file written with the base commit of the execution, with `f32`, `f16` and `i8` vector
   columns with the L2, dot product and cosine metrics, extreme values and a ready index with no pending rows in each,
   when the base commit and the library with each cap that the CPU has each open their own copy of that file, without
   writing to it and without the index worker changing anything while comparing, and make the same exact searches,
   approximate searches and queries of 17.4 with distances, then the rows, their order and their distances are
   bit-for-bit identical. It is a differential check of the execution, with its evidence in the closing report; the
   tests that remain fix the expected results (NV2, NV6).
4. **AC-NV4** — Given a cosine column, when it is searched, queried with a cosine distance and its index is trained and
   used, then a test hook that counts the norm computations of the rows read counts none (that of the query vector and
   those of the writes are not counted); and given a row whose stored norm is changed to zero, to a NaN or to an
   infinity with a test hook, when an exact search, a query or an approximate search computes its distance, then they
   fail with the damage error class; when a prior filter discards it, they do not fail; and when the index worker reads
   it, its batch fails, the index stays as it was and the row stays pending (NV6, VI13).
5. **AC-NV5** — Given the check of D12 of the root, when it runs, then it passes: the library has no unsafe code outside
   the Pager and the C interface; the dependency of NV3 is the only new direct dependency of the library and is annotated
   with its reason in D12; and the closing report shows that neither it nor its dependencies compile C code (NV3).
6. **AC-NV6** — Given the benchmark, when W40 and W41 run, then their checksum is that of their reference, the report
   gives their ratio and their threshold of 0.80, counts 41 thresholds and carries the line of the chosen set; and in the
   reduced run, without a threshold, with W41 through the exact path (NV5, NV7).
7. **AC-NV7** — Given the Linux measurement machine, when the A/B of NV9 is made, then the median of the ratios of the
   L2 threshold of 17.4, AVX2 cap against SSE2 cap, is at least 1.3, and the report also gives the ratios of W40 and of
   the AVX-512 cap, and says whether AVX-512 performs worse than AVX2 (NV9).
8. **AC-NV8** — Given the closing of this PRD, when its report is reviewed, then it includes the comparison of NV8 with
   the radius of the cosine threshold, the recall@10 and the chosen set, and the measurements of NV10 (NV8, NV10).

## Annotations to other PRDs

This PRD changes or refines rules of earlier documents, which will carry the annotations of the day it closes (in their
translations too):

- [krummi.prd.en.md](../krummi.prd.en.md): D12, the dependency of NV3 with its reason; AC19, the benchmark loads include
  W40 and W41.
- [benchmark.prd.en.md](../benchmark/benchmark.prd.en.md): K7 and *Output*, the report counts 41 thresholds and its
  header carries the instruction set line; K11, the table of loads adds W40 and W41 with their reduced quantities; AC-K2,
  the expected texts of the report change for the same reason, with the set line fixed by the test.
- [tables-vector-indexes.prd.en.md](tables-vector-indexes.prd.en.md): VI2 (makes precise: the same bits with any
  instruction set, NV2); VI15 (the comparison of 17.4 with pgvector adds the cosine queries of NV8, which follow VQ16);
  AC-VI10 and the annotation of 2026-11-25 (Windows becomes a criterion again for the kernels, NV11).
- [tables-collation.prd.en.md](tables-collation.prd.en.md): IC11 and AC-IC12 (not gaining dependencies holds for text
  folding; the library gains that of NV3).
- [queries.prd.en.md](../queries/queries.prd.en.md): CS14, the overhead loads W40 and W41 (NV7).
- [queries-vectors.prd.en.md](../queries/queries-vectors.prd.en.md): VQ3 (makes precise: bit-for-bit identical also with
  any instruction set, NV2); VQ16 (adds W40, W41 and the cosine queries of the comparison, NV7, NV8).
- Design, document 5: the summary («Kernels are safe Rust», «No new dependency in v1»), *Determinism* (forbids choosing
  at run time only between kernels with a different number of lanes), the table of approaches of *Fast distance in safe
  Rust* (chooses at run time with a dependency), the table of costs (the SSE2 base and the dependency policy) and the
  decided design («no unsafe and no dependency»): the kernels remain safe Rust in the library, with a dependency that
  chooses the set at run time (NV1, NV3).

## References

- Parent: [tables-vector-indexes.prd.en.md](tables-vector-indexes.prd.en.md) (VI2, VI6, VI15, AC-VI10); its parent,
  [tables.prd.en.md](tables.prd.en.md) (N4, N11); the root, [krummi.prd.en.md](../krummi.prd.en.md) (D3, D12, G6, AC19).
- [queries.prd.en.md](../queries/queries.prd.en.md) (CS14); [queries-vectors.prd.en.md](../queries/queries-vectors.prd.en.md)
  (VQ3, VQ16); [queries-single-table.prd.en.md](../queries/queries-single-table.prd.en.md) (CU22);
  [benchmark.prd.en.md](../benchmark/benchmark.prd.en.md) (K7, K11, K13, AC-K2);
  [benchmark-krummi-voron.prd.en.md](../benchmark/benchmark-krummi-voron.prd.en.md) (B5);
  [tables-collation.prd.en.md](tables-collation.prd.en.md) (IC11, AC-IC12).
- Design of the tables, document 5: [05-vectors.md](../../../design/tables/05-vectors.md).
- `vector-query-performance` execution: [report](../../../../odd/done/queries/vector-query-performance-report.md);
  Codex performance analysis: [2026-12-12-code.md](../../../reviews/queries-vectors-performance/2026-12-12-code.md).
