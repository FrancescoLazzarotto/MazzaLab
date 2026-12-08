# OSC remote control

MazzaLab accepts OSC using the address space of the public QLab 5 OSC
dictionary, so existing show-control setups can switch without
reprogramming. Parsing lives in `crates/mazzalab-osc`, execution in
`crates/mazzalab-show` and the network listeners in `apps/mazzalab-server`.

## Transport

| | |
| --- | --- |
| Commands | UDP and TCP, port **53000** |
| UDP replies | port **53001** |
| TCP framing | SLIP, double END (OSC 1.1) |
| Plain text | TCP, port **53535** (`--text-port`, `--no-text-port`) |

Prefix any message with `/workspace/{id}` (the id or the show's name) to
address one workspace.

### Plain text

Each line sent to port 53535 is one message: the address and its arguments,
separated by spaces. A whole number is an integer, a number with a fraction a
float, `true` and `false` booleans and anything else a string; double quotes
(with `\"` inside) keep spaces in a string. A line ends at a line feed or a
carriage return. Nothing is sent back: it is for commands.

```text
/cue/3/start
/cue/3/name "Rain, loud"
/cue/3/preWait 2.5
```

### UDP replies

Replies to a UDP client go to port 53001 of its host. `/udpReplyPort {port}`
changes that for the client (by its address) from then on; the port must be
1 to 65535.

## Supported today (parsed)

| Address | Meaning |
| --- | --- |
| `/go`, `/go/{number}` | GO, or set the playhead to a cue and GO |
| `/stop`, `/hardStop`, `/pause`, `/resume`, `/panic`, `/reset` | Workspace transport |
| `/playhead/next`, `/playhead/previous`, `/playhead/nextSequence`, `/playhead/previousSequence` | Move the playhead (`/playbackPosition/...` also accepted) |
| `/playhead/{number}`, `/playheadID/{id}` | Set the playhead |
| `/select/next`, `/select/previous`, `/select/{number}`, `/select_id/{id}` | Selection |
| `/cue/{number\|selected\|active\|playhead}/{action}` | `start`, `stop`, `hardStop`, `pause`, `resume`, `load {seconds}`, `panic` (fades the cue out), `reset`, `preview` (plays the cue by itself on the audition output, as the Audition button does; the show does not change) |
| `/new {type}` | Makes a cue of the type (`audio`, `midi file`, `group`…) after the selected cue, selects it and replies with its id |
| `/delete/{number}`, `/delete_id/{id}` | Deletes the cues it matches |
| `/undo`, `/redo` | Undo or redo the last edit |
| `/save` | Writes the show to its file (needs edit access); an error reply when the show has none |
| `/cue_id/{id}/{action}` | Same, by unique id |
| `/cue/{n}/{property}` | Read a property; with an argument, write it |
| `/cue/{n}/{property}/+ {delta}`, `/-`, `/+/{delta}` | Increment or decrement |
| `.../live` | Change the running value without editing the show |
| `/updates {bool}`, `/alwaysReply {bool}` | Subscriptions |
| `/connect {passcode}`, `/disconnect`, `/version`, `/workspaces`, `/cueLists`, `/thump` | Session |

Boolean arguments are lenient. Non-zero numbers and strings starting with
`y`, `t` or `1`–`9` are true. Zero and strings starting with `n`, `f` or
`0` are false.

## Replies

Replies go to `/reply{original address}` with one JSON string argument:

```json
{ "workspace_id": "…", "address": "/cue/1/name", "status": "ok", "data": "Overture" }
```

`status` is `ok`, `error` or `denied`.

## Updates

After `/updates 1` a client receives:

- `/update/workspace/{id}` when the show structure changes;
- `/update/workspace/{id}/cue_id/{cue}` when a cue starts, stops, pauses or
  completes;
- `/update/workspace/{id}/cueList/{list}/playbackPosition {cue}` when a
  playhead moves.

## Readable and writable cue properties

`uniqueID`, `type`, `listName`/`displayName`, `isRunning`, `isPaused`,
`isLoaded`, `isPanicking`, `isTailingOut`, `isBroken`, `preWaitElapsed`,
`actionElapsed`, `percentPreWaitElapsed`, `percentActionElapsed`,
`hasCueTargets`, `hasFileTargets` and `parent` (the group or cue list id) are
read-only. `startTime`, `endTime` (0 clears it), `rate`, `playCount` and
`infiniteLoop` of Audio and Video cues (`rate` also of MIDI File cues), and
`layer` and `opacity` of Video and Text cues, can be read and written.
`text` (Text cue), `stage` (Video, Text and Camera cues), `patch` (the output patch of an
Audio cue; the patch of a Network, MIDI, MIDI File or Timecode cue; an empty value
clears it), `holdLook` and `commands` (one a line) of a Light cue can be read and
written. `level/0/0` is the main level of an Audio cue in dB and `level/{row}/{column}`
(from 1: a channel of the file, an output) a crosspoint of its matrix; at or
under -120 a crosspoint is silent, and writing one makes the matrix (starting
from the default routing) and grows it as needed. `level/0/{column}` and
`level/{row}/0` do not exist: the matrix has no separate master row or column.
`cueTargetNumber`, `cueTargetID` (an empty value clears the target)
and `fileTarget` (a file of an Audio, Video or MIDI File cue; it forgets the
length of the old file) can be written. `number`,
`name`, `notes`, `colorName`, `preWait`, `postWait`, `duration` (Wait,
Fade, Light and Network cues), `continueMode` (0/1/2, wraps around with
`+`/`-`), `armed` and `flagged` can be read and written. Writes are
undoable like any other edit.

## Not yet supported

Most of the roughly 1,100 methods of the QLab dictionary: see the table above
for what is read today.

## `/live` values

A write that ends in `/live` changes the cue for the run: clients and the
running show see the new value, but it is not an edit. It is not undone with
Undo, it does not make the show unsaved, and neither the show file, an autosave
nor a backup copy has it. The cue is as saved the next time the show is opened.
Editing that same cue for real (from the UI, or a write without `/live`) makes
the cue as it is then part of the show, live changes included; other cues keep
theirs. Undo and Redo make every live change part of the show in the same way;
opening another show drops them with the rest.
