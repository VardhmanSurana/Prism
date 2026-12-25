# Get Started with Prism

No jargon, just "which one do I click." Pick the line that matches you.

---

### "I want a photo app on my own computer, nothing else."
**→ Desktop app.** Not published yet — no installer exists until the `v0.1.0` release ships.
If you're comfortable building from source in the meantime, follow the Quick Start in the
[README](../README.md#quick-start) or [SETUP.md](SETUP.md). Once releases exist, this line
becomes: download the installer for your OS (Windows `.msi`, Mac `.dmg`, Linux
`.AppImage`/`.deb`/`.rpm`), run it — no server, no account, no setup screen. It updates
itself from then on.

### "I want it on my phone, nothing else."
**→ Mobile app.** Not published yet — see [the honest status page](READINESS.md) for why and
when. If you're comfortable following a short developer guide in the meantime, see
[`prism-mobile`'s dev-build instructions](../prism-mobile/docs/DEV-BUILD.md).

### "I have a home server / NAS / old PC and want my library reachable from any device."
**→ `prism-server` (Docker).** You need Docker installed (that part isn't optional — but Docker
Desktop itself is a normal, one-click install: https://docs.docker.com/get-docker/). Then:

```bash
git clone https://github.com/VardhmanSurana/Prism.git
cd Prism/prism-server
./quickstart.sh
```

(On Windows, double-click `quickstart.bat` in that folder instead of running a command.)

That one script creates its own config and asks one question: configure anything, or just go
with the safe defaults? Press Enter and it starts with nothing to edit by hand. Want to set a
port, a password, or GPU mode instead? Type `y` and it walks through each setting one at a
time — press Enter to skip any of them, or type a value. Either way nothing requires opening a
text editor.

### "I want all of it — desktop AND phone AND it all stays in sync."
**→ All three above, on their own schedule.** Install the desktop app or `prism-server` first
(that's your library's home), then pair the phone to it from the phone's Server tab — see
[CONNECT.md](../prism-mobile/docs/CONNECT.md). You don't have to do this on day one: every piece
above works completely on its own, so add the others whenever you're ready. See
[ECOSYSTEM.md § Supported Usage Topologies](ECOSYSTEM.md#3-supported-usage-topologies) for how
that's meant to work.

---

## What you'll never be asked for up front

- No account to create before you can use it.
- No password to invent — Prism makes its own setup code, shown on screen and saved to a file,
  only needed if you (or someone else) open it from a *different* device than the one it's
  running on.
- No cloud sign-up, no credit card, no telemetry opt-in you have to find and click (it's on by
  default but fully local — see [SECURITY.md](SECURITY.md) if you want to turn it off).

## If something doesn't match what this page says

That's worth knowing about. [READINESS.md](READINESS.md) is the maintainer's own running list of
what's solid and what's rough; if this page promises something that page says isn't ready yet,
trust READINESS.md.
