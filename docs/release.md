# Making a release

The workflow `.github/workflows/release.yml` builds the installers on GitHub:

| System | What comes out |
| --- | --- |
| Windows | an NSIS setup (`.exe`) and an `.msi` |
| macOS | a `.dmg` |
| Linux | an `.AppImage` and a `.deb` |

Run it from the Actions tab (*Release*, *Run workflow*) to get the installers as
artifacts, or push a tag (`git tag v0.2.0 && git push origin v0.2.0`) to get them
in a **draft** release, which stays invisible until someone publishes it.

## Signing

Without secrets the installers are built **unsigned**. Windows then shows
SmartScreen's warning at the first run, which a bought code-signing certificate
removes. To sign:

* Windows: put the certificate (`.pfx`) in base64 in the repository secret
  `WINDOWS_CERTIFICATE` and its password in `WINDOWS_CERTIFICATE_PASSWORD`. The
  workflow signs every `.exe` and `.msi` it builds with a timestamp, so that the
  signature outlives the certificate.
* macOS (signing and notarisation) needs an Apple developer account and is not
  wired yet.

## FFmpeg

MazzaLab does not ship FFmpeg: its licence stays out of the program. MP3, AAC and
video need an `ffmpeg` that runs. It is looked for in this order: the file
`MAZZALAB_FFMPEG` names; `ffmpeg.exe` next to the program, or in an `ffmpeg` or
`ffmpeg\bin` folder there (the easy way on Windows: unzip a build from
<https://www.gyan.dev/ffmpeg/builds/> into the install folder); then the PATH.

## ASIO

An installer with ASIO drivers is built with `--features asio` and needs
Steinberg's ASIO licence to be handed out; the workflow builds without it.
