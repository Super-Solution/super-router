"""A client that keeps its connection open but stops reading must not hold a stream for as long as it likes."""

import asyncio

import pytest

from super_router.server import _ClientGone, _Exchange

pytestmark = pytest.mark.anyio


async def _never(*_args):
    await asyncio.Event().wait()


async def test_a_write_the_client_never_takes_ends_the_stream():
    # `send` that never completes is what a full socket buffer looks like to the application.
    x = _Exchange(_never, _never, 0.05)
    with pytest.raises(_ClientGone):
        await x.write(b"data")
    assert x.disconnected.is_set(), "the provider call is stopped through the disconnect event"


async def test_a_write_the_client_takes_is_not_affected():
    taken = []

    async def send(message):
        taken.append(message)

    x = _Exchange(_never, send, 0.05)
    await x.write(b"data")
    assert [m["body"] for m in taken] == [b"data"]
    assert not x.disconnected.is_set()
