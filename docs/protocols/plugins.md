# Plugins, API version 1

A plugin is a folder in `plugins/` next to the show file. The show carries its
plugins with it, and each show has its own.

What a plugin can add in this version:

* **Panels**: a page of its own, shown in the interface's side bar.
* **Devices**: descriptions of devices (`device.schema.json`) that Network cues
  can send to. A description whose id is already taken (a built-in one, or one
  of the show's own `devices` folder) is ignored.

Cue types and output backends are not part of version 1. A program that needs
them runs as a separate process and talks to the server through the client API
(`client-api.md`), so a fault in it cannot reach the show.

## The manifest

`plugins/<folder>/plugin.json`:

```json
{
  "api": 1,
  "id": "hello",
  "name": "Hello panel",
  "version": "1.0.0",
  "description": "…",
  "author": "…",
  "panels": [{ "id": "main", "title": "Hello", "entry": "ui/index.html" }],
  "devices": ["devices/lamp.json"],
  "permissions": ["control"],
  "files": { "ui/index.html": "<sha-256 in hex>" },
  "signature": { "key": "<public key, 64 hex>", "sig": "<signature, 128 hex>" }
}
```

* `api` is the version of the plugin API the plugin was written for. A server
  loads only the version it speaks (`1`); a later version of the API will say in
  this file what changed.
* `id` has letters, digits, `-`, `_` and `.`, and is unique among plugins.
* `files` lists every file of the plugin except the manifest, by `/` path from
  the folder, with its SHA-256. A file that is not listed is not served, and a
  file that no longer matches its hash stops the plugin from loading.
  `mazzalab plugin seal <folder>` fills it in.
* `signature` is optional: an Ed25519 signature, by `key`, over the text below.

### What a signature covers

The signature is over this UTF-8 text (one line each, `\n` after each):

```
mazzalab-plugin 1
id <id>
version <version>
api <api>
permission <name>            (each, sorted)
panel <id>\t<title>\t<entry> (in the manifest's order)
device <path>                (in the manifest's order)
file <path>\t<sha256>        (sorted by path)
```

Changing what a plugin asks for, or any of its files, breaks the signature.

## Trust

| State | Meaning |
| --- | --- |
| `unsigned` | no signature; the files are what the manifest says, nothing more |
| `untrusted` | signed, but with a key the operator has not listed |
| `trusted` | signed with a key listed in `plugins/trusted-keys.txt` |

`trusted-keys.txt` has one public key (hex) per line; `#` starts a comment.
Only a *trusted* plugin that asks for `"permissions": ["control"]` may send
commands to the show. Every plugin may read the show.

## Panels

The interface puts each panel's page in a frame with `sandbox="allow-scripts"`
and no `allow-same-origin`, so the page cannot reach the interface's storage,
cookies or passcode, and the server sends its files with
`Content-Security-Policy: sandbox allow-scripts`. The page talks to the
interface with `postMessage`:

| From the page to `parent` | |
| --- | --- |
| `{ "mazzalab": 1, "id": 7, "op": "snapshot" }` | the latest snapshot of the show |
| `{ "mazzalab": 1, "id": 8, "op": "command", "command": { "command": "go" } }` | a command (`client-api.md`); refused unless the plugin may control the show |

| From the interface to the page | |
| --- | --- |
| `{ "mazzalab": 1, "id": 7, "ok": true, "result": … }` | the answer to a request |
| `{ "mazzalab": 1, "id": 8, "ok": false, "error": "…" }` | a refusal or a failure |
| `{ "mazzalab": 1, "event": "snapshot", "snapshot": … }` | the show changed (and once, when the page has loaded) |

`examples/plugins/hello` is a panel that counts the cues and tries to press GO.

## Making and checking a plugin

```
mazzalab plugin keygen --out my.key          # a key pair: the secret in my.key, the public key printed
mazzalab plugin seal plugins/hello --key my.key
mazzalab plugin check plugins/hello --trust <public key>
```

`seal` without `--key` only writes the hashes. `check` exits 1 if anything is
wrong: it is the same check the server makes when it loads the plugin.

`GET /api/plugins` lists the plugins and the folders that did not load, and
`GET /api/plugins/{id}/files/{path}` serves a file.

## Not yet

A catalogue to find and install plugins from needs a place to publish them, and
is not built.
