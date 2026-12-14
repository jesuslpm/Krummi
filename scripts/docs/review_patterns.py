"""Finds the review findings that repeat across features, so they can become written rules.

The catalog, ``docs/methodology/review-findings.tsv``, holds one review finding per row (Codex and RDD), tagged
with a general ``pattern``. The rules, ``docs/methodology/review-rules.md``, name the patterns each rule covers
on a ``- Patterns: `a`, `b``` line under the rule's ``RR<n>`` heading, which may wrap onto indented lines.

Commands, run from anywhere with ``python -I scripts/docs/review_patterns.py <command> [options]``:

- ``check``: validates the catalog (header, columns, allowed values, kebab-case patterns, residual patterns of
  their row's area, unique refs) and exits with 1 naming each bad line. Both files are UTF-8, with or without a
  byte order mark; another encoding fails naming the line of its first bad byte.
- ``report [--threshold N] [--feature F]``: prints a Markdown table of the patterns found in at least N distinct
  features (default 3), with their feature and finding counts and the rule that covers each one (``—`` for
  none). With ``--feature``, only the repeated patterns that feature has, which is what a closing report needs;
  a feature with no finding in the catalog, such as a misspelt slug, fails.
  Residual patterns (``misc-<area>``, a finding that fits no specific pattern) and findings whose disposition is
  ``dismissed`` do not count: neither is a mistake a rule could prevent.

``--catalog`` and ``--rules`` override the default paths.
"""

import argparse
import csv
import io
import re
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CATALOG = ROOT / 'docs' / 'methodology' / 'review-findings.tsv'
RULES = ROOT / 'docs' / 'methodology' / 'review-rules.md'

COLUMNS = ['feature', 'source', 'ref', 'date', 'severity', 'area', 'pattern', 'disposition', 'summary']
ALLOWED = {
    'source': {'codex-code', 'codex-prd', 'rdd'},
    'severity': {'critical', 'high', 'medium', 'low', 'blocker', 'warning', 'suggestion', 'unknown'},
    'area': {'correctness', 'concurrency', 'durability', 'errors', 'resources', 'performance', 'tests',
             'spec-conformance', 'prd-clarity', 'docs', 'cli', 'tooling', 'security', 'api', 'other'},
    'disposition': {'fixed', 'dismissed', 'pending', 'accepted', 'other', 'unknown'},
}
PATTERN = re.compile(r'[a-z0-9]+(-[a-z0-9]+)+')
RESIDUAL = 'misc-'
BOM = b'\xef\xbb\xbf'
HEADING = re.compile(r'^#+\s')
RULE_HEADING = re.compile(r'^#+\s+(RR\d+)\b')
PATTERNS_LINE = re.compile(r'^\s*-\s*Patterns:(.*)$')
CONTINUATION = re.compile(r'^\s+(?![-*]\s)\S')


class Unreadable(Exception):
    """A file that is not UTF-8; the message names the file and the line of its first bad byte."""


def read_text(path):
    """Returns a UTF-8 file's text without its byte order mark, if any (Windows editors add one)."""
    # Strip the mark before decoding, so the error offset and the line count share one buffer.
    data = path.read_bytes().removeprefix(BOM)
    try:
        return data.decode('utf-8')
    except UnicodeDecodeError as error:
        line = data.count(b'\n', 0, error.start) + 1
        raise Unreadable(f'{path}: línea {line}: no está en UTF-8.') from None


def load(catalog):
    """Returns the catalog rows as dicts, and the errors found, one message per bad line."""
    if not catalog.is_file():
        return [], [f'{catalog}: el catálogo no existe.']
    text = io.StringIO(read_text(catalog), newline='')
    lines = list(csv.reader(text, delimiter='\t', quoting=csv.QUOTE_NONE))
    if not lines or lines[0] != COLUMNS:
        return [], [f'{catalog}: línea 1: la cabecera debe ser: ' + '\t'.join(COLUMNS)]
    rows, errors, seen = [], [], {}
    for number, fields in enumerate(lines[1:], start=2):
        if not any(fields):
            continue
        if len(fields) != len(COLUMNS):
            errors.append(f'línea {number}: tiene {len(fields)} columnas y deben ser {len(COLUMNS)}.')
            continue
        entry = dict(zip(COLUMNS, fields))
        for column, allowed in ALLOWED.items():
            if entry[column] not in allowed:
                errors.append(f'línea {number}: {column} «{entry[column]}» no es válido.')
        if not PATTERN.fullmatch(entry['pattern']):
            errors.append(f'línea {number}: pattern «{entry["pattern"]}» debe ser kebab-case de dos o más palabras.')
        elif entry['pattern'].startswith(RESIDUAL) and entry['pattern'] != RESIDUAL + entry['area']:
            errors.append(f'línea {number}: pattern «{entry["pattern"]}» residual debe ser '
                          f'«{RESIDUAL}{entry["area"]}», el de su area.')
        if entry['ref'] in seen:
            errors.append(f'línea {number}: ref repetida «{entry["ref"]}» (ya está en la línea {seen[entry["ref"]]}).')
        else:
            seen[entry['ref']] = number
        rows.append(entry)
    return rows, errors


def rules_by_pattern(rules):
    """Maps each pattern to the rule IDs whose ``- Patterns:`` line names it."""
    covered = defaultdict(list)
    if not rules.is_file():
        return covered
    rule, listing = None, False
    for line in read_text(rules).splitlines():
        if HEADING.match(line):
            heading = RULE_HEADING.match(line)
            rule, listing = heading.group(1) if heading else None, False
            continue
        listed = PATTERNS_LINE.match(line)
        if listed:
            listing, text = rule is not None, listed.group(1)
        elif listing and CONTINUATION.match(line):
            text = line
        else:
            listing = False
            continue
        if listing:
            for pattern in re.findall(r'`([^`]+)`', text):
                if rule not in covered[pattern]:
                    covered[pattern].append(rule)
    return covered


def report(rows, covered, threshold, feature=None):
    features, findings = defaultdict(set), defaultdict(int)
    for entry in rows:
        if entry['pattern'].startswith(RESIDUAL) or entry['disposition'] == 'dismissed':
            continue
        features[entry['pattern']].add(entry['feature'])
        findings[entry['pattern']] += 1
    repeated = [p for p in features if len(features[p]) >= threshold and (feature is None or feature in features[p])]
    if not repeated:
        scope = f' de la feature {feature}' if feature else ''
        return f'Ningún patrón{scope} aparece en {threshold} o más features.'
    repeated.sort(key=lambda p: (-len(features[p]), -findings[p], p))
    table = ['| Patrón | Features | Hallazgos | Regla |', '|---|---:|---:|---|']
    for p in repeated:
        table.append(f'| `{p}` | {len(features[p])} | {findings[p]} | {", ".join(covered.get(p, [])) or "—"} |')
    return '\n'.join(table)


def positive(text):
    try:
        value = int(text)
    except ValueError:
        value = 0
    if value < 1:
        raise argparse.ArgumentTypeError(f'«{text}» debe ser un entero mayor que 0')
    return value


def use_utf8_output():
    """Writes stdout and stderr as UTF-8, where a pipe or the console's code page would mangle Spanish (Windows)."""
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, 'reconfigure'):
            stream.reconfigure(encoding='utf-8')


def main(argv):
    use_utf8_output()
    parser = argparse.ArgumentParser(description='Repeated review findings and the rules that cover them.')
    parser.add_argument('command', choices=['check', 'report'])
    parser.add_argument('--catalog', type=Path, default=CATALOG)
    parser.add_argument('--rules', type=Path, default=RULES)
    parser.add_argument('--threshold', type=positive, default=3)
    parser.add_argument('--feature')
    args = parser.parse_args(argv)
    try:
        rows, errors = load(args.catalog)
        covered = rules_by_pattern(args.rules) if args.command == 'report' and not errors else None
    except Unreadable as error:
        errors = [str(error)]
    if errors:
        print('\n'.join(errors), file=sys.stderr)
        return 1
    if args.command == 'check':
        print(f'Catálogo válido: {len(rows)} hallazgos.')
        return 0
    if args.feature is not None and all(entry['feature'] != args.feature for entry in rows):
        print(f'La feature «{args.feature}» no tiene ningún hallazgo en el catálogo.', file=sys.stderr)
        return 1
    print(report(rows, covered, args.threshold, args.feature))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
