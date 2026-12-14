"""The informative comparison of VI15 of the vector indexes PRD (7.6) with PostgreSQL and pgvector: the same Cohere
data the engine measures (`krummi-ann-lab preparar`), one thread (`max_parallel_workers_per_gather = 0`), an IVFFlat
index of 1,000 lists with iterative searches (`ivfflat.iterative_scan`), and the measures the closing report compares:
the p95 of a search at each number of probes with its recall@10, without a filter and with a filter that lets few rows
pass and one that lets many pass; the p95 of inserting one row with and without the index; the p95 of an empty query
(`SELECT 1`), which is what the protocol costs; and the versions.

With `--consultas`, instead, the comparison of VQ16 of the vectors in queries PRD (17.4), also informative: the three
queries the example `vector_queries` of `krummi-bench` measures in Krummi as statements, on the data it writes in the
data folder (`vecinos-base.fvecs`, `vecinos-consultas.fvecs` and `vecinos.json`: 100,000 rows of 128 dimensions with
key `k` and category `k mod 10`), each run once to warm up and then timed, one per query, with p50 and p95:

1. W38's query: the exact 10 nearest with `cat = i mod 10`, before the vector index exists, so PostgreSQL can only
   answer it exactly (with the B-tree index on `cat` or a scan).
2. A distance threshold: the rows whose `l2` distance is below the radius of `vecinos.json`, also before the vector
   index exists (no index serves it).
3. W39's query: the 10 nearest without a filter through an IVFFlat index with Krummi's lists and probes
   (`vecinos.json`) and `ivfflat.iterative_scan = relaxed_order`, as VI15; recall@10 against the exact 10 nearest,
   computed by a scan before the index is created.

Each query projects the key and the distance, as the statements do.

Then, always, the three cosine queries of NV8 of the vector kernels PRD on the data of W40 and W41 that the example
writes beside them (`coseno-base.fvecs`, `coseno-consultas.fvecs` and `coseno.json`: normalized vectors of 768
dimensions), in a table of their own, with pgvector's cosine distance operator `<=>` and, for W41's query, an IVFFlat
index `vector_cosine_ops` with Krummi's lists and probes; the threshold has no filter. They print their own section.

Run it through `pgvector_compare.sh`, which starts PostgreSQL and this client in containers on the same machine. Its
messages are in Spanish (repository rule).

Usage: python pgvector_compare.py <data folder> <report> [--filas N] [--sondeos 20,30,...]
       python pgvector_compare.py <data folder> <report> --consultas
"""

import argparse
import json
import re
import array
import struct
import sys
import time

import psycopg

QUERIES = 1000
FILTERED_QUERIES = 200
INSERTS = 2000
CATEGORIES = 100


def records(path, limit=None):
    """The vectors of an `fvecs` file, each as an `array('f')`, up to `limit`."""
    with open(path, "rb") as f:
        count = 0
        while limit is None or count < limit:
            head = f.read(4)
            if not head:
                return
            (dim,) = struct.unpack("<i", head)
            values = array.array("f")
            values.frombytes(f.read(4 * dim))
            yield values
            count += 1


def literal(values):
    return "[" + ",".join(repr(x) for x in values) + "]"


def percentile(times, p):
    times = sorted(times)
    return times[round((len(times) - 1) * p / 100)] * 1000.0


def read_truth(path):
    """The ids of each query's neighbours in an `ivecs` file, the first 10."""
    out = []
    with open(path, "rb") as f:
        while True:
            head = f.read(4)
            if not head:
                return out
            (dim,) = struct.unpack("<i", head)
            ids = array.array("i")
            ids.frombytes(f.read(4 * dim))
            out.append(list(ids[:10]))


def copy_rows(conn, base, rows, table="docs", categories=CATEGORIES):
    """Loads the base into `table` with a binary COPY, row `i` with the category `i mod categories`: pgvector's binary
    form is the dimension, a reserved int16 and big-endian `float4`s."""
    with conn.cursor() as cur:
        with cur.copy(f"COPY {table} (id, cat, v) FROM STDIN (FORMAT BINARY)") as copy:
            copy.write(b"PGCOPY\n\xff\r\n\x00" + struct.pack("!ii", 0, 0))
            chunk = []
            for i, values in enumerate(records(base, rows)):
                values.byteswap()
                vector = struct.pack("!hh", len(values), 0) + values.tobytes()
                chunk.append(struct.pack("!hiqiqi", 3, 8, i, 8, i % categories, len(vector)) + vector)
                if len(chunk) == 10_000:
                    copy.write(b"".join(chunk))
                    chunk = []
            copy.write(b"".join(chunk) + struct.pack("!h", -1))
    conn.commit()


def timed_inserts(conn, queries, first):
    """The p50 and p95 of inserting one row per transaction (autocommit, synchronous)."""
    times = []
    with conn.cursor() as cur:
        for i in range(INSERTS):
            v = literal(queries[i % len(queries)])
            start = time.perf_counter()
            cur.execute(
                "INSERT INTO docs (id, cat, v) VALUES (%s, %s, %s::vector)",
                (first + i, (first + i) % CATEGORIES, v),
            )
            times.append(time.perf_counter() - start)
        cur.execute("DELETE FROM docs WHERE id >= %s", (first,))
        conn.commit()
    return percentile(times, 50), percentile(times, 95)


def search(conn, queries, count, where, probes, expected):
    """recall@10, p50 and p95 of the index search after one warm-up pass."""
    sql = f"SELECT id FROM docs {where} ORDER BY v <-> %s::vector LIMIT 10"
    with conn.cursor() as cur:
        cur.execute(f"SET ivfflat.probes = {probes}")
        texts = [literal(q) for q in queries[:count]]
        for t in texts:
            cur.execute(sql, (t,))
            cur.fetchall()
        times, hits = [], 0
        for t, truth in zip(texts, expected):
            start = time.perf_counter()
            cur.execute(sql, (t,))
            found = [r[0] for r in cur.fetchall()]
            times.append(time.perf_counter() - start)
            hits += len(set(found) & set(truth))
    return hits / (10 * count), percentile(times, 50), percentile(times, 95)


def plan(conn, query, where, probes):
    """The plan PostgreSQL runs for the search of `query` with `where`, as EXPLAIN (ANALYZE) prints it."""
    sql = f"EXPLAIN (ANALYZE, COSTS OFF, TIMING OFF) SELECT id FROM docs {where} ORDER BY v <-> %s::vector LIMIT 10"
    with conn.cursor() as cur:
        cur.execute(f"SET ivfflat.probes = {probes}")
        cur.execute(sql, (literal(query),))
        # The query's vector, 768 numbers, is shortened.
        return [re.sub(r"'\[[^]]*\]'", "'[…]'", r[0]) for r in cur.fetchall()]


def exact_truth(conn, queries, count, where):
    """The exact 10 nearest with the filter, by a sequential scan."""
    sql = f"SELECT id FROM docs {where} ORDER BY v <-> %s::vector LIMIT 10"
    out = []
    with conn.cursor() as cur:
        cur.execute("SET enable_indexscan = off")
        cur.execute("SET enable_bitmapscan = off")
        cur.execute("SET max_parallel_workers_per_gather = 8")
        for q in queries[:count]:
            cur.execute(sql, (literal(q),))
            out.append([r[0] for r in cur.fetchall()])
        cur.execute("RESET enable_indexscan")
        cur.execute("RESET enable_bitmapscan")
        cur.execute("SET max_parallel_workers_per_gather = 0")
    return out


def timed_queries(conn, sql, params_of, count, truth=None, k=None):
    """Rows per query, recall@k against `truth` (or None), the exact `k` nearest of each query, and p50 and p95 of
    `sql` with `params_of(i)` for each of `count` queries, after one warm-up pass."""
    with conn.cursor() as cur:
        for i in range(count):
            cur.execute(sql, params_of(i))
            cur.fetchall()
        times, rows, hits = [], 0, 0
        for i in range(count):
            start = time.perf_counter()
            cur.execute(sql, params_of(i))
            found = cur.fetchall()
            times.append(time.perf_counter() - start)
            rows += len(found)
            if truth is not None:
                hits += len({r[0] for r in found} & set(truth[i]))
    recall = None if truth is None else hits / (k * count)
    return rows / count, recall, percentile(times, 50), percentile(times, 95)


def compare_queries(conn, data, prefix, operator, opclass):
    """W38's, W39's and a distance threshold's queries, or W40's, W41's and the cosine threshold's, on the files of
    `vector_queries` whose names start with `prefix`, with the distance `operator` and an IVFFlat index of `opclass`:
    the parameters, the versions, the times to load and to build the index, whether the approximate query uses the
    index, and each query's rows per query, recall, p50 and p95."""
    with open(f"{data}/{prefix}.json", encoding="utf-8") as f:
        params = json.load(f)
    rows, dim, k = params["filas"], params["dimension"], params["k"]
    count, radius = params["consultas"], params["radio"]
    lists, probes, categories = params["listas"], params["sondeos"], params["categorias"]
    queries = [literal(q) for q in records(f"{data}/{prefix}-consultas.fvecs", count)]
    table = prefix
    nearest = (f"SELECT id, v {operator} %(q)s::vector AS dist FROM {table} {{}} "
               f"ORDER BY v {operator} %(q)s::vector LIMIT {k}")
    with conn.cursor() as cur:
        cur.execute("CREATE EXTENSION IF NOT EXISTS vector")
        cur.execute(f"DROP TABLE IF EXISTS {table}")
        cur.execute(f"CREATE TABLE {table} (id bigint PRIMARY KEY, cat bigint NOT NULL, v vector({dim}) NOT NULL)")
        cur.execute("SELECT version(), (SELECT extversion FROM pg_extension WHERE extname = 'vector')")
        version, extension = cur.fetchone()
    start = time.perf_counter()
    copy_rows(conn, f"{data}/{prefix}-base.fvecs", rows, table, categories)
    with conn.cursor() as cur:
        cur.execute(f"CREATE INDEX {table}_cat ON {table} (cat)")
        cur.execute(f"VACUUM ANALYZE {table}")
        cur.execute("SET max_parallel_workers_per_gather = 0")
        cur.execute("RESET ivfflat.probes")
        cur.execute("RESET ivfflat.iterative_scan")
    load = time.perf_counter() - start
    # Without the vector index, the exact query and the threshold can only be answered exactly; the truth of the
    # approximate query's recall, too.
    exact = timed_queries(conn, nearest.format("WHERE cat = %(cat)s"),
                          lambda i: {"q": queries[i], "cat": i % categories}, count)
    threshold = timed_queries(
        conn, f"SELECT id, v {operator} %(q)s::vector AS dist FROM {table} WHERE v {operator} %(q)s::vector < %(r)s",
        lambda i: {"q": queries[i], "r": radius}, count)
    with conn.cursor() as cur:
        truth = []
        for q in queries:
            cur.execute(nearest.format(""), {"q": q})
            truth.append([r[0] for r in cur.fetchall()])
        cur.execute("SET maintenance_work_mem = '2GB'")
        start = time.perf_counter()
        cur.execute(f"CREATE INDEX {table}_v ON {table} USING ivfflat (v {opclass}) WITH (lists = {lists})")
        build = time.perf_counter() - start
        cur.execute(f"VACUUM ANALYZE {table}")
        cur.execute(f"SET ivfflat.probes = {probes}")
        cur.execute("SET ivfflat.iterative_scan = relaxed_order")
    approximate = timed_queries(conn, nearest.format(""), lambda i: {"q": queries[i]}, count, truth, k)
    with conn.cursor() as cur:
        cur.execute(f"EXPLAIN (COSTS OFF) {nearest.format('')}", {"q": queries[0]})
        uses_index = any(f"{table}_v" in r[0] for r in cur.fetchall())
    return {
        "rows": rows, "dim": dim, "k": k, "count": count, "radius": radius, "lists": lists, "probes": probes,
        "version": version, "extension": extension, "load": load, "build": build, "uses_index": uses_index,
        "exact": exact, "approximate": approximate, "threshold": threshold,
    }


def queries_main(args):
    """The comparison of VQ16 (17.4): W38's, W39's and a distance threshold's queries on the data of `vector_queries`;
    then that of NV8: W40's, W41's and a cosine distance threshold's on its cosine data."""
    lines = []

    def say(text):
        print(text, flush=True)
        lines.append(text)

    def section(title, approximate_name, r, names):
        k = r["k"]
        say(f"## PostgreSQL con pgvector, {title} ({r['rows']} filas de {r['dim']} dimensiones)\n")
        say(f"- PostgreSQL: {r['version'].split(',')[0]}; pgvector {r['extension']}.")
        say(f"- Un hilo (`max_parallel_workers_per_gather = 0`); una pasada previa y {r['count']} medidas por consulta.")
        say(f"- Carga (COPY binario, índice de `cat`): {r['load']:.1f} s; IVFFlat de {r['lists']} listas: "
            f"{r['build']:.1f} s; {r['probes']} sondeos, `ivfflat.iterative_scan = relaxed_order`; "
            f"{approximate_name} usa el índice: {'sí' if r['uses_index'] else 'no'}.\n")
        say(f"| Consulta | Filas por consulta | recall@{k} | p50 ms | p95 ms |\n|---|---|---|---|---|")
        for name, key in zip(names, ["exact", "approximate", "threshold"]):
            per_query, recall, p50, p95 = r[key]
            shown = "exacto" if recall is None else f"{recall:.4f}"
            say(f"| {name} | {per_query:.1f} | {shown} | {p50:.2f} | {p95:.2f} |")

    # No prepared statements, as in the comparison of VI15.
    with psycopg.connect(args.dsn, autocommit=True, prepare_threshold=None) as conn:
        l2 = compare_queries(conn, args.data, "vecinos", "<->", "vector_l2_ops")
        cosine = compare_queries(conn, args.data, "coseno", "<=>", "vector_cosine_ops")
    k = l2["k"]
    section("consultas de 17.4", "W39", l2, [
        f"W38: exacta, k = {k}, `cat = v`",
        f"W39: IVFFlat, k = {k}, sin filtro",
        f"Umbral: distancia `l2` < {l2['radius']}",
    ])
    say("")
    k = cosine["k"]
    section("consultas de coseno", "W41", cosine, [
        f"W40: exacta con coseno, k = {k}, `cat = v`",
        f"W41: IVFFlat con coseno, k = {k}, sin filtro",
        f"Umbral: distancia `cosine` < {cosine['radius']}",
    ])
    with open(args.report, "a", encoding="utf-8") as out:
        out.write("\n".join(lines) + "\n\n")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("data")
    parser.add_argument("report")
    parser.add_argument("--filas", type=int, default=None)
    parser.add_argument("--sondeos", default="20,30,40,50,60,80")
    parser.add_argument("--solo-filtros", action="store_true")
    parser.add_argument("--consultas", action="store_true")
    parser.add_argument("--dsn", default="host=127.0.0.1 port=55432 user=postgres password=bench dbname=postgres")
    args = parser.parse_args()
    if args.consultas:
        return queries_main(args)
    probes = [int(p) for p in args.sondeos.split(",")]
    base, query_file = f"{args.data}/cohere-base.fvecs", f"{args.data}/cohere-query.fvecs"
    queries = list(records(query_file))
    rows = args.filas or 1_000_000
    expected = read_truth(f"{args.data}/cohere-l2-{rows}-exact.ivecs")
    lines = []

    def say(text):
        print(text, flush=True)
        lines.append(text)

    # No prepared statements: each search is planned with its own vector, as the plans recorded below are. A prepared
    # statement goes to a generic plan after five runs, which may not use the vector index.
    with psycopg.connect(args.dsn, autocommit=True, prepare_threshold=None) as conn:
        with conn.cursor() as cur:
            cur.execute("CREATE EXTENSION IF NOT EXISTS vector")
            cur.execute("DROP TABLE IF EXISTS docs")
            cur.execute("CREATE TABLE docs (id bigint PRIMARY KEY, cat bigint NOT NULL, v vector(768))")
            cur.execute("SELECT version(), (SELECT extversion FROM pg_extension WHERE extname = 'vector')")
            version, extension = cur.fetchone()
        conn.commit()
        start = time.perf_counter()
        copy_rows(conn, base, rows)
        load = time.perf_counter() - start
        with conn.cursor() as cur:
            cur.execute("SET max_parallel_workers_per_gather = 0")
            cur.execute("VACUUM ANALYZE docs")
        without = timed_inserts(conn, queries, 10_000_000)
        with conn.cursor() as cur:
            cur.execute("SET maintenance_work_mem = '8GB'")
            start = time.perf_counter()
            cur.execute("CREATE INDEX near ON docs USING ivfflat (v vector_l2_ops) WITH (lists = 1000)")
            conn.commit()
            build = time.perf_counter() - start
        with_index = timed_inserts(conn, queries, 10_000_000)
        with conn.cursor() as cur:
            cur.execute("VACUUM ANALYZE docs")
            cur.execute("SET max_parallel_workers_per_gather = 0")
            cur.execute("SET ivfflat.iterative_scan = relaxed_order")
            times = []
            for _ in range(1000):
                start = time.perf_counter()
                cur.execute("SELECT 1")
                cur.fetchone()
                times.append(time.perf_counter() - start)
        say(f"## PostgreSQL con pgvector ({rows} filas de 768 dimensiones)\n")
        say(f"- PostgreSQL: {version.split(',')[0]}; pgvector {extension}.")
        say("- Un hilo (`max_parallel_workers_per_gather = 0`), `ivfflat.iterative_scan = relaxed_order`, IVFFlat de 1000 listas.\n")
        say("| Medida | Valor |\n|---|---|")
        say(f"| Carga (COPY binario) | {load:.1f} s |")
        say(f"| Crear el índice IVFFlat | {build:.1f} s |")
        say(f"| Insertar una fila sin el índice (p50 / p95) | {without[0]:.3f} / {without[1]:.3f} ms |")
        say(f"| Insertar una fila con el índice (p50 / p95) | {with_index[0]:.3f} / {with_index[1]:.3f} ms |")
        say(f"| Razón del p95, con / sin | {with_index[1] / without[1]:.3f} |")
        say(f"| `SELECT 1` (p50 / p95) | {percentile(times, 50):.3f} / {percentile(times, 95):.3f} ms |\n")
        if not args.solo_filtros:
            say(f"### Sin filtro ({QUERIES} consultas, k = 10)\n")
            say("| Sondeos | recall@10 | p50 ms | p95 ms |\n|---|---|---|---|")
            for p in probes:
                recall, p50, p95 = search(conn, queries, QUERIES, "", p, expected)
                say(f"| {p} | {recall:.4f} | {p50:.2f} | {p95:.2f} |")
        truths = {}
        plans = []
        for forced in (False, True):
            # Without a sequential scan, PostgreSQL can still read the primary key's index and sort; without a sort, only
            # the vector index gives the order.
            mode = "IVFFlat forzado (`enable_seqscan = off`, `enable_sort = off`)" if forced else "el plan que elige PostgreSQL"
            say(f"\n### Con filtro ({FILTERED_QUERIES} consultas, k = 10, {mode})\n")
            say("| Filtro | Sondeos | recall@10 | p50 ms | p95 ms |\n|---|---|---|---|---|")
            with conn.cursor() as cur:
                cur.execute(f"SET enable_seqscan = {'off' if forced else 'on'}")
                cur.execute(f"SET enable_sort = {'off' if forced else 'on'}")
            for label, where in [("cat = 7", "WHERE cat = 7"), ("cat < 50", "WHERE cat < 50")]:
                if where not in truths:
                    truths[where] = exact_truth(conn, queries, FILTERED_QUERIES, where)
                for p in probes:
                    recall, p50, p95 = search(conn, queries, FILTERED_QUERIES, where, p, truths[where])
                    say(f"| {label} | {p} | {recall:.4f} | {p50:.2f} | {p95:.2f} |")
                plans.append((label, mode, plan(conn, queries[0], where, probes[0])))
            with conn.cursor() as cur:
                cur.execute("RESET enable_seqscan")
                cur.execute("RESET enable_sort")
        say(f"\n### Planes con filtro (primera consulta, {probes[0]} sondeos)\n")
        for label, mode, lines_of_plan in plans:
            say(f"`{label}`, {mode}:\n\n```text\n" + "\n".join(lines_of_plan) + "\n```\n")
    with open(args.report, "a", encoding="utf-8") as out:
        out.write("\n".join(lines) + "\n\n")


if __name__ == "__main__":
    sys.exit(main())
