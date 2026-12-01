# SPDX-License-Identifier: Apache-2.0
"""Server-sent events across arbitrary chunk and CRLF boundaries. Content is never logged."""

from __future__ import annotations

from collections.abc import AsyncIterator
from dataclasses import dataclass

MAX_FRAME_BYTES = 2_000_000  # one event, so a hostile upstream cannot exhaust memory
_BOM = b"\xef\xbb\xbf"


class FrameTooLarge(Exception):
    pass


@dataclass
class Frame:
    event: str
    data: str


async def read_sse(chunks: AsyncIterator[bytes]) -> AsyncIterator[Frame]:
    """Yield each complete event in order. A trailing event with no terminating blank line is dropped, as in the
    TypeScript reference and the Go port."""
    buffer = bytearray()
    event, size = "message", 0
    data: list[str] = []
    started = False
    scanned = 0  # the buffer before this offset has no newline: a long line arriving in small chunks is searched once
    async for chunk in chunks:
        buffer += chunk
        if not started:
            # A byte order mark at the very start of the stream is dropped, as TextDecoder does in the reference.
            if len(buffer) < len(_BOM) and _BOM.startswith(bytes(buffer)):
                continue
            started = True
            if buffer.startswith(_BOM):
                del buffer[: len(_BOM)]
        while (end := buffer.find(b"\n", scanned)) >= 0:
            raw = bytes(buffer[: end + 1])
            del buffer[: end + 1]
            scanned = 0
            size += len(raw)
            if size > MAX_FRAME_BYTES:
                raise FrameTooLarge
            line = raw.decode("utf-8", "replace").rstrip("\r\n")
            if line == "":
                if data:
                    yield Frame(event, "\n".join(data))
                event, size, data = "message", 0, []
            elif line.startswith("event:"):
                event = line[len("event:") :].strip()
            elif line.startswith("data:"):
                value = line[len("data:") :]
                data.append(value[1:] if value.startswith(" ") else value)
        scanned = len(buffer)
        if size + len(buffer) > MAX_FRAME_BYTES:
            raise FrameTooLarge
