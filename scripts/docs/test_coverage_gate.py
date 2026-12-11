"""Tests of coverage_gate.py, each on a PRD and an execution document in a temporary folder.

Run with `python -m unittest discover -s scripts/docs`.
"""

import contextlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
import unittest.mock
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import coverage_gate  # noqa: E402


def prd_text(criteria, extra=''):
    items = '\n'.join(f'{n}. **{c}** — Dado algo, cuando pasa, entonces sale bien.'
                      for n, c in enumerate(criteria, 1))
    return (f'# Algo — PRD\n\n## Objetivo y contexto\n\n{extra}\n\n## Criterios de aceptación\n\n'
            f'Valen los de los ascendientes.\n\n{items}\n\n## Referencias\n\n- Nada.\n')


def doc_text(specs, tasks, extra='', link='[algo.prd.md](algo.prd.md)'):
    rows = '\n'.join(f'| {task} | {cited} | inline | pending | |' for task, cited in tasks)
    return (f'# algo\n\nObjective: implement {link}.\n\n## Specs\n\nThe PRD is the authority.\n\n'
            + '\n'.join(specs) + f'\n\n{extra}\n\n## Tasks\n\n| ID | Specs | Route | Status | Evidence |\n'
            f'|---|---|---|---|---|\n{rows}\n\n## Log\n\n- **L1** — Started.\n')


class Files:
    """A PRD and an execution document side by side in a temporary folder."""

    def __init__(self, prd, doc):
        self._dir = tempfile.TemporaryDirectory()
        base = Path(self._dir.name)
        self.prd = base / 'algo.prd.md'
        self.prd.write_text(prd, encoding='utf-8')
        self.doc = base / 'algo.md'
        self.doc.write_text(doc, encoding='utf-8')

    def run(self, *args):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = coverage_gate.main([str(self.doc), *args])
        return code, out.getvalue(), err.getvalue()

    def close(self):
        self._dir.cleanup()


def files(test, prd, doc):
    f = Files(prd, doc)
    test.addCleanup(f.close)
    return f


COMPLETE_SPECS = ['- **S1, first (AC-X1, AC-X2).** Does the first thing.',
                  '- **S2** — Does the second thing,', '  across two lines (AC-X3).']
COMPLETE_TASKS = [('T1', 'S1'), ('T2', 'S2'), ('T3', '—')]


class CoverageTest(unittest.TestCase):
    def test_complete_coverage_passes_with_a_summary(self):
        code, out, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                               doc_text(COMPLETE_SPECS, COMPLETE_TASKS)).run()
        self.assertEqual((code, err), (0, ''))
        self.assertEqual(out, 'Cobertura completa (criterios: 3, specs: 2, tareas: 3).\n')

    def test_criterion_no_spec_cites_is_a_gap(self):
        code, out, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3', 'AC-X4']),
                               doc_text(COMPLETE_SPECS, COMPLETE_TASKS)).run()
        self.assertEqual((code, out), (1, ''))
        self.assertEqual(err, 'GAP: ninguna spec cita el criterio AC-X4 del PRD.\n')

    def test_spec_no_task_cites_is_a_gap(self):
        code, out, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                               doc_text(COMPLETE_SPECS, [('T1', 'S1')])).run()
        self.assertEqual((code, out), (1, ''))
        self.assertEqual(err, 'GAP: ninguna tarea cita la spec S2.\n')

    def test_task_citing_a_missing_spec_is_drift(self):
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                             doc_text(COMPLETE_SPECS, COMPLETE_TASKS + [('T4', 'S2, S9')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'DRIFT: la tarea T4 cita la spec S9, que no existe.\n')

    def test_task_citing_no_spec_is_drift_unless_its_cell_is_a_dash(self):
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                             doc_text(COMPLETE_SPECS, COMPLETE_TASKS + [('T4', 'refactor'), ('T5', '')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'DRIFT: la tarea T4 no cita ninguna spec.\nDRIFT: la tarea T5 no cita ninguna spec.\n')

    def test_spec_citing_a_criterion_the_prd_lacks_is_drift(self):
        specs = COMPLETE_SPECS + ['- **S3** — Something else (AC-X9).']
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                             doc_text(specs, COMPLETE_TASKS + [('T4', 'S3')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'DRIFT: la spec S3 cita el criterio AC-X9, que el PRD no tiene.\n')

    def test_spec_may_cite_an_inherited_criterion_the_prd_mentions(self):
        specs = COMPLETE_SPECS + ['- **S3** — Repeats the parent criterion (AC-P7).']
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3'], 'Hereda AC-P7 del padre.'),
                             doc_text(specs, COMPLETE_TASKS + [('T4', 'S3')])).run()
        self.assertEqual((code, err), (0, ''))

    def test_each_finding_is_reported_in_order(self):
        specs = ['- **S1** — First (AC-X1, AC-X9).', '- **S2** — Second.']
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2']), doc_text(specs, [('T1', 'S1, S7')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err.splitlines(), [
            'GAP: ninguna spec cita el criterio AC-X2 del PRD.',
            'GAP: ninguna tarea cita la spec S2.',
            'DRIFT: la spec S1 cita el criterio AC-X9, que el PRD no tiene.',
            'DRIFT: la spec S2 no cita ningún criterio del PRD.',
            'DRIFT: la tarea T1 cita la spec S7, que no existe.',
        ])


class CitationTest(unittest.TestCase):
    def test_ranges_cover_every_criterion_and_spec_between_their_ends(self):
        prd = prd_text([f'AC-Y{n}' for n in range(1, 10)] + ['AC-Y10', 'AC-Y11'])
        specs = ['- **S1** — AC-Y1–AC-Y3.', '- **S2** — AC-Y4-AC-Y6.', '- **S3** — AC-Y7 to AC-Y9.',
                 '- **S4** — AC-Y10 a AC-Y11.']
        code, out, err = files(self, prd, doc_text(specs, [('T1', 'S1–S3'), ('T2', 'S4')])).run()
        self.assertEqual((code, err), (0, ''))
        self.assertEqual(out, 'Cobertura completa (criterios: 11, specs: 4, tareas: 2).\n')

    def test_a_dash_between_clauses_is_not_a_range(self):
        # Specs separate clauses with a spaced em dash; reading one as a range would cover AC-X2 and hide its gap.
        specs = ['- **S1** — First (AC-X1) — then AC-X3.', '- **S2** — Second (AC-X4 — AC-X6).']
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3', 'AC-X4', 'AC-X5', 'AC-X6']),
                             doc_text(specs, [('T1', 'S1, S2')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'GAP: ninguna spec cita el criterio AC-X2 del PRD.\n'
                              'GAP: ninguna spec cita el criterio AC-X5 del PRD.\n')

    def test_a_spaced_hyphen_or_a_bare_em_dash_is_not_a_range(self):
        # A missed range shows as a gap the writer fixes with an en dash; a false one would hide a real gap.
        for between in (' - ', '—'):
            with self.subTest(between=between):
                code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                                     doc_text([f'- **S1** — AC-X1{between}AC-X3.'], [('T1', 'S1')])).run()
                self.assertEqual((code, err), (1, 'GAP: ninguna spec cita el criterio AC-X2 del PRD.\n'))

    def test_an_en_dash_range_may_be_spaced(self):
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                             doc_text(['- **S1** — AC-X1 – AC-X3.'], [('T1', 'S1')])).run()
        self.assertEqual((code, err), (0, ''))

    def test_a_longer_id_is_not_read_as_a_shorter_one(self):
        # AC-X12 must not cover AC-X1, nor S12 cover S1.
        specs = ['- **S1** — First (AC-X12).'] + [f'- **S{n}** — More (AC-X12).' for n in range(2, 13)]
        tasks = [('T1', 'S12')] + [(f'T{n}', f'S{n}') for n in range(2, 12)]
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X12']), doc_text(specs, tasks)).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'GAP: ninguna spec cita el criterio AC-X1 del PRD.\n'
                              'GAP: ninguna tarea cita la spec S1.\n')

    def test_plain_numbered_criteria_are_read(self):
        code, out, _ = files(self, prd_text(['AC1', 'AC2']),
                             doc_text(['- **S1** — Both (AC1, AC2).'], [('T1', 'S1')])).run()
        self.assertEqual((code, out), (0, 'Cobertura completa (criterios: 2, specs: 1, tareas: 1).\n'))

    def test_spec_citing_no_criterion_is_drift(self):
        # Its task would otherwise pass with nothing in the PRD to justify it (Codex R1).
        specs = COMPLETE_SPECS + ['- **S3** — Add an unrelated cache.']
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                             doc_text(specs, COMPLETE_TASKS + [('T4', 'S3')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'DRIFT: la spec S3 no cita ningún criterio del PRD.\n')

    def test_a_bad_task_range_is_drift_beside_a_valid_citation(self):
        # Codex R2: the valid S1 must not hide the backwards range.
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                             doc_text(COMPLETE_SPECS, COMPLETE_TASKS + [('T4', 'S1, S9–S2')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'DRIFT: la tarea T4 cita el rango no válido S9–S2.\n')

    def test_a_bad_range_alone_is_reported_once(self):
        # The range is the finding; "cites nothing" on top of it would repeat it (RDD R3-001, R3-002).
        specs = COMPLETE_SPECS + ['- **S3** — Third (AC-X3–AC-X1).']
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                             doc_text(specs, COMPLETE_TASKS + [('T4', 'S3'), ('T5', 'S9–S2')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err.splitlines(), ['DRIFT: la spec S3 cita el rango no válido AC-X3–AC-X1.',
                                            'DRIFT: la tarea T5 cita el rango no válido S9–S2.'])

    def test_backwards_or_mixed_ranges_are_drift(self):
        specs = ['- **S1** — AC-Y3–AC-Y1 and AC-Y1–AC-Z2 (AC-Y1, AC-Y2, AC-Y3).']
        code, _, err = files(self, prd_text(['AC-Y1', 'AC-Y2', 'AC-Y3'], 'Y AC-Z2.'),
                             doc_text(specs, [('T1', 'S1')])).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'DRIFT: la spec S1 cita el rango no válido AC-Y3–AC-Y1.\n'
                              'DRIFT: la spec S1 cita el rango no válido AC-Y1–AC-Z2.\n')

    def test_text_after_the_specs_does_not_cover_criteria(self):
        # A paragraph and a list of defaults after the last spec belong to no spec.
        extra = 'Defaults taken without asking:\n\n- D1 — Covers AC-X2 by accident.'
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2']),
                             doc_text(['- **S1** — First (AC-X1).'], [('T1', 'S1')], extra)).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'GAP: ninguna spec cita el criterio AC-X2 del PRD.\n')

    def test_criteria_cited_outside_the_criteria_section_are_not_required(self):
        prd = prd_text(['AC-X1']).replace('## Referencias', '## Referencias\n\n1. **AC-X5** — Not a criterion.')
        code, _, err = files(self, prd, doc_text(['- **S1** — First (AC-X1).'], [('T1', 'S1')])).run()
        self.assertEqual((code, err), (0, ''))


class ExclusionTest(unittest.TestCase):
    def test_not_covered_criterion_passes_and_is_listed(self):
        extra = 'Not covered: AC-X3 — medido a mano en la aceptación.'
        code, out, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                               doc_text(COMPLETE_SPECS[:1], [('T1', 'S1')], extra)).run()
        self.assertEqual((code, err), (0, ''))
        self.assertEqual(out, 'Cobertura completa (criterios: 3, specs: 1, tareas: 1).\n'
                              'Excluido AC-X3: medido a mano en la aceptación.\n')

    def test_not_covered_inside_a_spec_does_not_count_as_a_citation(self):
        specs = ['- **S1** — First (AC-X1).', '  - Not covered: AC-X2 to AC-X3 — fuera de esta entrega.']
        code, out, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                               doc_text(specs, [('T1', 'S1')])).run()
        self.assertEqual((code, err), (0, ''))
        self.assertEqual(out.splitlines()[1:], ['Excluido AC-X2: fuera de esta entrega.',
                                                'Excluido AC-X3: fuera de esta entrega.'])

    def test_not_covered_without_a_reason_fails(self):
        for line in ('Not covered: AC-X3', 'Not covered: AC-X3 —', 'Not covered: AC-X3 —   '):
            with self.subTest(line=line):
                f = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                          doc_text(COMPLETE_SPECS[:1], [('T1', 'S1')], line))
                code, out, err = f.run()
                self.assertEqual((code, out), (1, ''))
                self.assertEqual(err, f'{f.doc}: «{line.strip()}»: falta el motivo tras «—».\n')

    def test_not_covered_naming_no_criterion_fails(self):
        line = 'Not covered: todo — sin motivo real.'
        f = files(self, prd_text(['AC-X1']), doc_text(['- **S1** — First (AC-X1).'], [('T1', 'S1')], line))
        code, _, err = f.run()
        self.assertEqual(code, 1)
        self.assertEqual(err, f'{f.doc}: «{line}»: no nombra ningún criterio.\n')

    def test_excluding_a_criterion_the_prd_lacks_or_a_spec_cites_is_drift(self):
        extra = 'Not covered: AC-X1, AC-X9 — por probar.'
        code, _, err = files(self, prd_text(['AC-X1', 'AC-X2', 'AC-X3']),
                             doc_text(COMPLETE_SPECS, COMPLETE_TASKS, extra)).run()
        self.assertEqual(code, 1)
        self.assertEqual(err, 'DRIFT: «Not covered» excluye el criterio AC-X1, que cita la spec S1.\n'
                              'DRIFT: «Not covered» excluye el criterio AC-X9, que el PRD no define.\n')


class InputTest(unittest.TestCase):
    def test_prd_option_overrides_the_link(self):
        f = files(self, prd_text(['AC-X1']), doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')], link='nothing'))
        code, _, err = f.run()
        self.assertEqual(code, 1)
        self.assertEqual(err, f'{f.doc}: no enlaza ningún PRD (*.prd.md) antes de su primer «##»; usa --prd.\n')
        code, out, err = f.run('--prd', str(f.prd))
        self.assertEqual((code, err), (0, ''))

    def test_prd_named_as_a_code_path_is_read(self):
        # Many execution documents name their PRD as `docs/prd/...` instead of linking it; an absolute path is
        # read as is.
        f = files(self, prd_text(['AC-X1', 'AC-X2']), '')
        f.doc.write_text(doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')], link=f'`{f.prd}` (v1.0)'),
                         encoding='utf-8')
        self.assertEqual(f.run(), (1, '', 'GAP: ninguna spec cita el criterio AC-X2 del PRD.\n'))

    def test_prd_code_path_is_relative_to_the_repository_root(self):
        # The repository root is the temporary folder, so the test reads no real PRD.
        f = files(self, '', doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')], link='`docs/prd/m/algo.prd.md`'))
        prd = f.doc.parent / 'docs' / 'prd' / 'm' / 'algo.prd.md'
        prd.parent.mkdir(parents=True)
        prd.write_text(prd_text(['AC-X1', 'AC-X2']), encoding='utf-8')
        with unittest.mock.patch.object(coverage_gate, 'ROOT', f.doc.parent):
            self.assertEqual(f.run(), (1, '', 'GAP: ninguna spec cita el criterio AC-X2 del PRD.\n'))

    def test_a_link_after_the_header_is_not_the_prd(self):
        doc = doc_text(['- **S1** — (AC-X1), see [algo.prd.md](algo.prd.md).'], [('T1', 'S1')], link='nothing')
        f = files(self, prd_text(['AC-X1']), doc)
        self.assertEqual(f.run()[0], 1)

    def test_missing_prd_fails(self):
        f = files(self, prd_text(['AC-X1']), doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')]))
        f.prd.unlink()
        code, out, err = f.run()
        self.assertEqual((code, out), (1, ''))
        self.assertEqual(err, f'{f.prd}: no existe.\n')

    def test_missing_sections_fail(self):
        prd = prd_text(['AC-X1'])
        doc = doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')])
        cases = [
            (prd.replace('## Criterios de aceptación', '## Criterios'), doc,
             'algo.prd.md: no tiene la sección «## Criterios de aceptación».'),
            (prd.replace('1. **AC-X1**', '- AC-X1'), doc, 'algo.prd.md: su sección de criterios no define ninguno.'),
            (prd, doc.replace('## Specs', '## Requirements'), 'algo.md: no tiene la sección «## Specs».'),
            (prd, doc.replace('## Tasks', '## Plan'), 'algo.md: no tiene la sección «## Tasks».'),
            (prd, doc.replace('- **S1**', '- S1'), 'algo.md: su sección «## Specs» no define ninguna spec.'),
        ]
        for prd_case, doc_case, message in cases:
            with self.subTest(message=message):
                f = files(self, prd_case, doc_case)
                code, out, err = f.run()
                self.assertEqual((code, out), (1, ''))
                self.assertEqual(err, f'{f.prd.parent / message}\n')

    def test_repeated_ids_fail(self):
        cases = [
            (prd_text(['AC-X1', 'AC-X1']), doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')]),
             'algo.prd.md: el criterio AC-X1 está definido 2 veces.'),
            (prd_text(['AC-X1']), doc_text(['- **S1** — (AC-X1).', '- **S1** — Again.'], [('T1', 'S1')]),
             'algo.md: la spec S1 está definida 2 veces.'),
            (prd_text(['AC-X1']), doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1'), ('T1', 'S1')]),
             'algo.md: la tarea T1 está definida 2 veces.'),
        ]
        for prd, doc, message in cases:
            with self.subTest(message=message):
                f = files(self, prd, doc)
                code, out, err = f.run()
                self.assertEqual((code, out), (1, ''))
                self.assertEqual(err, f'{f.prd.parent / message}\n')

    def test_files_with_a_bom_are_read(self):
        f = files(self, prd_text(['AC-X1']), doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')]))
        for path in (f.prd, f.doc):
            path.write_bytes(b'\xef\xbb\xbf' + path.read_bytes())
        code, out, err = f.run()
        self.assertEqual((code, err), (0, ''))

    def test_document_not_in_utf8_fails_naming_its_line(self):
        f = files(self, prd_text(['AC-X1']), doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')]))
        f.doc.write_bytes('# Café\n'.encode('cp1252') + f.doc.read_bytes())
        code, out, err = f.run()
        self.assertEqual((code, out), (1, ''))
        self.assertEqual(err, f'{f.doc}: línea 1: no está en UTF-8.\n')


class ScriptTest(unittest.TestCase):
    """The script as the methodology runs it, in a separate process."""

    def test_help_is_in_spanish(self):
        # Codex R3: what the script itself writes in its help is Spanish, as every CLI message.
        # A fixed width, so argparse never splits a long word across lines (RDD R3-003).
        env = {**os.environ, 'COLUMNS': '200'}
        done = subprocess.run([sys.executable, '-I', str(Path(coverage_gate.__file__)), '--help'],
                              capture_output=True, env=env, timeout=60)
        out = done.stdout.decode('utf-8')
        self.assertEqual(done.returncode, 0)
        for text in ('Cobertura de un PRD por un documento de ejecución de ODD.',
                     'el documento de ejecución, odd/tasks/<feature>.md',
                     'el PRD, cuando la cabecera del documento no lo nombra'):
            self.assertIn(text, ' '.join(out.split()))

    def run_script(self, f, *python, env=None):
        done = subprocess.run([sys.executable, *python, str(Path(coverage_gate.__file__)), str(f.doc)],
                              capture_output=True, env=env, timeout=60)
        # The pipe may carry CRLF on Windows; the text is compared exactly after that.
        return (done.returncode, done.stdout.decode('utf-8').replace('\r\n', '\n'),
                done.stderr.decode('utf-8').replace('\r\n', '\n'))

    def test_runs_isolated_with_python_i(self):
        # -I leaves the script's folder out of sys.path, where review_patterns.py lives.
        f = files(self, prd_text(['AC-X1']), doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')]))
        self.assertEqual(self.run_script(f, '-I'), (0, 'Cobertura completa (criterios: 1, specs: 1, tareas: 1).\n', ''))

    def test_messages_are_utf8_through_a_cp1252_pipe(self):
        # PYTHONIOENCODING opens the pipes as cp1252 on every platform, as a Windows pipe would be.
        env = {**os.environ, 'PYTHONIOENCODING': 'cp1252'}
        f = files(self, prd_text(['AC-X1', 'AC-X2']),
                  doc_text(['- **S1** — (AC-X1).'], [('T1', 'S1')], 'Not covered: AC-X2 — medición única.'))
        self.assertEqual(self.run_script(f, env=env), (0, 'Cobertura completa (criterios: 2, specs: 1, tareas: 1).\n'
                                                           'Excluido AC-X2: medición única.\n', ''))
        f.prd.write_text(prd_text(['AC-X1', 'AC-X2', 'AC-X3']), encoding='utf-8')
        self.assertEqual(self.run_script(f, env=env), (1, '', 'GAP: ninguna spec cita el criterio AC-X3 del PRD.\n'))


if __name__ == '__main__':
    unittest.main()
