from super_router.pricing import error_help


def test_error_help() -> None:
    assert error_help("insufficient_balance")["hint"].startswith("Grant credits")
    assert error_help("not_a_real_code")["hint"]
