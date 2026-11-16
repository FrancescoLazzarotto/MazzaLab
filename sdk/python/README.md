# MazzaLab client for Python

A small client for the MazzaLab show server: its HTTP API and OSC remote
control. Standard library only, Python 3.9 or later. It is not published
anywhere; copy the `mazzalab` folder into a project, or put this folder on
`PYTHONPATH`.

```python
from mazzalab import Client, Osc

show = Client("http://show-machine:53080", passcode="1234")

print(show.access())            # {'required': True, 'view': True, 'control': True, ...}
snapshot = show.snapshot()      # cue lists, cues and settings
status = show.status()          # what is running, the playheads

show.go()                       # GO on the current cue list
show.start("5b2c...")           # start a cue by its id
show.command("load", cue="5b2c...", time=12.5)
show.panic()

for issue in show.preflight():  # what would not work if GO were pressed now
    print(issue["severity"], issue["key"], issue["detail"])

# OSC remote control over UDP, port 53000
with Osc("show-machine") as osc:
    osc.go()
    osc.cue_start("12.5")       # /cue/12.5/start
    osc.send("/cue/12.5/name", "Thunder")
    osc.panic()
```

## What it does

- `Client`: `access()`, `snapshot()`, `status()`, `diagnostics()`, `preflight()`,
  `save()`, any command with `command(name, **fields)`, and shortcuts: `go`,
  `start`, `stop`, `pause`, `resume`, `stop_all`, `panic`, `reset`,
  `playhead_next`, `playhead_previous`.
- A refused or failed request raises `ApiError`, with the server's message and
  the HTTP `status` (401: a passcode is needed; 403: the passcode does not allow
  it).
- The passcode goes as `Authorization: Bearer`.
- `Osc`: `go`, `stop`, `pause`, `resume`, `panic`, `reset`, `cue_start(number)`,
  `cue_stop(number)` and `send(address, *args)` for any message of the
  [OSC dictionary](../../docs/protocols/osc.md). Replies are not read.
  `encode_message` and `decode_message` are there for building and reading
  packets.

The commands are described in `docs/protocols/client-api.md` and
`docs/protocols/openapi.yaml`.

## Tests

```
python -m unittest discover -s tests -t .
```

They run a local HTTP server and a UDP socket; nothing else is needed.
