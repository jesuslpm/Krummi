"""The A/B of NV9 (vector kernels PRD): the comparison example `vector_queries` built with each instruction cap, run in
alternating rounds on the same machine, and the median over the rounds of each round's ratio of p50s.

Usage: python3 scripts/bench/instruction_ab.py <work folder> <results folder> [rounds] [caps] [example arguments]

`caps` is a comma-separated list, `sse2,avx2,avx512` by default, from the lowest cap to the highest. Every pair of
caps gives a ratio: p50 with the lower cap over p50 with the higher, so above 1 means the higher cap is faster; the
first pair is the one NV9 sets a target for. Each cap builds in its own
target folder (`target/cap-<cap>`). Any further arguments go to the example after its folder, such as
`--reducida` for its reduced data. The caps run in their order in the odd rounds and in the reverse order in the even
ones, so that each pair runs in alternating order, as NV9 asks; each in a fresh folder of the work folder that is
deleted after it, and its standard output is kept as `<results>/r<r>-<cap>.txt`. The summary,
`<results>/instruction-ab.md` and standard output, gives per query each cap's median p50 and, per pair, the median
over the rounds of that round's ratio. The example's own lines say which instruction set each build used.
"""

import re
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

ROW = re.compile(r"^\| (?P<query>[^|]+?) \| [^|]+ \| [^|]+ \| (?P<p50>[0-9.]+) \| [0-9.]+ \|$")
SET = re.compile(r"^- Instrucciones de las distancias: (\S+)$")


def build(cap):
    target = Path("target") / f"cap-{cap}"
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "-p", "krummi-bench", "--example", "vector_queries",
         "--features", f"krummi/distance-cap-{cap}", "--target-dir", str(target)],
        check=True,
    )
    return target / "release" / "examples" / "vector_queries"


def order(caps, r):
    """The order of the caps in round `r`, from 1: theirs in the odd rounds, the reverse in the even ones."""
    return list(caps) if r % 2 == 1 else list(reversed(caps))


def parse(text):
    p50 = {}
    for line in text.splitlines():
        m = ROW.match(line.strip())
        if m and m["query"] != "Consulta":
            p50[m["query"]] = float(m["p50"])
    chosen = [m[1] for line in text.splitlines() if (m := SET.match(line.strip()))]
    return p50, chosen[0] if chosen else "?"


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    work, results = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    rounds = int(sys.argv[3]) if len(sys.argv) > 3 else 20
    caps = (sys.argv[4] if len(sys.argv) > 4 else "sse2,avx2,avx512").split(",")
    extra = sys.argv[5:]
    if rounds < 1:
        sys.exit("instruction_ab.py: at least one round")
    work.mkdir(parents=True, exist_ok=True)
    results.mkdir(parents=True, exist_ok=True)
    binaries = {cap: build(cap) for cap in caps}
    measured = {cap: [] for cap in caps}
    chosen = {}
    for r in range(1, rounds + 1):
        for cap in order(caps, r):
            folder = work / f"r{r}-{cap}"
            shutil.rmtree(folder, ignore_errors=True)
            out = subprocess.run([str(binaries[cap]), str(folder), *extra], capture_output=True, text=True, encoding="utf-8")
            if out.returncode != 0:
                sys.exit(f"round {r}, cap {cap}: the example failed ({out.returncode}):\n{out.stderr}")
            (results / f"r{r}-{cap}.txt").write_text(out.stdout, encoding="utf-8", newline="\n")
            p50, chosen[cap] = parse(out.stdout)
            if not p50 or (measured[caps[0]] and set(p50) != set(measured[caps[0]][0])):
                sys.exit(f"round {r}, cap {cap}: the example's table has other queries: {sorted(p50)}")
            if min(p50.values()) <= 0:
                sys.exit(f"round {r}, cap {cap}: a p50 of 0 gives no ratio: {p50}")
            measured[cap].append(p50)
            shutil.rmtree(folder, ignore_errors=True)
            print(f"round {r} {cap} ({chosen[cap]}): {p50}", flush=True)
    pairs = [(a, b) for i, a in enumerate(caps) for b in caps[i + 1:]]
    queries = list(measured[caps[0]][0])
    lines = [
        f"## A/B de los topes de instrucciones ({rounds} rondas" + (f", {' '.join(extra)}" if extra else "") + ")",
        "",
        "- Conjunto elegido por cada compilación: " + ", ".join(f"tope {c} → {chosen[c]}" for c in caps),
        "- Razón a / b: mediana, sobre las rondas, de p50 con el tope a / p50 con el tope b en la misma ronda"
        " (más de 1: el tope b es más rápido).",
        "",
        "| Consulta | " + " | ".join(f"p50 {c} (mediana, ms)" for c in caps) + " | "
        + " | ".join(f"{a} / {b}" for a, b in pairs) + " |",
        "|---|" + "---|" * (len(caps) + len(pairs)),
    ]
    for q in queries:
        medians = [statistics.median(m[q] for m in measured[c]) for c in caps]
        ratios = [
            statistics.median(x[q] / y[q] for x, y in zip(measured[a], measured[b]))
            for a, b in pairs
        ]
        lines.append(
            f"| {q} | " + " | ".join(f"{x:.2f}" for x in medians) + " | "
            + " | ".join(f"{x:.2f}" for x in ratios) + " |"
        )
    text = "\n".join(lines) + "\n"
    (results / "instruction-ab.md").write_text(text, encoding="utf-8", newline="\n")
    print(text)


if __name__ == "__main__":
    main()
