"""The HTTP API of mazzalab-server, over urllib."""

from __future__ import annotations

import json
import urllib.error
import urllib.request
from typing import Any, Dict, List, Optional


class ApiError(Exception):
    """A request the server refused or could not carry out.

    ``status`` is the HTTP status: 401 means a passcode is needed, 403 that the
    passcode does not allow it.
    """

    def __init__(self, message: str, status: int) -> None:
        super().__init__(message)
        self.status = status


class Client:
    """One server, by its HTTP address, e.g. ``http://show-machine:53080``."""

    def __init__(self, url: str, passcode: Optional[str] = None, timeout: float = 5.0) -> None:
        if not url.startswith(("http://", "https://")):
            raise ValueError("expected an http:// or https:// address, got %r" % url)
        self.url = url.rstrip("/")
        self.passcode = passcode
        self.timeout = timeout

    def _request(self, path: str, body: Any = None, method: Optional[str] = None) -> Any:
        headers = {}  # type: Dict[str, str]
        data = None
        if self.passcode:
            headers["Authorization"] = "Bearer " + self.passcode
        if body is not None:
            data = json.dumps(body).encode("utf-8")
            headers["Content-Type"] = "application/json"
        request = urllib.request.Request(
            self.url + path, data=data, headers=headers, method=method or ("POST" if data is not None else "GET")
        )
        try:
            with urllib.request.urlopen(request, timeout=self.timeout) as response:
                text = response.read().decode("utf-8")
        except urllib.error.HTTPError as error:
            message = error.reason
            try:
                message = json.loads(error.read().decode("utf-8")).get("error", message)
            except (ValueError, AttributeError):
                pass
            raise ApiError(str(message), error.code) from None
        return json.loads(text) if text else None

    def access(self) -> Dict[str, Any]:
        """What this client's passcode grants. Never needs one."""
        return self._request("/api/access")

    def snapshot(self) -> Dict[str, Any]:
        """The show: cue lists, cues and settings."""
        return self._request("/api/snapshot")

    def status(self) -> Dict[str, Any]:
        """Live playback state."""
        return self._request("/api/status")

    def diagnostics(self) -> Dict[str, Any]:
        return self._request("/api/diagnostics")

    def preflight(self) -> List[Dict[str, Any]]:
        """What would not work if GO were pressed now."""
        return self._request("/api/preflight")["issues"]

    def command(self, command: str, **fields: Any) -> None:
        """Runs a command, e.g. ``command("start", cue="...")``."""
        body = {"command": command}  # type: Dict[str, Any]
        body.update(fields)
        self._request("/api/command", body)

    def go(self, list: Optional[str] = None) -> None:
        """GO on a cue list (the current one by default)."""
        self.command("go", **({"list": list} if list else {}))

    def start(self, cue: str) -> None:
        self.command("start", cue=cue)

    def stop(self, cue: str) -> None:
        self.command("stop", cue=cue)

    def pause(self, cue: str) -> None:
        self.command("pause", cue=cue)

    def fade_out(self, cue: str, duration: float | None = None) -> None:
        """Fades a running sound or video out and stops it, over `duration`
        seconds (the show's panic fade by default). The show is not changed."""
        if duration is None:
            self.command("fade_out", cue=cue)
        else:
            self.command("fade_out", cue=cue, duration=duration)

    def resume(self, cue: str) -> None:
        self.command("resume", cue=cue)

    def stop_all(self) -> None:
        self.command("stop_all")

    def panic(self) -> None:
        """Fades everything out and stops it."""
        self.command("panic")

    def reset(self) -> None:
        self.command("reset")

    def playhead_next(self) -> None:
        self.command("playhead_next")

    def playhead_previous(self) -> None:
        self.command("playhead_previous")

    def save(self) -> None:
        self._request("/api/save", body={})
