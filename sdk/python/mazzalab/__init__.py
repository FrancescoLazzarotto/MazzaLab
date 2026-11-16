"""A small client for the MazzaLab show server (standard library only).

``Client`` calls the HTTP API; ``Osc`` sends OSC remote control over UDP.
"""

from .client import ApiError, Client
from .osc import Osc, decode_message, encode_message

__all__ = ["ApiError", "Client", "Osc", "decode_message", "encode_message"]
