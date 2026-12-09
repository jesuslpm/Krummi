"""Tests of review_patterns.py, each on catalog and rules files in a temporary folder.

Run with `python -m unittest discover -s scripts/docs`.
"""

import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import review_patterns  # noqa: E402

HEADER = 'feature\tsource\tref\tdate\tseverity\tarea\tpattern\tdisposition\tsummary'


def row(feature, pattern, ref, area='correctness', source='codex-code', severity='high', disposition='fixed'):
    return '\t'.join([feature, source, ref, '2026-12-01', severity, area, pattern, disposition, 'Something wrong.'])


class Files:
    """A catalog and a rules document in a temporary folder."""

    def __init__(self, rows, rules=''):
        self._dir = tempfile.TemporaryDirectory()
        base = Path(self._dir.name)
        self.catalog = base / 'review-findings.tsv'
        self.catalog.write_text('\n'.join([HEADER, *rows]) + '\n', encoding='utf-8')
        self.rules = base / 'review-rules.md'
        self.rules.write_text(rules, encoding='utf-8')

    def run(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = review_patterns.main([args[0], '--catalog', str(self.catalog), '--rules', str(self.rules),
                                         *args[1:]])
        return code, out.getvalue(), err.getvalue()

    def close(self):
        self._dir.cleanup()


def files(test, rows, rules=''):
    f = Files(rows, rules)
    test.addCleanup(f.close)
    return f


def rules_file(test, rules):
    return files(test, [], rules).rules


THREE_FEATURES = [
    row('a', 'unchecked-overflow', 'docs/reviews/a/x.md#R1'),
    row('a', 'unchecked-overflow', 'docs/reviews/a/x.md#R2'),
    row('b', 'unchecked-overflow', 'docs/reviews/b/x.md#R1'),
    row('c', 'unchecked-overflow', 'docs/reviews/c/x.md#R1'),
    row('a', 'stale-doc-after-change', 'docs/reviews/a/x.md#R3', area='docs'),
    row('b', 'stale-doc-after-change', 'docs/reviews/b/x.md#R2', area='docs'),
]

RULES = """# Review rules

### RR1 — Check integer arithmetic

- Patterns: `unchecked-overflow`, `other-tag`
- Rule: text.

### RR2 — Another

- Patterns: `never-seen`
"""


class CheckTest(unittest.TestCase):
    def test_valid_catalog_passes(self):
        code, out, err = files(self, THREE_FEATURES).run('check')
        self.assertEqual(code, 0)
        self.assertEqual(out.strip(), 'Catálogo válido: 6 hallazgos.')
        self.assertEqual(err, '')

    def test_duplicate_ref_fails_naming_both_lines(self):
        rows = [row('a', 'p-one', 'docs/reviews/a/x.md#R1'), row('b', 'p-one', 'docs/reviews/a/x.md#R1')]
        code, out, err = files(self, rows).run('check')
        self.assertEqual(code, 1)
        self.assertIn('línea 3: ref repetida', err)
        self.assertIn('línea 2', err)

    def test_invalid_fields_fail_with_their_line(self):
        rows = [
            row('a', 'Not-Kebab', 'r1'),
            row('a', 'p-one', 'r2', area='weather'),
            row('a', 'p-one', 'r3', source='gpt'),
            row('a', 'p-one', 'r4', severity='huge'),
            row('a', 'p-one', 'r5', disposition='maybe'),
            'a\tcodex-code\tr6\t2026-12-01',
        ]
        code, _, err = files(self, rows).run('check')
        self.assertEqual(code, 1)
        for line, word in [(2, 'pattern'), (3, 'area'), (4, 'source'), (5, 'severity'), (6, 'disposition'),
                           (7, 'columnas')]:
            self.assertIn(f'línea {line}:', err)
            self.assertIn(word, err)

    def test_residual_pattern_must_name_the_area_of_its_row(self):
        rows = [row('a', 'misc-correctness', 'r1'), row('a', 'misc-tooling', 'r2', area='correctness')]
        code, _, err = files(self, rows).run('check')
        self.assertEqual(code, 1)
        self.assertEqual(err.strip(), 'línea 3: pattern «misc-tooling» residual debe ser «misc-correctness», '
                                      'el de su area.')

    def test_wrong_header_fails(self):
        f = files(self, [])
        f.catalog.write_text('feature\tsource\n', encoding='utf-8')
        code, _, err = f.run('check')
        self.assertEqual(code, 1)
        self.assertIn('cabecera', err)

    def test_missing_catalog_fails(self):
        f = files(self, [])
        f.catalog.unlink()
        code, _, err = f.run('check')
        self.assertEqual(code, 1)
        self.assertIn('no existe', err)

    def test_catalog_saved_with_a_bom_is_valid(self):
        # Notepad and other Windows editors start a UTF-8 file with a byte order mark.
        f = files(self, THREE_FEATURES)
        f.catalog.write_bytes(b'\xef\xbb\xbf' + f.catalog.read_bytes())
        self.assertEqual(f.run('check'), (0, 'Catálogo válido: 6 hallazgos.\n', ''))

    def test_catalog_not_in_utf8_fails_naming_its_line(self):
        f = files(self, THREE_FEATURES[:1])
        f.catalog.write_bytes(f.catalog.read_bytes() + row('b', 'p-one', 'r9').replace('Something', 'Algo está')
                              .encode('cp1252') + b'\n')
        code, out, err = f.run('check')
        self.assertEqual((code, out), (1, ''))
        self.assertEqual(err.strip(), f'{f.catalog}: línea 3: no está en UTF-8.')

    def test_rules_saved_with_a_bom_still_name_their_first_rule(self):
        # The rules start at their RR1 heading (title and blank line dropped), so a BOM left in place by the
        # reader would hide that heading and RR1 would cover nothing.
        f = files(self, THREE_FEATURES, RULES.split('\n', 2)[2])
        f.rules.write_bytes(b'\xef\xbb\xbf' + f.rules.read_bytes())
        code, out, _ = f.run('report')
        self.assertEqual(code, 0)
        self.assertIn('| `unchecked-overflow` | 3 | 4 | RR1 |', out)

    def test_catalog_with_a_bom_names_the_line_of_its_bad_byte(self):
        # The byte order mark is three bytes the line count must not shift.
        f = files(self, [])
        f.catalog.write_bytes(b'\xef\xbb\xbf' + HEADER.encode('utf-8') + b'\n\xff\n')
        code, out, err = f.run('check')
        self.assertEqual((code, out), (1, ''))
        self.assertEqual(err.strip(), f'{f.catalog}: línea 2: no está en UTF-8.')

    def test_rules_not_in_utf8_fail_naming_their_line(self):
        f = files(self, THREE_FEATURES)
        f.rules.write_bytes('# Review rules\n\n### RR1 — Café\n'.encode('cp1252'))
        code, out, err = f.run('report')
        self.assertEqual((code, out), (1, ''))
        self.assertEqual(err.strip(), f'{f.rules}: línea 3: no está en UTF-8.')


class ReportTest(unittest.TestCase):
    def test_lists_patterns_in_threshold_features_with_their_rule(self):
        code, out, _ = files(self, THREE_FEATURES, RULES).run('report')
        self.assertEqual(code, 0)
        self.assertEqual(out.strip().splitlines(), [
            '| Patrón | Features | Hallazgos | Regla |',
            '|---|---:|---:|---|',
            '| `unchecked-overflow` | 3 | 4 | RR1 |',
        ])

    def test_lower_threshold_includes_more_and_marks_uncovered(self):
        code, out, _ = files(self, THREE_FEATURES, RULES).run('report', '--threshold', '2')
        self.assertEqual(code, 0)
        self.assertIn('| `stale-doc-after-change` | 2 | 2 | — |', out)
        lines = out.strip().splitlines()
        self.assertLess(lines.index('| `unchecked-overflow` | 3 | 4 | RR1 |'),
                        lines.index('| `stale-doc-after-change` | 2 | 2 | — |'))

    def test_feature_keeps_only_its_repeated_patterns(self):
        rows = THREE_FEATURES + [row('d', 'unchecked-overflow', 'd1'), row('d', 'one-off', 'd2')]
        code, out, _ = files(self, rows, RULES).run('report', '--feature', 'd')
        self.assertEqual(code, 0)
        self.assertIn('| `unchecked-overflow` | 4 | 5 | RR1 |', out)
        self.assertNotIn('one-off', out)
        self.assertNotIn('stale-doc', out)

    def test_nothing_repeated_says_so(self):
        code, out, _ = files(self, [row('a', 'p-one', 'r1')], RULES).run('report')
        self.assertEqual(code, 0)
        self.assertEqual(out.strip(), 'Ningún patrón aparece en 3 o más features.')

    def test_residual_patterns_and_dismissed_findings_do_not_count(self):
        rows = THREE_FEATURES + [
            row('a', 'misc-correctness', 'm1'), row('b', 'misc-correctness', 'm2'), row('c', 'misc-correctness', 'm3'),
            row('d', 'unchecked-overflow', 'd1', disposition='dismissed'),
            row('c', 'stale-doc-after-change', 'c9', disposition='dismissed'),
        ]
        code, out, _ = files(self, rows, RULES).run('report')
        self.assertEqual(code, 0)
        self.assertIn('| `unchecked-overflow` | 3 | 4 | RR1 |', out)
        self.assertNotIn('misc-correctness', out)
        self.assertNotIn('stale-doc-after-change', out)

    def test_patterns_line_wrapped_over_several_lines_covers_every_pattern(self):
        rules = ('### RR7 — Wrapped\n\n- Patterns: `other-tag`,\n  `stale-doc-after-change`, `x-y`,\n'
                 '  `unchecked-overflow`\n- Rule: `not-a-pattern` here.\n')
        code, out, _ = files(self, THREE_FEATURES, rules).run('report', '--threshold', '2')
        self.assertEqual(code, 0)
        self.assertIn('| `unchecked-overflow` | 3 | 4 | RR7 |', out)
        self.assertIn('| `stale-doc-after-change` | 2 | 2 | RR7 |', out)
        self.assertEqual(review_patterns.rules_by_pattern(rules_file(self, rules)).get('not-a-pattern'), None)

    def test_feature_without_repeated_patterns_says_so_for_that_feature(self):
        rows = THREE_FEATURES + [row('d', 'one-off', 'd1')]
        code, out, _ = files(self, rows, RULES).run('report', '--feature', 'd')
        self.assertEqual(code, 0)
        self.assertEqual(out.strip(), 'Ningún patrón de la feature d aparece en 3 o más features.')

    def test_feature_with_no_findings_fails_naming_it(self):
        # A misspelt slug would otherwise read as a run whose findings do not repeat.
        code, out, err = files(self, THREE_FEATURES, RULES).run('report', '--feature', 'queries-txt')
        self.assertEqual((code, out), (1, ''))
        self.assertEqual(err.strip(), 'La feature «queries-txt» no tiene ningún hallazgo en el catálogo.')

    def test_heading_that_is_not_a_rule_ends_the_previous_rule(self):
        rules = '### RR1 — A\n\n- Patterns: `other-tag`\n\n## Examples\n\n- Patterns: `unchecked-overflow`\n'
        code, out, _ = files(self, THREE_FEATURES, rules).run('report')
        self.assertEqual(code, 0)
        self.assertIn('| `unchecked-overflow` | 3 | 4 | — |', out)

    def test_pattern_named_twice_by_one_rule_shows_the_rule_once(self):
        rules = '### RR1 — A\n\n- Patterns: `unchecked-overflow`,\n  `unchecked-overflow`\n'
        code, out, _ = files(self, THREE_FEATURES, rules).run('report')
        self.assertEqual(code, 0)
        self.assertIn('| `unchecked-overflow` | 3 | 4 | RR1 |', out)

    def test_threshold_below_one_or_not_an_integer_is_rejected(self):
        f = files(self, THREE_FEATURES, RULES)
        for value in ['0', '-2', 'three', '2.5']:
            err = io.StringIO()
            with contextlib.redirect_stderr(err), self.assertRaises(SystemExit) as exit_:
                review_patterns.main(['report', '--catalog', str(f.catalog), '--threshold', value])
            self.assertEqual(exit_.exception.code, 2, value)
            self.assertIn(f'«{value}» debe ser un entero mayor que 0', err.getvalue())

    def test_missing_rules_document_means_no_rule(self):
        f = files(self, THREE_FEATURES)
        f.rules.unlink()
        code, out, _ = f.run('report')
        self.assertEqual(code, 0)
        self.assertIn('| `unchecked-overflow` | 3 | 4 | — |', out)

    def test_messages_are_utf8_through_a_cp1252_pipe(self):
        # A Windows pipe gets the locale's encoding, cp1252, unless the script asks for UTF-8. PYTHONIOENCODING
        # opens the pipes as cp1252 on every platform, so the test fails without the fix also on Linux.
        env = {**os.environ, 'PYTHONIOENCODING': 'cp1252'}

        def check(catalog):
            done = subprocess.run([sys.executable, str(Path(review_patterns.__file__)), 'check', '--catalog',
                                   str(catalog)], capture_output=True, env=env, timeout=60)
            # The pipe may carry CRLF on Windows; the text is compared exactly after that.
            return (done.returncode, done.stdout.decode('utf-8').replace('\r\n', '\n'),
                    done.stderr.decode('utf-8').replace('\r\n', '\n'))

        code, out, err = check(files(self, THREE_FEATURES).catalog)
        self.assertEqual((code, out, err), (0, 'Catálogo válido: 6 hallazgos.\n', ''))
        code, _, err = check(files(self, [row('a', 'p-one', 'r1'), row('b', 'p-one', 'r1')]).catalog)
        self.assertEqual(code, 1)
        self.assertIn('línea 3: ref repetida «r1»', err)

    def test_invalid_catalog_is_not_reported(self):
        rows = [row('a', 'p-one', 'r1'), row('b', 'p-one', 'r1')]
        code, out, err = files(self, rows).run('report')
        self.assertEqual(code, 1)
        self.assertEqual(out, '')
        self.assertIn('ref repetida', err)


if __name__ == '__main__':
    unittest.main()
