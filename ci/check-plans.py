#!/usr/bin/env python3
"""Reject planning files that contradict the tree they track.

Every other invariant in this repo has a gate and the plans had none, which is how
`plans/litefin-redesign/todo.md` sat five phases behind the work it tracked while #449 pointed at
it for what remained (#602, #609). This checks the four things a script can see, and deliberately
not one more: it does not judge whether a pending item is genuinely pending, which needs a human
reading the code, and it has nothing to say about prose.

  Citations   Every path a plan's files cite exists. Resolution is tried against the citing
              document, the repo root and `rust-modules/src`, because the plans name modules the
              way the Rust tree sees them (`ui/theme.rs`), so a bare module path is not a finding.
              An ABSOLUTE path is a finding on sight, extension or not. #602 cited a handover under
              `/tmp/opencode`, and asking whether THAT exists answers differently per machine: it
              is tmpfs, cleared on reboot, and on the machine that wrote the plan it was there.
              Caught while testing this: the check passed on the author's box and would have
              failed in CI. A tracked file cannot point outside the tree and mean anything to the
              next reader, so the rule is the shape of the path, not its presence.
  Evidence    A capture named `phase-N-*` belongs to a phase with a document. The `phase-7-*`
              captures that had no `phases/phase-7.md` are what made the drift visible at all.
  Agreement   The `Status` column in `plan.md` and the `Active Phase` in `todo.md` do not
              contradict each other: the active phase is in progress, and no other phase claims to
              be. #602 read `pending` for all six phases with phase 2 declared active. A plan whose
              phases have all landed writes `Active Phase: none`, which only holds while every row
              of the table reads `complete`.
  Freshness   `updated:` is not older than the last commit that touched the plan directory. That
              single rule would have caught #602 on the day it started being wrong.

Citations are extracted from markdown links and from backticked tokens, and a token is only a
candidate when it is unambiguous: a glob, a brace expansion, a `01..08.png` range, a placeholder
like `{userId}` or a URL is skipped rather than guessed at, and so is a bare word with a slash in
it (`es/en/be` is three catalogs, not a path). The cost of that is a citation this will not check;
the alternative is a gate that cries about prose, which gets switched off.
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Where a plan may name a file from. The source roots exist because a phase document discusses
# `screens/home/mod.rs`, which is how the module names itself, not `rust-modules/src/screens/...`,
# and `library/menu.rs` the way the screens tree sees it. Measured on the existing plan: without
# the second one, three real files read as missing.
SOURCE_ROOTS = ('rust-modules/src', 'rust-modules/src/screens', 'src')

# A citation the surrounding sentence says is NOT there. The plan's job includes recording what is
# absent - "there is no `screens/series/`" is the sentence that makes phase 4 in progress - and a
# gate that calls that a broken path is a gate someone switches off. Measured on the existing
# plan: four of eight findings were sentences that were already right.
#
# This vocabulary can only SILENCE a finding, never raise one, which is what makes a prose
# heuristic acceptable here. The cost is a genuinely broken path inside a negative sentence going
# unseen; the alternative was a checker whose first run was four false accusations.
ABSENCE = re.compile(r'\b(no|not|never|gone|stale|dropped|removed|missing|absent|without|'
                     r'replaces?|renamed|moved|was|were|used to|instead of)\b', re.IGNORECASE)

# A citation has to end in something file-shaped, or be a directory, or be absolute. Without this
# every slashed word in the prose becomes a finding.
EXTENSIONS = ('.md', '.rs', '.py', '.sh', '.png', '.jpg', '.json', '.toml', '.yml', '.yaml',
              '.zip', '.html', '.txt', '.c', '.h', '.mk', '.css', '.svg', '.ass', '.srt')

# Anything that means "this is not one concrete path".
AMBIGUOUS = set('{}*?<>|…"\'()[]$')

STATUSES = ('pending', 'in progress', 'complete')

FRONT_MATTER = re.compile(r'\A---\n(.*?)\n---\n', re.DOTALL)
MD_LINK = re.compile(r'\[[^\]]*\]\(([^)]+)\)')
BACKTICK = re.compile(r'`([^`]+)`')
TABLE_ROW = re.compile(r'^\|\s*(\d+)\s*\|(.*)\|\s*$')
ACTIVE_PHASE = re.compile(r'^##\s*Active Phase:\s*(\d+|none)', re.MULTILINE | re.IGNORECASE)
EVIDENCE_PHASE = re.compile(r'^phase-(\d+)-')


@dataclass(frozen=True)
class Finding:
    path: str
    line: int
    rule: str
    detail: str

    def __str__(self) -> str:
        where = f'{self.path}:{self.line}' if self.line else self.path
        return f'{where}: {self.rule}: {self.detail}'


def front_matter(text: str) -> dict[str, str]:
    """The `key: value` block a planning file opens with, unquoted."""
    match = FRONT_MATTER.match(text)
    if not match:
        return {}
    fields = {}
    for line in match.group(1).splitlines():
        if ':' not in line or line.startswith(('#', ' ')):
            continue
        key, _, value = line.partition(':')
        fields[key.strip()] = value.strip().strip('"\'')
    return fields


def is_candidate(token: str) -> bool:
    """Whether a token names one concrete path rather than a pattern or a sentence."""
    if '/' not in token or not token.strip('/'):
        return False
    if any(c in AMBIGUOUS for c in token) or '..' in token.replace('../', ''):
        return False
    if re.match(r'^[a-z][a-z0-9+.-]*://', token) or token.startswith('mailto:'):
        return False
    if token.startswith('/'):
        return True  # An absolute path is never relative prose: check it even bare.
    return token.endswith('/') or token.lower().endswith(EXTENSIONS)


def paragraph_at(lines: list[str], index: int) -> str:
    """The block of prose the line belongs to, rejoined, because sentences wrap mid-path."""
    start = end = index
    while start > 0 and lines[start - 1].strip():
        start -= 1
    while end + 1 < len(lines) and lines[end + 1].strip():
        end += 1
    return ' '.join(line.strip() for line in lines[start:end + 1])


def denied(paragraph: str, target: str) -> bool:
    """Whether the sentence naming the target says it is not there."""
    for sentence in re.split(r'(?<=[.;:])\s+', paragraph):
        if target in sentence and ABSENCE.search(sentence):
            return True
    return False


def citations(text: str) -> list[tuple[int, str, bool]]:
    """Paths the document claims exist, as (line, target, is_link)."""
    lines = text.splitlines()
    found = []
    for index, line in enumerate(lines):
        targets = [(t, True) for t in MD_LINK.findall(line) if not t.startswith('#')]
        for span in BACKTICK.findall(line):
            targets.extend((token, False) for token in span.split())
        for raw, is_link in targets:
            target = re.sub(r':\d+(-\d+)?$', '', raw.strip()).rstrip('.,;:')
            if not is_candidate(target):
                continue
            # A link is a promise of navigation and is checked whatever the sentence says. Prose
            # that denies the path is the plan doing its job.
            if not is_link and denied(paragraph_at(lines, index), target):
                continue
            found.append((index + 1, target, is_link))
    return found


def resolves(root: Path, plan: Path, document: Path, target: str, is_link: bool) -> bool:
    """Whether the target is a real path, read from any of the places a plan may name it."""
    if target.startswith('/'):
        return False  # Outside the tree: unverifiable here and machine-dependent anywhere else.
    if is_link:
        # Relative to the document, because that is what following it would do.
        bases = [document.parent]
    else:
        bases = [document.parent, plan, root] + [root / source for source in SOURCE_ROOTS]
    for base in bases:
        try:
            candidate = (base / target).resolve()
        except (OSError, ValueError):
            continue
        if candidate.exists():
            return True
    return False


def plan_documents(plan: Path) -> list[Path]:
    return sorted(p for p in plan.rglob('*.md') if p.is_file())


def check_citations(root: Path, plan: Path) -> list[Finding]:
    findings = []
    for document in plan_documents(plan):
        rel = document.relative_to(root).as_posix()
        for line, target, is_link in citations(document.read_text(encoding='utf-8')):
            if resolves(root, plan, document, target, is_link):
                continue
            if target.startswith('/'):
                findings.append(Finding(rel, line, 'citation',
                                        f'{target!r} is outside the tree, so it says nothing to a '
                                        f'reader on another machine'))
            else:
                what = 'link points at' if is_link else 'citation'
                findings.append(Finding(rel, line, what, f'{target!r} is not a path in this tree'))
    return findings


def check_evidence(root: Path, plan: Path) -> list[Finding]:
    """A capture belongs to a phase, and that phase has a document."""
    evidence = plan / 'evidence'
    if not evidence.is_dir():
        return []
    findings = []
    for capture in sorted(p for p in evidence.iterdir() if p.is_file()):
        rel = capture.relative_to(root).as_posix()
        match = EVIDENCE_PHASE.match(capture.name)
        if not match:
            findings.append(Finding(rel, 0, 'evidence', 'names no phase, so nothing says what it is evidence of'))
            continue
        phase = plan / 'phases' / f'phase-{match.group(1)}.md'
        if not phase.exists():
            findings.append(Finding(rel, 0, 'evidence',
                                    f'is filed under phase {match.group(1)}, which has no '
                                    f'{phase.relative_to(root).as_posix()}'))
    return findings


def phase_statuses(text: str) -> dict[int, tuple[int, str]]:
    """The plan's phase table as {phase: (line, status)}."""
    table = {}
    for number, line in enumerate(text.splitlines(), start=1):
        match = TABLE_ROW.match(line)
        if not match:
            continue
        cells = [cell.strip() for cell in match.group(2).split('|')]
        if cells:
            table[int(match.group(1))] = (number, cells[-1].lower())
    return table


def check_agreement(root: Path, plan: Path) -> list[Finding]:
    plan_file, todo_file = plan / 'plan.md', plan / 'todo.md'
    findings = []
    for required in (plan_file, todo_file):
        if not required.exists():
            findings.append(Finding(required.relative_to(root).as_posix(), 0, 'structure',
                                    'a plan directory has to carry this file'))
    if findings:
        return findings
    plan_rel = plan_file.relative_to(root).as_posix()
    todo_rel = todo_file.relative_to(root).as_posix()
    plan_text, todo_text = plan_file.read_text(encoding='utf-8'), todo_file.read_text(encoding='utf-8')
    statuses = phase_statuses(plan_text)

    declared = front_matter(todo_text).get('plan')
    if declared and declared != plan.name:
        findings.append(Finding(todo_rel, 0, 'agreement',
                                f'tracks plan {declared!r} while living in {plan.name!r}'))
    for phase, (line, status) in sorted(statuses.items()):
        if status not in STATUSES:
            findings.append(Finding(plan_rel, line, 'status',
                                    f'phase {phase} reads {status!r}, not one of {", ".join(STATUSES)}'))
    if not statuses:
        findings.append(Finding(plan_rel, 0, 'status', 'no phase table to read a status from'))
        return findings

    match = ACTIVE_PHASE.search(todo_text)
    if not match:
        findings.append(Finding(todo_rel, 0, 'agreement', 'declares no active phase'))
        return findings
    active_line = todo_text[:match.start()].count('\n') + 1
    # A plan whose phases have ALL landed has no phase to declare, and the rule above would force
    # the file to lie the other way round from #602: naming a finished phase active to keep the
    # gate quiet. `Active Phase: none` is the way to say it, and it is only true when the table
    # agrees - a plan with work left in it cannot reach for it.
    if match.group(1).lower() == 'none':
        unfinished = [p for p, (_, st) in sorted(statuses.items()) if st != 'complete']
        if unfinished:
            findings.append(Finding(todo_rel, active_line, 'agreement',
                                    'declares no active phase while %s reads %r for phase %d'
                                    % (plan_rel, statuses[unfinished[0]][1], unfinished[0])))
        return findings
    active = int(match.group(1))
    if active not in statuses:
        findings.append(Finding(todo_rel, active_line, 'agreement',
                                f'declares phase {active} active and the plan has no such phase'))
        return findings
    status = statuses[active][1]
    if status != 'in progress':
        findings.append(Finding(todo_rel, active_line, 'agreement',
                                f'declares phase {active} active while {plan_rel} reads {status!r} for it'))
    for phase, (line, other) in sorted(statuses.items()):
        if other == 'in progress' and phase != active:
            findings.append(Finding(plan_rel, line, 'agreement',
                                    f'phase {phase} is in progress and {todo_rel} declares {active} active'))
    return findings


def last_commit_date(root: Path, path: Path) -> str | None:
    """The committer date of the last commit that touched the path, or None without history."""
    try:
        done = subprocess.run(['git', '-C', str(root), 'log', '-1', '--format=%cs', '--', str(path)],
                              capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.SubprocessError):
        return None
    return done.stdout.strip() or None if done.returncode == 0 else None


def check_freshness(root: Path, plan: Path) -> list[Finding]:
    """`updated:` cannot predate the last commit that touched the plan."""
    committed = last_commit_date(root, plan)
    if not committed:
        return []  # No history here (a shallow clone, or an export): say nothing rather than guess.
    findings = []
    for document in (plan / 'plan.md', plan / 'todo.md'):
        if not document.exists():
            continue
        fields = front_matter(document.read_text(encoding='utf-8'))
        updated = fields.get('updated')
        rel = document.relative_to(root).as_posix()
        if not updated:
            findings.append(Finding(rel, 0, 'freshness', 'carries no `updated:` to compare'))
        elif updated < committed:
            findings.append(Finding(rel, 0, 'freshness',
                                    f'reads {updated} and the plan was last committed to on {committed}'))
    return findings


def plan_dirs(root: Path) -> list[Path]:
    plans = root / 'plans'
    return sorted(p for p in plans.iterdir() if p.is_dir()) if plans.is_dir() else []


def audit(root: Path) -> list[Finding]:
    findings = []
    for plan in plan_dirs(root):
        for check in (check_citations, check_evidence, check_agreement, check_freshness):
            findings.extend(check(root, plan))
    return findings


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=ROOT)
    args = parser.parse_args()
    plans = plan_dirs(args.root)
    if not plans:
        print('Plan tracking: no plans to check')
        return 0
    findings = audit(args.root)
    if findings:
        print('Plan tracking: a planning file disagrees with the tree it tracks:', file=sys.stderr)
        print('\n'.join(str(f) for f in findings), file=sys.stderr)
        return 1
    print(f'Plan tracking: {len(plans)} plan(s) agree with the tree')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
