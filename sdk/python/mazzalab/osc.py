"""OSC remote control over UDP: the messages MazzaLab answers on port 53000."""

from __future__ import annotations

import socket
import struct
from typing import Any, List, Tuple, Union

DEFAULT_PORT = 53000

OscArg = Union[int, float, str, bool]


def _pad(data: bytes) -> bytes:
    return data + b"\0" * (4 - len(data) % 4)


def encode_message(address: str, *args: OscArg) -> bytes:
    """One OSC message: ``/cue/5/start``, or ``/go``, with typed arguments.

    ``bool`` becomes ``T``/``F``, ``int`` a 32-bit integer, ``float`` a 32-bit
    float and ``str`` a string.
    """
    if not address.startswith("/"):
        raise ValueError("an OSC address starts with /, got %r" % address)
    tags = ","
    payload = b""
    for arg in args:
        if isinstance(arg, bool):
            tags += "T" if arg else "F"
        elif isinstance(arg, int):
            tags += "i"
            payload += struct.pack(">i", arg)
        elif isinstance(arg, float):
            tags += "f"
            payload += struct.pack(">f", arg)
        elif isinstance(arg, str):
            tags += "s"
            payload += _pad(arg.encode("utf-8"))
        else:
            raise TypeError("cannot send %r as an OSC argument" % (arg,))
    return _pad(address.encode("utf-8")) + _pad(tags.encode("ascii")) + payload


def _read_string(data: bytes, at: int) -> Tuple[str, int]:
    end = data.index(b"\0", at)
    return data[at:end].decode("utf-8"), at + (end - at) // 4 * 4 + 4


def decode_message(data: bytes) -> Tuple[str, List[Any]]:
    """The address and arguments of one OSC message (what ``encode_message`` writes)."""
    address, at = _read_string(data, 0)
    tags, at = _read_string(data, at)
    args = []  # type: List[Any]
    for tag in tags[1:]:
        if tag == "i":
            args.append(struct.unpack_from(">i", data, at)[0])
            at += 4
        elif tag == "f":
            args.append(struct.unpack_from(">f", data, at)[0])
            at += 4
        elif tag == "s":
            text, at = _read_string(data, at)
            args.append(text)
        elif tag in "TF":
            args.append(tag == "T")
        else:
            raise ValueError("unsupported OSC type tag %r" % tag)
    return address, args


class Osc:
    """Sends OSC to a MazzaLab server. Replies are not read."""

    def __init__(self, host: str, port: int = DEFAULT_PORT) -> None:
        self.address = (host, port)
        self._socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)

    def send(self, address: str, *args: OscArg) -> None:
        self._socket.sendto(encode_message(address, *args), self.address)

    def go(self) -> None:
        self.send("/go")

    def stop(self) -> None:
        """Stops everything."""
        self.send("/stop")

    def pause(self) -> None:
        self.send("/pause")

    def resume(self) -> None:
        self.send("/resume")

    def panic(self) -> None:
        self.send("/panic")

    def reset(self) -> None:
        self.send("/reset")

    def cue_start(self, number: Union[str, int, float]) -> None:
        """Starts the cue with this number: ``/cue/{number}/start``."""
        self.send("/cue/%s/start" % number)

    def cue_stop(self, number: Union[str, int, float]) -> None:
        self.send("/cue/%s/stop" % number)

    def close(self) -> None:
        self._socket.close()

    def __enter__(self) -> "Osc":
        return self

    def __exit__(self, *exc: Any) -> None:
        self.close()
