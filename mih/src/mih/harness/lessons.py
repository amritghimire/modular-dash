from __future__ import annotations

from collections.abc import Iterable
from dataclasses import dataclass, field, replace
from pathlib import Path

import yaml

from .registry import HarnessDefinition, HarnessQuestion


@dataclass
class LessonEnrichment:
    lesson_id: str
    applies_to: list[str]
    adds_questions: list[dict] = field(default_factory=list)
    score_modifiers: dict[str, float] = field(default_factory=dict)


def load_lessons(root: Path) -> list[LessonEnrichment]:
    """Load every lesson YAML file in ``root`` (append-only enrichment store)."""
    if not root.exists():
        return []
    lessons: list[LessonEnrichment] = []
    for path in sorted(root.glob("*.yaml")):
        payload = yaml.safe_load(path.read_text()) or {}
        lessons.append(
            LessonEnrichment(
                lesson_id=str(payload["lesson_id"]),
                applies_to=[str(value) for value in payload.get("applies_to", [])],
                adds_questions=list(payload.get("adds_questions", [])),
                score_modifiers={
                    str(key): float(value)
                    for key, value in (payload.get("score_modifiers", {}) or {}).items()
                },
            )
        )
    return lessons


def apply_lessons(
    harness: HarnessDefinition,
    lessons: Iterable[LessonEnrichment],
    known_evaluators: set[str],
) -> tuple[HarnessDefinition, list[str]]:
    """Return an enriched harness plus warnings for anything skipped.

    Enrichment is validated so a broken lesson degrades gracefully instead of
    invalidating the command: unknown evaluators and duplicate question ids are
    skipped and surfaced as warnings rather than raised.
    """
    warnings: list[str] = []
    questions = list(harness.questions)
    seen_ids = {question.id for question in questions}

    for lesson in lessons:
        if harness.command not in lesson.applies_to:
            continue
        for raw in lesson.adds_questions:
            qid = str(raw.get("id", "")).strip()
            evaluator = str(raw.get("evaluator", "")).strip()
            prompt = str(raw.get("prompt", "")).strip()
            if not qid or not evaluator or not prompt:
                warnings.append(f"{lesson.lesson_id}: skipped question with missing id/prompt/evaluator.")
                continue
            if qid in seen_ids:
                warnings.append(f"{lesson.lesson_id}: skipped duplicate question id '{qid}'.")
                continue
            if evaluator not in known_evaluators:
                warnings.append(
                    f"{lesson.lesson_id}: skipped question '{qid}' with unknown evaluator '{evaluator}'."
                )
                continue
            questions.append(
                HarnessQuestion(
                    id=qid,
                    prompt=prompt,
                    evaluator=evaluator,
                    affects=[str(a) for a in raw.get("affects", [])],
                    core=(str(raw["core"]) if raw.get("core") else None),
                    group=(str(raw["group"]) if raw.get("group") else None),
                )
            )
            seen_ids.add(qid)

    return replace(harness, questions=questions), warnings
