"""Checks an ODD execution document against the PRD it implements, before the first code commit.

Run from anywhere with ``python -I scripts/docs/coverage_gate.py <execution document> [--prd <PRD>]``.

The PRD is the first ``*.prd.md`` named before the document's first ``##`` heading, as a Markdown link (relative to
the document) or a code path (relative to the repository root), unless ``--prd`` names it. Its criteria are the
numbered items ``N. **<ID>** — …`` of its ``## Criterios de aceptación`` section, with IDs such as ``AC-TJ1`` or
``AC1``. The document's specs are the items ``- **S<n>…`` of its ``## Specs`` section, each with its
indented lines; its tasks are the rows of its ``## Tasks`` table whose first cell is ``T<n>``, and the second cell
lists the specs a task covers. Citations may be ranges: ``AC-Y1–AC-Y7`` (en dash, spaced or not), ``AC-Y1-AC-Y7``,
``AC-Y1 to AC-Y7``, ``AC-Y1 a AC-Y7``, ``S1–S3``; never an em dash or a spaced hyphen, which separate clauses.

Findings, each on its own line in stderr, exit with 1:

- GAP: a criterion of the PRD that no spec cites, or a spec that no task cites.
- DRIFT: a spec citing no criterion (process work, such as checks, reviews or the close, goes in a task whose specs
  cell is ``—``, not in a spec) or one the PRD does not mention (an inherited criterion the PRD mentions is fine), a
  task citing a spec that does not exist, a task citing no spec, a range whose ends do not match, or an exclusion of a
  criterion the PRD does not define or a spec cites.

A criterion left out on purpose is excluded with a line ``Not covered: <criteria> — <reason>`` anywhere in the
document; the reason is required. With no finding the script prints the counts and the exclusions, for the closing
report, and exits with 0. Both files are UTF-8, with or without a byte order mark.
"""

import argparse
import os
import re
import sys
from pathlib import Path

# python -I leaves the script's own folder out of sys.path; review_patterns.py lives there.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from review_patterns import Unreadable, read_text, use_utf8_output  # noqa: E402

CRITERION = r'AC(?:-[A-Z]+)?\d+'
SPEC = r'S\d+'
# An en dash, spaced or not, a bare hyphen, or a word. Never an em dash or a spaced hyphen, which separate clauses:
# a missed range shows as a gap, a false one would hide a real gap.
RANGE_SEPARATOR = r'(?:\s*–\s*|-|\s+(?:to|a)\s+)'
ROOT = Path(__file__).resolve().parents[2]
# A Markdown link, relative to the document, or a code path, relative to the repository root.
PRD_REFERENCE = re.compile(r'\]\((?P<link>[^)\s]+?\.prd\.md)(?:#[^)]*)?\)|`(?P<path>[^`\s]+?\.prd\.md)`')
CRITERION_ITEM = re.compile(rf'^\d+\.\s+\*\*({CRITERION})\*\*')
SPEC_ITEM = re.compile(rf'^[-*]\s+\*\*({SPEC})\b')
TASK_ROW = re.compile(r'^\|\s*(T\d+[A-Za-z]*)\s*\|([^|]*)\|')
NOT_COVERED = re.compile(r'^\s*(?:[-*]\s+)?Not covered:(.*)$')
PROCESS_TASK = '—'


class Problem(Exception):
    """A document the gate cannot read as an execution document or a PRD; the message names the file."""


def citations(text, id_pattern):
    """Yields ``(ids, bad_range)`` per citation in ``text``: one ID, the IDs of a range, or a range that is not
    valid, with no IDs."""
    pattern = re.compile(rf'\b(?P<a>{id_pattern})(?:{RANGE_SEPARATOR}(?P<b>{id_pattern}))?\b')
    for match in pattern.finditer(text):
        first, last = match['a'], match['b']
        if last is None:
            yield [first], None
            continue
        prefix, start = re.fullmatch(r'(.*?)(\d+)', first).groups()
        other, end = re.fullmatch(r'(.*?)(\d+)', last).groups()
        if prefix != other or int(start) > int(end):
            yield [], f'{first}–{last}'
        else:
            yield [f'{prefix}{n}' for n in range(int(start), int(end) + 1)], None


def cited(text, id_pattern):
    """``(ids, bad_ranges)``: the IDs ``text`` cites, ranges expanded, in order and without repeats, and the ranges
    that are not valid. One parse gives both, so no caller can drop the diagnostics."""
    found = list(citations(text, id_pattern))
    return list(dict.fromkeys(i for ids, _ in found for i in ids)), [bad for _, bad in found if bad]


def section(lines, path, heading):
    """The lines under ``## heading`` up to the next ``##`` heading."""
    try:
        start = lines.index(f'## {heading}')
    except ValueError:
        raise Problem(f'{path}: no tiene la sección «## {heading}».') from None
    end = next((i for i in range(start + 1, len(lines)) if lines[i].startswith('## ')), len(lines))
    return lines[start + 1:end]


def unique(items, path, what):
    """``items`` as a dict by ID, failing on the first ID defined more than once."""
    result = {}
    for key, value in items:
        if key in result:
            count = sum(1 for k, _ in items if k == key)
            raise Problem(f'{path}: {what.format(key)} {count} veces.')
        result[key] = value
    return result


def read(path):
    if not path.is_file():
        raise Problem(f'{path}: no existe.')
    return read_text(path).replace('\r\n', '\n').split('\n')


def find_prd(doc, lines):
    header = lines[:next((i for i, line in enumerate(lines) if line.startswith('## ')), len(lines))]
    match = PRD_REFERENCE.search('\n'.join(header))
    if not match:
        raise Problem(f'{doc}: no enlaza ningún PRD (*.prd.md) antes de su primer «##»; usa --prd.')
    base = doc.parent if match['link'] else ROOT
    return Path(os.path.normpath(base / (match['link'] or match['path'])))


def criteria(prd):
    """The criteria the PRD defines, in order, and every criterion ID it mentions anywhere."""
    lines = read(prd)
    items = [(m[1], None) for line in section(lines, prd, 'Criterios de aceptación')
             if (m := CRITERION_ITEM.match(line))]
    if not items:
        raise Problem(f'{prd}: su sección de criterios no define ninguno.')
    defined = list(unique(items, prd, 'el criterio {} está definido'))
    return defined, set(cited('\n'.join(lines), CRITERION)[0])


def specs(doc, lines):
    """Each spec's ID and text: its item line and the indented lines after it, without exclusion lines."""
    items, current = [], None
    for line in section(lines, doc, 'Specs'):
        if match := SPEC_ITEM.match(line):
            current = [line]
            items.append((match[1], current))
        elif current is not None and line and not line[0].isspace():
            current = None
        elif current is not None and not NOT_COVERED.match(line):
            current.append(line)
    if not items:
        raise Problem(f'{doc}: su sección «## Specs» no define ninguna spec.')
    return {spec: '\n'.join(text) for spec, text in unique(items, doc, 'la spec {} está definida').items()}


def tasks(doc, lines):
    """Each task's ID and the text of its specs cell."""
    items = [(m[1], m[2].strip()) for line in section(lines, doc, 'Tasks') if (m := TASK_ROW.match(line))]
    return unique(items, doc, 'la tarea {} está definida')


def exclusions(doc, lines):
    """The ``Not covered`` lines as ``(criteria, reason, bad_ranges)``, in document order."""
    result = []
    for line in lines:
        if not (match := NOT_COVERED.match(line)):
            continue
        named, separator, reason = match[1].partition('—')
        if not separator or not reason.strip():
            raise Problem(f'{doc}: «{line.strip()}»: falta el motivo tras «—».')
        ids, bad_ranges = cited(named, CRITERION)
        if not ids and not bad_ranges:
            raise Problem(f'{doc}: «{line.strip()}»: no nombra ningún criterio.')
        result.append((ids, reason.strip(), bad_ranges))
    return result


def check(doc, prd=None):
    """Returns the findings of ``doc`` against its PRD and, when there are none, the lines to print."""
    lines = read(doc)
    prd = prd or find_prd(doc, lines)
    defined, mentioned = criteria(prd)
    spec_texts = specs(doc, lines)
    task_cells = tasks(doc, lines)
    excluded = exclusions(doc, lines)

    spec_citations = {spec: cited(text, CRITERION) for spec, text in spec_texts.items()}
    by_spec = {spec: ids for spec, (ids, _) in spec_citations.items()}
    citing = {}
    for spec, ids in by_spec.items():
        for criterion in ids:
            citing.setdefault(criterion, spec)
    excluded_ids = {i for ids, _, _ in excluded for i in ids}
    task_citations = {task: cited(cell, SPEC) for task, cell in task_cells.items()}
    covered_specs = {spec for ids, _ in task_citations.values() for spec in ids}

    findings = [f'GAP: ninguna spec cita el criterio {c} del PRD.' for c in defined
                if c not in citing and c not in excluded_ids]
    findings += [f'GAP: ninguna tarea cita la spec {s}.' for s in spec_texts if s not in covered_specs]
    for spec, (ids, bad_ranges) in spec_citations.items():
        findings += [f'DRIFT: la spec {spec} cita el rango no válido {bad}.' for bad in bad_ranges]
        if not ids and not bad_ranges:
            findings.append(f'DRIFT: la spec {spec} no cita ningún criterio del PRD.')
        findings += [f'DRIFT: la spec {spec} cita el criterio {c}, que el PRD no tiene.'
                     for c in ids if c not in mentioned]
    for task, (ids, bad_ranges) in task_citations.items():
        findings += [f'DRIFT: la tarea {task} cita el rango no válido {bad}.' for bad in bad_ranges]
        if not ids and not bad_ranges and task_cells[task] != PROCESS_TASK:
            findings.append(f'DRIFT: la tarea {task} no cita ninguna spec.')
        findings += [f'DRIFT: la tarea {task} cita la spec {s}, que no existe.' for s in ids if s not in spec_texts]
    for ids, _, bad_ranges in excluded:
        findings += [f'DRIFT: «Not covered» cita el rango no válido {bad}.' for bad in bad_ranges]
        for criterion in ids:
            if criterion not in defined:
                findings.append(f'DRIFT: «Not covered» excluye el criterio {criterion}, que el PRD no define.')
            elif criterion in citing:
                findings.append(f'DRIFT: «Not covered» excluye el criterio {criterion}, '
                                f'que cita la spec {citing[criterion]}.')
    if findings:
        return findings, []
    report = [f'Cobertura completa (criterios: {len(defined)}, specs: {len(spec_texts)}, tareas: {len(task_cells)}).']
    report += [f'Excluido {c}: {reason}' for ids, reason, _ in excluded for c in ids]
    return [], report


def main(argv):
    use_utf8_output()
    parser = argparse.ArgumentParser(description='Cobertura de un PRD por un documento de ejecución de ODD.')
    parser.add_argument('document', type=Path, help='el documento de ejecución, odd/tasks/<feature>.md')
    parser.add_argument('--prd', type=Path, help='el PRD, cuando la cabecera del documento no lo nombra')
    args = parser.parse_args(argv)
    try:
        findings, report = check(args.document, args.prd)
    except (Problem, Unreadable) as error:
        findings, report = [str(error)], []
    if findings:
        print('\n'.join(findings), file=sys.stderr)
        return 1
    print('\n'.join(report))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
