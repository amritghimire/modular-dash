from mih.config import load_settings
from mih.harness.lessons import LessonEnrichment, apply_lessons, load_lessons
from mih.harness.registry import HarnessDefinition, HarnessQuestion, HarnessRegistry


def _base_harness() -> HarnessDefinition:
    return HarnessDefinition(
        command="prepare_eod",
        required_inputs=["market_snapshot"],
        questions=[HarnessQuestion(id="market_health", prompt="Healthy?", evaluator="market_health")],
    )


def test_apply_lessons_appends_valid_question():
    lesson = LessonEnrichment(
        lesson_id="l1",
        applies_to=["prepare_eod"],
        adds_questions=[{"id": "breadth_thrust", "prompt": "Thrust?", "evaluator": "breadth_thrust"}],
    )
    enriched, warnings = apply_lessons(_base_harness(), [lesson], {"market_health", "breadth_thrust"})
    assert [q.id for q in enriched.questions] == ["market_health", "breadth_thrust"]
    assert warnings == []


def test_apply_lessons_skips_unknown_evaluator_and_duplicate():
    lessons = [
        LessonEnrichment(
            lesson_id="bad_eval",
            applies_to=["prepare_eod"],
            adds_questions=[{"id": "ghost", "prompt": "?", "evaluator": "does_not_exist"}],
        ),
        LessonEnrichment(
            lesson_id="dup",
            applies_to=["prepare_eod"],
            adds_questions=[{"id": "market_health", "prompt": "?", "evaluator": "market_health"}],
        ),
    ]
    enriched, warnings = apply_lessons(_base_harness(), lessons, {"market_health"})
    assert [q.id for q in enriched.questions] == ["market_health"]
    assert any("unknown evaluator" in w for w in warnings)
    assert any("duplicate question id" in w for w in warnings)


def test_apply_lessons_ignores_non_matching_command():
    lesson = LessonEnrichment(
        lesson_id="other",
        applies_to=["prepare_stock"],
        adds_questions=[{"id": "breadth_thrust", "prompt": "?", "evaluator": "breadth_thrust"}],
    )
    enriched, warnings = apply_lessons(_base_harness(), [lesson], {"market_health", "breadth_thrust"})
    assert [q.id for q in enriched.questions] == ["market_health"]
    assert warnings == []


def test_registry_applies_shipped_sample_lesson():
    registry = HarnessRegistry(load_settings())
    harness = registry.load("prepare_eod")
    assert "breadth_thrust" in {q.id for q in harness.questions}
    assert registry.load_warnings == []
    # A command the lesson does not target stays untouched.
    stock = registry.load("prepare_stock")
    assert "breadth_thrust" not in {q.id for q in stock.questions}


def test_load_lessons_reads_shipped_directory():
    settings = load_settings()
    root = settings.project_root / "src" / "mih" / "data" / "lessons"
    lessons = load_lessons(root)
    assert any(lesson.lesson_id == "lesson_breadth_thrust_v1" for lesson in lessons)
