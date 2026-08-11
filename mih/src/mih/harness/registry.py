from __future__ import annotations

from dataclasses import dataclass, field

import yaml

from mih.config import Settings


@dataclass
class HarnessQuestion:
    id: str
    prompt: str
    evaluator: str
    affects: list[str] = field(default_factory=list)
    core: str | None = None
    group: str | None = None


@dataclass
class HarnessDefinition:
    command: str
    required_inputs: list[str]
    questions: list[HarnessQuestion]


class HarnessRegistry:
    def __init__(self, settings: Settings) -> None:
        data_root = settings.project_root / "src" / "mih" / "data"
        self._root = data_root / "harnesses"
        self._lessons_root = data_root / "lessons"
        self.load_warnings: list[str] = []

    def load(self, command: str) -> HarnessDefinition:
        path = self._root / f"{command}.yaml"
        payload = yaml.safe_load(path.read_text())
        questions = [
            HarnessQuestion(
                id=str(item["id"]),
                prompt=str(item["prompt"]),
                evaluator=str(item["evaluator"]),
                affects=[str(a) for a in item.get("affects", [])],
                core=(str(item["core"]) if item.get("core") else None),
                group=(str(item["group"]) if item.get("group") else None),
            )
            for item in payload.get("questions", [])
        ]
        harness = HarnessDefinition(
            command=str(payload["command"]),
            required_inputs=[str(value) for value in payload.get("required_inputs", [])],
            questions=questions,
        )

        # Deferred imports avoid a module-load cycle: evaluator imports this module.
        from .evaluator import EVALUATORS
        from .lessons import apply_lessons, load_lessons

        lessons = load_lessons(self._lessons_root)
        enriched, warnings = apply_lessons(harness, lessons, set(EVALUATORS))
        self.load_warnings = warnings
        return enriched

