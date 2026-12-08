# Control surfaces: Stream Deck, controllers, tablets

MazzaLab has no plug-in for a particular surface, because it does not need one:
everything a button box does is a message the server already understands. Pick
the way your surface can talk.

| The surface can send | Use | Port |
| --- | --- | --- |
| OSC over UDP or TCP | the QLab-style OSC addresses | 53000 |
| A line of text over TCP | the same addresses as plain text | 53535 |
| HTTP requests (a "web request" button) | `POST /api/command` | 53080 |
| MIDI notes and CCs | MIDI controls and cue triggers | a MIDI input |
| Keys | cue hotkeys | – |

The port numbers are the defaults; `--osc-port`, `--text-port` and `--http-port`
change them. If the show has passcodes, a surface needs the one for what it does
(*view*, *control* or *edit*): over OSC, send `/connect "passcode"` first; over
HTTP, send it as `Authorization: Bearer <passcode>` (see
[client-api](../protocols/client-api.md#passcodes)).

## Buttons that GO, stop and fire cues

The addresses are in the [OSC document](../protocols/osc.md). The ones a button
box uses most:

```
/go                      GO
/go/12                   put the playhead on cue 12 and GO
/stop   /pause   /resume stop, pause or resume everything
/panic                   fade everything out
/cue/12/start            start cue 12 now, whatever the playhead says
/cue/12/stop             stop it
/cue/12/preview          hear it on the audition output (headphones)
/playhead/next           move the playhead down
```

Send them as an OSC message, or as one line of text to TCP port 53535
(`/cue/12/start`). Over HTTP the same actions are JSON:

```
curl -X POST http://show-machine:53080/api/command \
     -H "Content-Type: application/json" -d '{"command":"go"}'
curl -X POST http://show-machine:53080/api/command \
     -H "Content-Type: application/json" -d '{"command":"panic"}'
```

A cue that exists only to be fired by a button (a thunder, a doorbell) can also
sit on a **cart**, a grid of buttons that the operator screen shows, and have its
own **OSC trigger** (Triggers tab): any message to that address starts it, so a
button can send `/fx/doorbell` without knowing the cue's number.

## A Stream Deck

Two ways, neither needs anything from MazzaLab but its address:

- **Bitfocus Companion** (free) drives a Stream Deck and speaks to MazzaLab as
  "Generic: HTTP Requests" or "Generic: OSC". Add a connection to
  `http://<show machine>:53080`, then give each button an action that POSTs
  `/api/command` with the JSON body above (`{"command":"go"}`), or sends
  `/cue/12/start` over OSC to port 53000. A button's colour can follow the
  show through the feedback below. MazzaLab can also be driven *from* Companion
  and the other way round: the device library has entries for both.
- **Elgato's own software** with any "web request" or "HTTP" plugin: the same
  URL, method POST and JSON body, one button per command. Add the header
  `Authorization: Bearer <passcode>` if the show has passcodes.

A sensible first page: GO, Stop, Pause/Resume, Panic, Playhead next and
previous, and one button per cart cue.

## A MIDI controller

Open Settings, *MIDI*: the **controls** map a note or a CC on any input to GO,
stop, pause or panic, and each cue has a **MIDI trigger** in its Triggers tab. In
both, press **Learn** and move the control: the message is read from the
controller. The tablet screens show what arrived while you learn.

## Feedback

OSC `/updates 1` asks the server to push what changes (which cue is running, the
playhead) to the surface, so a button can light while its cue plays; the reply
format is in the OSC document.

## A tablet as a button box

`http://<show machine>:53080/?view=show` is a screen made for it: a big GO,
standby, notes, running cues, stop and panic. It installs as an app from the
browser menu.
