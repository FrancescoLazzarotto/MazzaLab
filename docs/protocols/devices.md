# Device descriptions

A Network cue sends a message to a device, and every device wants it its own way.
A **device description** says how: the protocol and port a device is reached on, and
the commands it takes, each as a message with `{placeholders}` for what changes (a brace of the message
itself is written twice, `{{` and `}}`, as in a JSON message). A
show then picks a command from a list instead of typing the message by hand.

**Your own.** Put a description in a `devices` folder next to the show file (one
`.json` file each) and it is listed with the built-in ones, in `GET /api/devices`
and in the patch and cue menus; one with the id of a built-in replaces it. A file
that is not sound is skipped, and the server's log says why. In the interface,
Settings, *Network*, *Add a description file…* does the same: it sends the file to
`POST /api/devices`, which checks it and writes it to that folder (the show must
have been saved). *Write a description…* beside it opens a form that writes one:
name, protocol and port, and the commands with their messages (a parameter is
made for each `{placeholder}`, with a type, a default and a range); it says what is
wrong before saving and then sends the result the same way.

A description is a JSON file in the format of [`device.schema.json`](device.schema.json),
version 1:

```json
{
  "schema": 1,
  "id": "pjlink-projector",
  "name": "Projector (PJLink class 1)",
  "category": "projector",
  "description": "Set the patch's host to the projector's address.",
  "protocol": "plain_tcp",
  "port": 4352,
  "commands": [
    { "name": "Power on", "message": "%1POWR 1\\r" },
    {
      "name": "Input",
      "message": "%1INPT {input}\\r",
      "parameters": [{ "name": "input", "type": "integer", "default": 31, "min": 11, "max": 59 }]
    }
  ]
}
```

- `protocol` is one of a Network patch's: `osc_udp`, `osc_tcp`, `plain_udp`,
  `plain_tcp`, `http_get`, `http_post`, `websocket`. `port` is the device's own port,
  for the ones that have one (HTTP and WebSocket patches take a URL).
- `message` is in the form the protocol sends: for OSC, `/address arg arg`; for plain
  connections, the text (`\r`, `\n` and `\xNN` are read as escapes, so write them
  doubled in JSON, `\\r`); for HTTP, a path and query added to the patch's URL.
- A `{name}` in a message is a parameter, which has to be declared with a `default`.
  An integer or number parameter may have `min` and `max`; a value outside them is
  refused.
- `id` is lowercase letters, digits and hyphens, and stays the same when the
  description is revised. `schema` is the version of the format: a build reads the
  version it knows and refuses another with a message saying so.

The descriptions that ship with the server are listed by `GET /api/devices`. They
are examples of the format as much as a library: to describe another device, copy one
and change it.
