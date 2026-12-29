#!/usr/bin/env python3
"""Regression tests for the plan tracking gate's rules and for what it refuses to guess at.

The suppression rules matter as much as the accusations here. A gate that calls honest prose a
broken path gets switched off, and then the plans drift again, which is the whole of #609.
"""
import importlib.util
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
import sys

SPEC = importlib.util.spec_from_file_location('plan_tracking', Path(__file__).with_name('check-plans.py'))
checker = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = checker
SPEC.loader.exec_module(checker)

PLAN = """---
type: planning
entity: plan
updated: "2026-12-20"
---

# Plan

| Phase | Title | Detail | Status |
|-------|-------|--------|--------|
| 1 | One | [Phase](phases/phase-1.md) | complete |
| 2 | Two | [Phase](phases/phase-2.md) | in progress |
"""

TODO = """---
type: planning
entity: todo
plan: "demo"
updated: "2026-12-20"
---

# Todo

## Active Phase: 2 - Two
"""


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding='utf-8')


class PlanTrackingTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.plan = self.root / 'plans/demo'
        write(self.plan / 'plan.md', PLAN)
        write(self.plan / 'todo.md', TODO)
        for phase in (1, 2):
            write(self.plan / f'phases/phase-{phase}.md', f'# Phase {phase}\n')
        write(self.root / 'rust-modules/src/screens/library/menu.rs', '// menu\n')
        write(self.root / 'docs/DESIGN.md', '# design\n')
        self.addCleanup(self.tmp.cleanup)

    def findings(self, rule=None):
        found = checker.audit(self.root)
        return [f for f in found if rule is None or f.rule == rule]

    def details(self, rule=None):
        return [f.detail for f in self.findings(rule)]

    def append(self, name, text):
        path = self.plan / name
        path.write_text(path.read_text(encoding='utf-8') + text, encoding='utf-8')

    # The baseline: a plan that agrees with its tree says nothing at all.
    def test_a_consistent_plan_reports_nothing(self):
        self.assertEqual(self.findings(), [])

    def test_a_cited_path_that_does_not_exist_is_a_finding(self):
        self.append('todo.md', '\n- **Scope**: `screens/library/tabs.rs` needs the strip.\n')
        self.assertEqual(self.details('citation'),
                         ["'screens/library/tabs.rs' is not a path in this tree"])

    def test_a_module_path_resolves_the_way_the_rust_tree_names_it(self):
        # Three real files read as missing before the screens root was added: the plans name
        # `library/menu.rs`, not `rust-modules/src/screens/library/menu.rs`.
        self.append('todo.md', '\n- `library/menu.rs` and `screens/library/menu.rs` both exist.\n')
        self.assertEqual(self.findings('citation'), [])

    def test_a_capture_is_cited_from_a_phase_document_by_the_plan_root(self):
        write(self.plan / 'evidence/phase-2-home.png', 'x')
        self.append('phases/phase-2.md', '\nCaptured in `evidence/phase-2-home.png`.\n')
        self.assertEqual(self.findings('citation'), [])

    def test_an_absolute_path_is_rejected_by_shape_not_by_presence(self):
        # #602 cited a handover under tmpfs. Testing an earlier draft of this gate caught it
        # PASSING on this machine, where /tmp/opencode happens to exist, and failing in CI: a
        # verdict that depends on the box is worse than no verdict. Both of these are findings
        # whether or not the author's machine has them.
        self.append('todo.md', '\n- **Handover**: `/tmp/opencode/handoff.md` carries the state. '
                               'See also `/tmp/opencode` and `/home/someone/notes.md`.\n')
        self.assertEqual(sorted(self.details('citation')), [
            "'/home/someone/notes.md' is outside the tree, so it says nothing to a reader on another machine",
            "'/tmp/opencode' is outside the tree, so it says nothing to a reader on another machine",
            "'/tmp/opencode/handoff.md' is outside the tree, so it says nothing to a reader on another machine",
        ])

    def test_prose_that_denies_the_path_is_not_an_accusation(self):
        # The plan recording what is absent is the plan working. "there is no screens/series/" is
        # the sentence that makes a phase in progress.
        self.append('plan.md', '\nPhase 2 is in progress because Detail landed and there is no\n'
                               '`screens/series/` yet.\n')
        self.append('todo.md', '\n- **Latest Handover**: _(none: the `/tmp/opencode/handoff.md`\n'
                               '  file no longer exists - `/tmp/opencode` is tmpfs)_\n')
        self.assertEqual(self.findings('citation'), [])

    def test_a_broken_link_is_a_finding_whatever_the_sentence_says(self):
        # Suppression covers prose, not navigation: a link that does not open is broken.
        self.append('todo.md', '\n- Phase 7 is not started: [Phase 7](phases/phase-7.md).\n')
        self.assertEqual(self.details('link points at'),
                         ["'phases/phase-7.md' is not a path in this tree"])

    def test_patterns_and_prose_with_slashes_are_not_paths(self):
        self.append('todo.md', '\n- `evidence/phase-*.png`, `screens/library/{mod,menu}.rs`, '
                               '`reference/pages/01..08.png`, one key in es/en/be, '
                               '`GET /Users/{userId}/Items`, `https://example.org/a.png`.\n')
        self.assertEqual(self.findings('citation'), [])

    def test_a_line_reference_is_stripped_before_resolving(self):
        self.append('todo.md', '\n- `screens/library/menu.rs:321` is where it lands.\n')
        self.assertEqual(self.findings('citation'), [])

    def test_evidence_for_a_phase_with_no_document_is_a_finding(self):
        write(self.plan / 'evidence/phase-7-settings-rail.png', 'x')
        self.assertEqual(self.details('evidence'),
                         ['is filed under phase 7, which has no plans/demo/phases/phase-7.md'])

    def test_evidence_that_names_no_phase_is_a_finding(self):
        write(self.plan / 'evidence/settings-rail.png', 'x')
        self.assertEqual(self.details('evidence'),
                         ['names no phase, so nothing says what it is evidence of'])

    def test_an_active_phase_the_plan_calls_pending_is_a_contradiction(self):
        # Exactly #602: six phases reading pending with phase 2 declared active.
        plan = self.plan / 'plan.md'
        plan.write_text(plan.read_text().replace('| in progress |', '| pending |'), encoding='utf-8')
        self.assertEqual(self.details('agreement'),
                         ["declares phase 2 active while plans/demo/plan.md reads 'pending' for it"])

    def test_an_active_phase_the_plan_calls_complete_is_a_contradiction(self):
        plan = self.plan / 'plan.md'
        plan.write_text(plan.read_text().replace('| in progress |', '| complete |'), encoding='utf-8')
        self.assertEqual(self.details('agreement'),
                         ["declares phase 2 active while plans/demo/plan.md reads 'complete' for it"])

    def test_a_second_phase_in_progress_is_a_contradiction(self):
        plan = self.plan / 'plan.md'
        plan.write_text(plan.read_text().replace('| One | [Phase](phases/phase-1.md) | complete |',
                                                 '| One | [Phase](phases/phase-1.md) | in progress |'),
                        encoding='utf-8')
        self.assertEqual(self.details('agreement'),
                         ['phase 1 is in progress and plans/demo/todo.md declares 2 active'])

    def test_an_active_phase_the_plan_does_not_have_is_a_contradiction(self):
        todo = self.plan / 'todo.md'
        todo.write_text(todo.read_text().replace('Active Phase: 2', 'Active Phase: 9'), encoding='utf-8')
        self.assertEqual(self.details('agreement'),
                         ['declares phase 9 active and the plan has no such phase'])

    def test_a_finished_plan_declares_no_active_phase(self):
        """Every row `complete` and `Active Phase: none`: the one shape in which a plan has no
        phase to name. Without this the gate forced the opposite lie from #602 - calling a landed
        phase active so the check would keep quiet."""
        plan = self.plan / 'plan.md'
        plan.write_text(plan.read_text().replace('| in progress |', '| complete |'), encoding='utf-8')
        todo = self.plan / 'todo.md'
        todo.write_text(todo.read_text().replace('Active Phase: 2 - Two', 'Active Phase: none'),
                        encoding='utf-8')
        self.assertEqual(self.details('agreement'), [])

    def test_no_active_phase_with_work_left_is_a_contradiction(self):
        """`none` is a claim about the table, not a way out of it: a plan with an unfinished phase
        cannot reach for it, and the finding names the phase that is still open."""
        todo = self.plan / 'todo.md'
        todo.write_text(todo.read_text().replace('Active Phase: 2 - Two', 'Active Phase: none'),
                        encoding='utf-8')
        self.assertEqual(self.details('agreement'),
                         ["declares no active phase while plans/demo/plan.md reads "
                          "'in progress' for phase 2"])

    def test_a_todo_that_tracks_another_plan_is_a_contradiction(self):
        todo = self.plan / 'todo.md'
        todo.write_text(todo.read_text().replace('plan: "demo"', 'plan: "litefin-redesign"'), encoding='utf-8')
        self.assertIn("tracks plan 'litefin-redesign' while living in 'demo'", self.details('agreement'))

    def test_an_unknown_status_word_is_a_finding(self):
        plan = self.plan / 'plan.md'
        plan.write_text(plan.read_text().replace('| in progress |', '| nearly |'), encoding='utf-8')
        self.assertIn("phase 2 reads 'nearly', not one of pending, in progress, complete",
                      self.details('status'))

    def test_a_missing_tracking_file_is_a_finding(self):
        (self.plan / 'todo.md').unlink()
        self.assertEqual(self.details('structure'), ['a plan directory has to carry this file'])


class FreshnessTests(unittest.TestCase):
    """The rule that would have caught #602 on the day it started being wrong, against real git."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.addCleanup(self.tmp.cleanup)
        self.plan = self.root / 'plans/demo'
        write(self.plan / 'plan.md', PLAN)
        write(self.plan / 'todo.md', TODO)
        for phase in (1, 2):
            write(self.plan / f'phases/phase-{phase}.md', f'# Phase {phase}\n')

    def commit(self, when):
        env = dict(os.environ,
                   GIT_AUTHOR_DATE=f'{when}T12:00:00+0000', GIT_COMMITTER_DATE=f'{when}T12:00:00+0000',
                   GIT_AUTHOR_NAME='t', GIT_AUTHOR_EMAIL='t@t', GIT_COMMITTER_NAME='t',
                   GIT_COMMITTER_EMAIL='t@t')
        for args in (['init', '-q'], ['add', '-A'], ['commit', '-qm', 'plan']):
            subprocess.run(['git', '-C', str(self.root)] + args, check=True, env=env,
                           capture_output=True)

    def test_an_updated_date_older_than_the_last_commit_is_a_finding(self):
        self.commit('2026-12-13')
        # The fixture is dated 2026-12-20 and the commit 2026-12-13, so nothing is stale yet: a
        # plan updated AFTER its last commit is the normal state while the work is in hand.
        self.assertEqual(checker.check_freshness(self.root, self.plan), [])
        for name in ('plan.md', 'todo.md'):
            path = self.plan / name
            path.write_text(path.read_text().replace('2026-12-20', '2026-12-06'), encoding='utf-8')
        details = sorted(f.detail for f in checker.check_freshness(self.root, self.plan))
        self.assertEqual(details,
                         ['reads 2026-12-06 and the plan was last committed to on 2026-12-13'] * 2)

    def test_no_history_says_nothing_rather_than_guessing(self):
        # An export or a shallow clone has no dates to compare, and a gate that fails there is a
        # gate that fails for reasons the contributor cannot fix.
        self.assertIsNone(checker.last_commit_date(self.root, self.plan))
        self.assertEqual(checker.check_freshness(self.root, self.plan), [])

    def test_a_tracking_file_with_no_updated_field_is_a_finding(self):
        self.commit('2026-12-13')
        path = self.plan / 'todo.md'
        path.write_text(path.read_text().replace('updated: "2026-12-20"\n', ''), encoding='utf-8')
        self.assertEqual([f.detail for f in checker.check_freshness(self.root, self.plan)],
                         ['carries no `updated:` to compare'])


if __name__ == '__main__':
    unittest.main(verbosity=2)
