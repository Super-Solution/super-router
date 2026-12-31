from super_router.contracts import DEFAULT_OUTPUT_TOKENS, MAX_OUTPUT_TOKENS, default_output_tokens


def _service(cap: int, *offerings: tuple[int, bool]) -> dict:
    return {"max_output_tokens": cap, "offerings": [{"max_output_tokens": m, "enabled": e} for m, e in offerings]}


def test_default_output_tokens() -> None:
    assert default_output_tokens(_service(MAX_OUTPUT_TOKENS, (MAX_OUTPUT_TOKENS, True))) == DEFAULT_OUTPUT_TOKENS
    assert default_output_tokens(_service(1000, (8000, True))) == 1000
    assert default_output_tokens(_service(MAX_OUTPUT_TOKENS, (8000, True), (32000, True), (200000, False))) == 32000
    assert default_output_tokens(_service(4096, (8000, False))) == 4096
