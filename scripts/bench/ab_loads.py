"""A/B of single bench loads between two builds of `krummi-bench` (N11 of the tables PRD: a round of every load before
and after a change, then 10 to 20 rounds of the affected loads and of those more than 3 % apart). Each load runs in a
process of its own through the worker protocol (`KRUMMI_BENCH_ROLE=worker`, `crates/krummi-bench/src/protocol.rs`),
Krummi only, at the full scale; the versions alternate which goes first in each round. A load starts from the base
store, from nothing, or from the last store of the load it follows (`Load::start` in `workload.rs`). Each run keeps the
median ns/op of the measured repetitions 1 to 3; the report gives, per load, the median over the rounds of each version
and their ratio in op/s (above 1, the second version is faster).

A process measures more than its own load in four cases (`Load::process`): W12's measures W13, W36's W37, W38's W39
and W40's W41, so asking for any of them runs the first and reports both. A build that does not have a load (a base before the
loads it adds, such as W38 and W39 before 17.4) refuses it with `carga no válida`: that version's column says so for
that load, and the other loads go on.

Usage: python3 ab_loads.py <work folder> <base krummi-bench> <branch krummi-bench> <rounds> <report> [W1 W2 ...]
"""

import os
import shutil
import statistics
import subprocess
import sys
import time

# The loads measured in another load's process (`Load::process` in `workload.rs`), by that process's load.
MEASURED_IN = {"W13": "W12", "W37": "W36", "W39": "W38", "W41": "W40"}
LOADS = [f"W{i}" for i in range(1, 42) if f"W{i}" not in MEASURED_IN]
# The load each one starts from (`Load::start` in `workload.rs`): W33 and W34 in W23's store, W35 in W30's (CU22).
AFTER = {"W18": "W17", "W20": "W19", "W22": "W21", "W26": "W23", "W27": "W23", "W28": "W23", "W29": "W23",
         "W31": "W30", "W32": "W30", "W33": "W23", "W34": "W23", "W35": "W30"}
# The JSON path loads (TJ20) and the nearest neighbour loads (VQ16) build their own tables from nothing.
EMPTY = {"W1", "W2", "W3", "W17", "W19", "W21", "W23", "W24", "W25", "W30", "W36", "W38", "W40"}
# What a build says of a load it does not have (`worker.rs`).
UNKNOWN_LOAD = "carga no válida"


def worker(binary, *args):
    env = dict(os.environ, KRUMMI_BENCH_ROLE="worker")
    # The worker writes UTF-8; without `encoding`, Windows would decode it with its ANSI code page.
    done = subprocess.run([binary, *args], capture_output=True, encoding="utf-8", errors="replace", env=env)
    if done.returncode != 0:
        raise RuntimeError(f"{binary} {' '.join(args)}: {done.stderr.strip()}")
    return done.stdout.splitlines()


def last_rep(store):
    reps = [d for d in os.listdir(store) if d.startswith("rep-")]
    return os.path.join(store, max(reps, key=lambda d: int(d[4:])))


def needed(loads):
    """The loads whose order needs the loads they follow: each load's predecessor runs first."""
    out = []
    for load in loads:
        before = AFTER.get(load)
        if before and before not in out:
            out.append(before)
        if load not in out:
            out.append(load)
    return out


def run_round(binary, folder, loads):
    """ns/op of each load: the median of repetitions 1 to 3; a load the build does not have is left out."""
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(folder)
    base = os.path.join(folder, "base")
    worker(binary, "prepare", "krummi", "full", base)
    results = {}
    for load in needed(loads):
        store = os.path.join(folder, load)
        args = ["run", "krummi", load, "full", store]
        if load in AFTER:
            args.append(last_rep(os.path.join(folder, AFTER[load])))
        elif load not in EMPTY:
            args.append(base)
        try:
            lines = worker(binary, *args)
        except RuntimeError as error:
            if UNKNOWN_LOAD not in str(error):
                raise
            print(f"{binary} no tiene la carga {load}", flush=True)
            lines = []
        for line in lines:
            parts = line.split()
            if parts[:1] == ["rep"] and int(parts[1]) >= 1:
                results.setdefault(parts[2], []).append(int(parts[4]) / int(parts[3]))
        # A store nothing later starts from goes, so the disk holds few at once.
        if load not in AFTER.values():
            shutil.rmtree(store, ignore_errors=True)
    shutil.rmtree(folder, ignore_errors=True)
    return {load: statistics.median(values) for load, values in results.items()}


def main():
    work, base_bin, branch_bin, rounds, report = sys.argv[1:6]
    loads = list(dict.fromkeys(MEASURED_IN.get(load, load) for load in sys.argv[6:])) or LOADS
    shown = loads + [measured for measured, process in MEASURED_IN.items() if process in loads]
    runs = {"base": [], "rama": []}
    started = time.strftime("%Y-%m-%d %H:%M:%S %Z")
    for r in range(int(rounds)):
        order = [("base", base_bin), ("rama", branch_bin)]
        if r % 2:
            order.reverse()
        for name, binary in order:
            runs[name].append(run_round(binary, os.path.join(work, f"{name}-{r}"), loads))
            print(f"ronda {r + 1} {name} hecha", flush=True)
    lines = [
        f"## A/B de una sola carga ({rounds} rondas, {started} a {time.strftime('%H:%M:%S %Z')})\n",
        "| Carga | base ns/op | rama ns/op | op/s rama / base | Rondas de la rama más lentas |",
        "|---|---|---|---|---|",
    ]
    for load in sorted(shown, key=lambda l: int(l[1:])):
        base = [run[load] for run in runs["base"] if load in run]
        branch = [run[load] for run in runs["rama"] if load in run]
        if not base and not branch:
            continue
        if not base or not branch:
            # Only one build has the load: its median, and no ratio.
            b = f"{statistics.median(base):,.1f}" if base else "no la tiene"
            n = f"{statistics.median(branch):,.1f}" if branch else "no la tiene"
            lines.append(f"| {load} | {b} | {n} | — | — |")
            continue
        b, n = statistics.median(base), statistics.median(branch)
        slower = sum(1 for x in branch if x > max(base))
        lines.append(f"| {load} | {b:,.1f} | {n:,.1f} | {b / n:.3f} | {slower} de {len(branch)} |")
    with open(report, "a", encoding="utf-8") as out:
        out.write("\n".join(lines) + "\n\n")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
